//! The way into the store for many callers at once.
//!
//! One task makes all changes, in the order they come. Questions are answered side by side, each on a connection of
//! its own that cannot write, so nobody waits for a long list. A caller hands in what it wants done and is woken with
//! the answer. SQLite itself only works in calls that return when they are done; these run on the threads the runtime
//! keeps for such calls, never on one that talks to callers, and between them no thread is held.

use crate::db::Database;
use anyhow::{Context, Result};
use async_channel::{Receiver, Sender, unbounded};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use tokio::sync::oneshot;
use tokio::task::spawn_blocking;

type Job = Box<dyn FnOnce(&Database) + Send>;

#[derive(Clone)]
pub struct Store {
    changes: Sender<Job>,
    questions: Sender<Job>,
}

impl Store {
    /// Opens the store at a path and makes it if it is not there. As many questions are worked on at once as the
    /// machine has threads.
    pub fn open(path: &Path) -> Result<Self> {
        let (changes, queue) = unbounded();
        tokio::spawn(work(Database::open(path)?, queue));
        let (questions, queue) = unbounded();
        for _ in 0..std::thread::available_parallelism()?.get() {
            tokio::spawn(work(Database::open_to_read(path)?, queue.clone()));
        }
        Ok(Self { changes, questions })
    }

    /// Changes the store: all of what `f` does, or nothing when it fails. The answer comes when it is on the disk.
    pub async fn change<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Database) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        hand_in(&self.changes, |db| db.change(|_| f(db))).await
    }

    /// Asks the store; all that `f` reads is from one moment.
    pub async fn ask<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Database) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        hand_in(&self.questions, |db| db.at_one_moment(f)).await
    }
}

async fn hand_in<T: Send + 'static>(
    queue: &Sender<Job>,
    f: impl FnOnce(&Database) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (answer, answered) = oneshot::channel();
    // Nobody may be waiting for the answer any more; what was done stays done.
    let job: Job = Box::new(move |db| drop(answer.send(f(db))));
    queue.send(job).await.ok().context("the store is closed")?;
    answered.await.context("the call broke off")?
}

/// Does one job after the other. A panic ends its job only: the transaction is rolled back on the way out, and the
/// connection is as good as before.
async fn work(mut db: Database, queue: Receiver<Job>) {
    while let Ok(job) = queue.recv().await {
        let done = spawn_blocking(move || {
            drop(catch_unwind(AssertUnwindSafe(|| job(&db))));
            db
        });
        match done.await {
            Ok(back) => db = back,
            Err(_) => return, // the runtime is ending
        }
    }
}
