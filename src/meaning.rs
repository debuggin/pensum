//! Finding items by what they mean: how near the vector of a question lies to those of the items.
//!
//! The vectors stand in the store and, to be compared, in memory. One task owns those in memory; another makes the
//! vector of every item that is new or has other texts, after the change is on the disk, so that no change waits for
//! the model. Until then an item is found by its words, and by the vector it had.

use crate::embed::{Embedder, Vector};
use crate::store::Store;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::spawn_blocking;

/// How many texts are read at once, no more than the model takes side by side: what is new meanwhile is the next, and
/// somebody may wait for it.
const AT_ONCE: usize = 8;

/// How many vectors lie together. A change copies those it lies with if they are being compared just then.
const TOGETHER: usize = 256;

/// How near items lie to a text, each by its number, in no order.
pub type Near = Vec<(f32, i64)>;

enum Told {
    /// These items have these vectors from now on.
    Made(Vec<(i64, Vector)>),
    /// The items without a vector get none for now.
    Failed,
    Question(Vector, oneshot::Sender<Near>),
    /// What is near an item, as soon as that has its vector.
    Item(i64, oneshot::Sender<Near>),
}

#[derive(Clone)]
pub struct Meaning {
    embedder: Embedder,
    owner: mpsc::UnboundedSender<Told>,
    changed: Arc<Notify>,
}

impl Meaning {
    /// Reads the vectors of the store, and makes from now on those that are missing.
    pub async fn start(store: &Store, embedder: Embedder) -> Result<Self> {
        let (owner, told) = mpsc::unbounded_channel();
        let mut vectors = Vectors::default();
        vectors.put(store.ask(|db| db.vectors()).await?);
        tokio::spawn(own(vectors, told));
        let changed = Arc::new(Notify::new());
        changed.notify_one();
        tokio::spawn(read_all(
            store.clone(),
            embedder.clone(),
            owner.clone(),
            changed.clone(),
        ));
        Ok(Self {
            embedder,
            owner,
            changed,
        })
    }

    /// Tells that texts may have changed.
    pub fn look(&self) {
        self.changed.notify_one();
    }

    /// How near all items lie to each of these questions.
    pub async fn near(&self, questions: &[String]) -> Result<Vec<Near>> {
        let mut answers = Vec::new();
        for question in self.embedder.questions(questions).await? {
            answers.push(self.ask(|answer| Told::Question(question, answer))?);
        }
        let mut near = Vec::new();
        for answer in answers {
            near.push(answer.await.context("the comparison broke off")?);
        }
        Ok(near)
    }

    /// How near all others lie to an item that was just made.
    pub async fn near_item(&self, item: i64) -> Result<Near> {
        let answer = self.ask(|answer| Told::Item(item, answer))?;
        self.look();
        answer.await.context("the model could not read it")
    }

    fn ask(
        &self,
        told: impl FnOnce(oneshot::Sender<Near>) -> Told,
    ) -> Result<oneshot::Receiver<Near>> {
        let (answer, answered) = oneshot::channel();
        let sent = self.owner.send(told(answer));
        sent.ok().context("the vectors are gone")?;
        Ok(answered)
    }
}

/// Makes the vectors that are missing whenever something changed. What fails is tried again with the next change.
async fn read_all(
    store: Store,
    embedder: Embedder,
    owner: mpsc::UnboundedSender<Told>,
    changed: Arc<Notify>,
) {
    loop {
        changed.notified().await;
        loop {
            match read_some(&store, &embedder).await {
                Ok(made) if made.is_empty() => break,
                Ok(made) => drop(owner.send(Told::Made(made))),
                // The next start makes them.
                Err(_) if store.is_closed() => return,
                Err(e) => {
                    tracing::error!("What changed cannot be found by its meaning yet: {e:#}");
                    drop(owner.send(Told::Failed));
                    break;
                }
            }
        }
    }
}

async fn read_some(store: &Store, embedder: &Embedder) -> Result<Vec<(i64, Vector)>> {
    let unread = store.ask(|db| db.unread(AT_ONCE)).await?;
    let texts: Vec<(&str, &str)> = unread
        .iter()
        .map(|item| (item.title.as_str(), item.text.as_str()))
        .collect();
    let vectors = embedder.items(&texts).await?;
    if vectors.is_empty() {
        return Ok(Vec::new());
    }
    store
        .change(move |db| {
            for (item, vector) in unread.iter().zip(&vectors) {
                db.keep_vector(item, vector)?;
            }
            let numbers = unread.into_iter().map(|item| item.number);
            Ok(numbers.zip(vectors).collect())
        })
        .await
}

/// Keeps the vectors and lets the questions compare them side by side.
async fn own(mut vectors: Vectors, mut told: mpsc::UnboundedReceiver<Told>) {
    let mut waiting: Vec<(i64, oneshot::Sender<Near>)> = Vec::new();
    while let Some(told) = told.recv().await {
        match told {
            Told::Made(made) => {
                vectors.put(made);
                for (item, answer) in std::mem::take(&mut waiting) {
                    match vectors.of(item) {
                        Some(vector) => vectors.compare(vector, answer),
                        None => waiting.push((item, answer)),
                    }
                }
            }
            Told::Failed => waiting.clear(),
            Told::Question(vector, answer) => vectors.compare(vector, answer),
            Told::Item(item, answer) => match vectors.of(item) {
                Some(vector) => vectors.compare(vector, answer),
                None => waiting.push((item, answer)),
            },
        }
    }
}

/// The vectors of all items.
#[derive(Default)]
struct Vectors {
    parts: Vec<Arc<Vec<(i64, Vector)>>>,
    /// Where the vector of an item lies.
    places: HashMap<i64, (usize, usize)>,
}

impl Vectors {
    fn put(&mut self, made: Vec<(i64, Vector)>) {
        for (item, vector) in made {
            if let Some((part, at)) = self.places.get(&item) {
                Arc::make_mut(&mut self.parts[*part])[*at].1 = vector;
                continue;
            }
            if self.parts.last().is_none_or(|part| part.len() == TOGETHER) {
                self.parts.push(Arc::new(Vec::with_capacity(TOGETHER)));
            }
            let part = self.parts.len() - 1;
            self.places.insert(item, (part, self.parts[part].len()));
            Arc::make_mut(&mut self.parts[part]).push((item, vector));
        }
    }

    fn of(&self, item: i64) -> Option<Vector> {
        let (part, at) = self.places.get(&item)?;
        Some(self.parts[*part][*at].1.clone())
    }

    /// Answers with how near each lies to this one.
    fn compare(&self, to: Vector, answer: oneshot::Sender<Near>) {
        let parts = self.parts.clone();
        spawn_blocking(move || {
            let all = parts.iter().flat_map(|part| part.iter());
            let near = all.map(|(item, vector)| (likeness(&to, vector), *item));
            // Whoever asked may be gone.
            drop(answer.send(near.collect()));
        });
    }
}

/// How alike two vectors of length 1 are.
fn likeness(one: &[f32], other: &[f32]) -> f32 {
    // Eight sums side by side: the processor does them at once.
    let mut sums = [0.0; 8];
    for (a, b) in one.as_chunks::<8>().0.iter().zip(other.as_chunks::<8>().0) {
        for n in 0..8 {
            sums[n] += a[n] * b[n];
        }
    }
    sums.iter().sum()
}
