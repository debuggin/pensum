//! Turns a text into the vector it is found by: EmbeddingGemma, 4-bit, 768 numbers, on the processor.
//!
//! One task owns the model. Texts wait in its queue; several runs of the model go on side by side, each with some of
//! the texts that wait. A question goes before the texts of items, so that nobody waits for those.

use crate::config::Model;
use anyhow::{Context, Result, anyhow};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use std::collections::VecDeque;
use std::fs::File;
use std::sync::Arc;
use tokenizers::Tokenizer;
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinSet, spawn_blocking};

/// The way vectors are made: this model, these words and this length. Whoever changes any of it raises the number, and
/// the store makes its vectors anew.
pub const WAY: i64 = 1;

/// How much of a text is read; what a longer one holds beyond that is found by its words only.
const MAX_TOKENS: usize = 256;

/// So many runs go on side by side, each on a session of its own and on one thread.
const RUNS: usize = 8;

/// The most bytes in a run of several texts, each counted as long as the longest: two or three questions. A longer
/// text runs alone.
const RUN_BYTES: usize = 256;

pub type Vector = Vec<f32>;

/// A text whose vector is asked for.
pub struct Waiting {
    pub text: String,
    pub is_question: bool,
    pub answer: oneshot::Sender<Result<Vector>>,
}

/// The way to the model.
#[derive(Clone)]
pub struct Embedder {
    queue: mpsc::UnboundedSender<Waiting>,
}

impl Embedder {
    /// Loads the model and answers with it.
    pub async fn load(model: &Model) -> Result<Self> {
        let weights = model.folder.join("model_q4.onnx");
        let words = model.folder.join("tokenizer.json");
        for file in [&model.runtime, &weights, &words] {
            File::open(file).with_context(|| file.display().to_string())?;
        }
        let environment = ort::init_from(&model.runtime)
            .map_err(|e| anyhow!("{}: {e}", model.runtime.display()))?
            .build()
            .map_err(|e| anyhow!("{}: {e}", model.runtime.display()))?;
        // Each of these takes seconds, so they are loaded side by side.
        let file = words.clone();
        let tokenizer = spawn_blocking(move || Tokenizer::from_file(file));
        let environment = Arc::new(environment);
        let mut loading = JoinSet::new();
        for _ in 0..RUNS {
            let (environment, weights) = (environment.clone(), weights.clone());
            loading.spawn_blocking(move || -> ort::Result<Session> {
                Session::builder(&environment)?
                    // A run stays on the thread it begins on: more would spend most of their time waking each other.
                    .with_intra_threads(1)?
                    .commit_from_file(&weights)
            });
        }
        let mut sessions = Vec::new();
        while let Some(session) = loading.join_next().await {
            sessions.push(session?.map_err(|e| anyhow!("{}: {e}", weights.display()))?);
        }
        let tokenizer = tokenizer.await?;
        let tokenizer = tokenizer.map_err(|e| anyhow!("{}: {e}", words.display()))?;
        let (embedder, queue) = Self::new();
        tokio::spawn(serve(environment, Arc::new(tokenizer), sessions, queue));
        Ok(embedder)
    }

    /// With the queue that whoever makes the vectors answers.
    pub fn new() -> (Self, mpsc::UnboundedReceiver<Waiting>) {
        let (queue, waiting) = mpsc::unbounded_channel();
        (Self { queue }, waiting)
    }

    /// The vectors of these questions. The words before each are those the model was trained to see there.
    pub async fn questions(&self, questions: &[String]) -> Result<Vec<Vector>> {
        let texts = questions
            .iter()
            .map(|question| format!("task: search result | query: {question}"));
        self.embed(texts, true).await
    }

    /// The vectors by which items with these titles and texts are found.
    pub async fn items(&self, items: &[(&str, &str)]) -> Result<Vec<Vector>> {
        let texts = items
            .iter()
            .map(|(title, text)| format!("title: {title} | text: {text}"));
        self.embed(texts, false).await
    }

    async fn embed(
        &self,
        texts: impl Iterator<Item = String>,
        is_question: bool,
    ) -> Result<Vec<Vector>> {
        let mut answers = Vec::new();
        for text in texts {
            let (answer, answered) = oneshot::channel();
            let waiting = Waiting {
                text,
                is_question,
                answer,
            };
            self.queue.send(waiting).ok().context("the model is gone")?;
            answers.push(answered);
        }
        let mut vectors = Vec::new();
        for answer in answers {
            vectors.push(answer.await.context("the model broke off")??);
        }
        Ok(vectors)
    }
}

