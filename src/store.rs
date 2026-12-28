//! The way into the store for many callers at once.
//!
//! One task makes all changes, in the order they come. Those that are waiting when it gets to them go to the disk
//! together, because one write to the disk takes far longer than a change; each is still whole or not made at all by
//! itself. Questions are answered side by side, each on a connection of its own that cannot write, so nobody waits
//! for a long list. A caller hands in what it wants done and is woken with the answer. SQLite itself only works in
//! calls that return when they are done; these run on the threads the runtime keeps for such calls, never on one that
//! talks to callers, and between them no thread is held.

use crate::config::Config;
use crate::db::Database;
use anyhow::{Context, Result, anyhow};
use async_channel::{Receiver, Sender, unbounded};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::oneshot;
use tokio::task::spawn_blocking;

type Question = Box<dyn FnOnce(&Database) + Send>;

/// Makes a change and returns what gives the caller its answer, once it is known whether the change is on the disk.
type Job = Box<dyn FnOnce(&Database) -> Reply + Send>;
type Reply = Box<dyn FnOnce(Result<(), &str>) + Send>;

#[derive(Clone)]
pub struct Store {
    changes: Sender<Job>,
    questions: Sender<Question>,
    closed: Receiver<Result<()>>,
}

/// The answer to a change that was handed in.
pub struct Answer<T>(oneshot::Receiver<Result<T>>);

impl<T> Answer<T> {
    pub async fn get(self) -> Result<T> {
        self.0.await.context("the call broke off")?
    }
}

impl Store {
    /// Opens the store at a path and makes it if it is not there. As many questions are worked on at once as the
    /// machine has threads.
    pub fn open(path: &Path, config: &Arc<Config>) -> Result<Self> {
        let db = Database::open(path, config.clone())?;
        // Each connection that reads holds an end of this, so it breaks when the last of them is closed.
        let (reads, no_more_reads) = unbounded::<()>();
        let (closing, closed) = unbounded();
        let (changes, queue) = unbounded();
        tokio::spawn(async move {
            let Some(db) = make_changes(db, queue).await else {
                return;
            };
            // The last connection to close brings the changes that still stand in the file beside the store into it,
            // and one that only reads cannot.
            let _ = no_more_reads.recv().await;
            if let Ok(done) = spawn_blocking(move || db.close()).await {
                drop(closing.try_send(done));
            }
        });
        let (questions, queue) = unbounded();
        for _ in 0..std::thread::available_parallelism()?.get() {
            let db = Database::open_to_read(path, config.clone())?;
            let (queue, reads) = (queue.clone(), reads.clone());
            tokio::spawn(async move {
                answer_questions(db, queue).await;
                drop(reads);
            });
        }
        Ok(Self {
            changes,
            questions,
            closed,
        })
    }

    /// Takes nothing more, does what was handed in, and closes the file.
    pub async fn close(&self) -> Result<()> {
        self.changes.close();
        self.questions.close();
        self.closed.recv().await.context("the store broke off")?
    }

    pub fn is_closed(&self) -> bool {
        self.changes.is_closed()
    }

    /// Hands in a change of the store: all of what `f` does, or nothing when it fails. The answer comes when it is
    /// on the disk.
    pub fn hand_in<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Database) -> Result<T> + Send + 'static,
    ) -> Result<Answer<T>> {
        let (answer, answered) = oneshot::channel();
        let job: Job = Box::new(move |db| {
            // A panic ends its change only: what it did is taken back on the way out.
            let made = catch_unwind(AssertUnwindSafe(|| db.all_or_nothing(|| f(db))));
            Box::new(move |on_disk| {
                let Ok(made) = made else {
                    return; // the caller hears that the call broke off
                };
                let result = match on_disk {
                    Ok(()) => made,
                    Err(why) => made.and(Err(anyhow!("the change could not be written: {why}"))),
                };
                // Nobody may be waiting for the answer any more; what was done stays done.
                drop(answer.send(result));
            })
        });
        // The queue has no end, so this never waits.
        self.changes
            .try_send(job)
            .ok()
            .context("the store is closed")?;
        Ok(Answer(answered))
    }

    /// The same, with the answer.
    pub async fn change<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Database) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.hand_in(f)?.get().await
    }

    /// Asks the store; all that `f` reads is from one moment. The question ends when this is dropped.
    pub async fn ask<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Database) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (answer, answered) = oneshot::channel();
        let question: Question = Box::new(move |db| {
            // Who asked may be gone before it is answered.
            if answer.is_closed() {
                return;
            }
            let answer = Arc::new(answer);
            let asker = Arc::downgrade(&answer);
            let nobody_waits = move || asker.upgrade().is_none_or(|answer| answer.is_closed());
            let answered = db.at_one_moment(nobody_waits, f);
            if let Some(answer) = Arc::into_inner(answer) {
                drop(answer.send(answered));
            }
        });
        self.questions
            .try_send(question)
            .ok()
            .context("the store is closed")?;
        Answer(answered).get().await
    }
}

/// Makes the changes that are waiting, all together, and then the next. Gives the store back when no more can come.
async fn make_changes(mut db: Database, queue: Receiver<Job>) -> Option<Database> {
    while let Ok(first) = queue.recv().await {
        let mut jobs = vec![first];
        while let Ok(next) = queue.try_recv() {
            jobs.push(next);
        }
        let done = spawn_blocking(move || {
            write_together(&db, jobs);
            db
        });
        match done.await {
            Ok(back) => db = back,
            Err(_) => return None, // the runtime is ending
        }
    }
    Some(db)
}

/// Makes changes in one transaction and answers each when it is on the disk.
fn write_together(db: &Database, jobs: Vec<Job>) {
    let mut jobs = jobs.into_iter();
    let mut replies = Vec::new();
    let written = db.begin().and_then(|()| {
        for job in jobs.by_ref() {
            replies.push(job(db));
            if !db.in_transaction() {
                // The disk is full or fails, and SQLite has taken back everything.
                anyhow::bail!("the disk is full or fails");
            }
        }
        db.commit()
    });
    if written.is_err() && db.in_transaction() {
        // A commit that failed leaves the transaction open.
        if let Err(e) = db.roll_back() {
            tracing::error!(error = %e, "Changes that could not be written could not be taken back");
        }
    }
    let why = written.err().map(|e| format!("{e:#}"));
    for reply in replies {
        reply(match &why {
            None => Ok(()),
            Some(why) => Err(why),
        });
    }
    // The changes behind the one at which it broke are dropped unmade; their callers hear that the call broke off.
}

/// Answers one question after the other. A panic ends its question only.
async fn answer_questions(mut db: Database, queue: Receiver<Question>) {
    while let Ok(question) = queue.recv().await {
        let done = spawn_blocking(move || {
            drop(catch_unwind(AssertUnwindSafe(|| question(&db))));
            db
        });
        match done.await {
            Ok(back) => db = back,
            Err(_) => return, // the runtime is ending
        }
    }
}