/// Runs the model for all that waits. A session lives in its environment.
async fn serve(
    _environment: Arc<Environment>,
    tokenizer: Arc<Tokenizer>,
    mut free: Vec<Session>,
    mut queue: mpsc::UnboundedReceiver<Waiting>,
) {
    let (mut questions, mut others) = (VecDeque::new(), VecDeque::new());
    let mut runs = JoinSet::new();
    let mut new = Vec::new();
    loop {
        while let Some(session) = free.pop() {
            let mut texts = next(&mut questions);
            if texts.is_empty() {
                texts = next(&mut others);
            }
            if texts.is_empty() {
                free.push(session);
                break;
            }
            let tokenizer = tokenizer.clone();
            runs.spawn_blocking(move || run(session, &tokenizer, texts));
        }
        tokio::select! {
            count = queue.recv_many(&mut new, 64) => match count {
                0 => return,
                _ => for text in new.drain(..) {
                    if text.is_question { &mut questions } else { &mut others }.push_back(text);
                },
            },
            Some(ended) = runs.join_next() => match ended {
                Ok(session) => free.push(session),
                Err(_) => return, // the runtime is ending
            },
        }
    }
}

/// The texts of the next run, those that wait the longest.
fn next(waiting: &mut VecDeque<Waiting>) -> Vec<Waiting> {
    let mut texts: Vec<Waiting> = Vec::new();
    let mut longest = 0;
    while let Some(text) = waiting.front() {
        longest = longest.max(text.text.len());
        if !texts.is_empty() && longest * (texts.len() + 1) > RUN_BYTES {
            break;
        }
        texts.extend(waiting.pop_front());
    }
    texts
}

fn run(mut session: Session, tokenizer: &Tokenizer, texts: Vec<Waiting>) -> Session {
    match vectors(&mut session, tokenizer, &texts) {
        Ok(vectors) => {
            for (text, vector) in texts.into_iter().zip(vectors) {
                // Whoever asked may be gone.
                drop(text.answer.send(Ok(vector)));
            }
        }
        Err(e) => {
            for text in texts {
                drop(text.answer.send(Err(anyhow!("the model failed: {e}"))));
            }
        }
    }
    session
}

fn vectors(
    session: &mut Session,
    tokenizer: &Tokenizer,
    texts: &[Waiting],
) -> tokenizers::Result<Vec<Vector>> {
    let mut tokens: Vec<Vec<i64>> = Vec::new();
    for waiting in texts {
        let words = tokenizer.encode(waiting.text.as_str(), true)?;
        let words = words.get_ids().iter().take(MAX_TOKENS);
        tokens.push(words.map(|&n| i64::from(n)).collect());
    }
    let longest = tokens.iter().map(Vec::len).max().unwrap_or(0);
    let tensor = |number: fn(Option<&i64>) -> i64| {
        let numbers = tokens
            .iter()
            .flat_map(|t| (0..longest).map(|n| number(t.get(n))));
        let numbers: Vec<i64> = numbers.collect();
        Tensor::from_array(([texts.len(), longest], numbers))
    };
    let words = tensor(|token| token.copied().unwrap_or(0))?;
    let mask = tensor(|token| i64::from(token.is_some()))?;
    let found = session.run(ort::inputs![words, mask])?;
    // Output 0 is a vector for each token, output 1 the one for the whole text.
    let (_, numbers) = found[1].try_extract_tensor::<f32>()?;
    let vectors = numbers.chunks_exact(numbers.len() / texts.len());
    Ok(vectors
        .map(|vector| {
            let size = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
            vector.iter().map(|v| v / size).collect()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(lengths: &[usize]) -> Vec<usize> {
        let waiting = lengths.iter().map(|&n| Waiting {
            text: "x".repeat(n),
            is_question: true,
            answer: oneshot::channel().0,
        });
        let mut waiting: VecDeque<Waiting> = waiting.collect();
        std::iter::from_fn(|| Some(next(&mut waiting).len()).filter(|&n| n > 0)).collect()
    }

    #[test]
    fn questions_run_together_and_a_long_text_alone() {
        assert_eq!(runs(&[100; 5]), [2, 2, 1]);
        assert_eq!(runs(&[100, 100, 2048, 100]), [2, 1, 1]);
    }
}
