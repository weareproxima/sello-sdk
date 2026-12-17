//! The client of Sello Chat (`api.chat.sello.tax`): answers about electronic
//! invoicing, citing the official documentation.
//!
//! ```no_run
//! # async fn run() -> sello_sdk::Result<()> {
//! use sello_sdk::chat::{Client, Question};
//!
//! let chat = Client::new(); // SELLO_CHAT_API_KEY, or a visitor's
//! let question = Question {
//!     question: "¿Cuándo vence un DTE en contingencia?".into(),
//!     jurisdiction: Some("SV".into()),
//!     ..Default::default()
//! };
//! let answer = chat.ask(&question).await?;
//! println!("{}", answer.text);
//! # Ok(()) }
//! ```

mod types;

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{self, Stream, StreamExt};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;

pub use types::*;

use crate::client::{api_error, backoff, retry_after, seg};
use crate::error::{Error, Result};
use crate::VERSION;

/// Sello Chat's URL.
pub const DEFAULT_BASE_URL: &str = "https://api.chat.sello.tax";
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);

/// One event of an answer, as the server streams it.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The question as the server read it, first.
    Question(AskedQuestion),
    /// The review of the document the question carried (a DTE in JSON, another
    /// country's in XML).
    Validation(Validation),
    /// The paragraphs the answer may cite, by their key (`F3`, `V1`).
    Fragments(BTreeMap<String, Fragment>),
    /// A piece of the answer's text, in Markdown.
    Token(String),
    /// What the answer took.
    Metrics(Metrics),
    /// Questions the documentation answers, to ask next.
    Related(Related),
    /// The verifier's verdict on each cited claim.
    Citations(Citations),
    /// The answer is done: the last event.
    Done,
    /// An event this version doesn't know: take it as it comes, or ignore it.
    Unknown {
        /// Its name in the stream.
        name: String,
        /// Its data, as it came.
        data: String,
    },
}

/// A whole answer: what [`Client::ask`] collects of its events.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// The question's id: what [`Client::rate`] takes.
    pub id: String,
    /// The question as the server read it.
    pub question: AskedQuestion,
    /// The answer, in Markdown; it cites as `[F3]` or `[V1]`, the keys of
    /// `fragments`.
    pub text: String,
    /// The paragraphs it may cite, by their key.
    pub fragments: BTreeMap<String, Fragment>,
    /// Only when the question carried a document.
    pub validation: Option<Validation>,
    /// What the answer took.
    pub metrics: Option<Metrics>,
    /// Questions the documentation answers, to ask next.
    pub related: Option<Related>,
    /// The verifier's verdict on each cited claim.
    pub citations: Option<Citations>,
}

/// An answer's events, as [`Client::stream`] gives them.
pub type EventStream = Pin<Box<dyn Stream<Item = Result<Event>> + Send>>;

/// The client of Sello Chat. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    api_key: Option<String>,
    base_url: String,
    timeout: Duration,
    max_retries: u32,
}

/// Sets up a [`Client`].
#[derive(Default)]
pub struct ClientBuilder {
    api_key: Option<String>,
    base_url: Option<String>,
    timeout: Option<Duration>,
    max_retries: Option<u32>,
    http: Option<reqwest::Client>,
}

impl ClientBuilder {
    /// A personal API key of Sello Chat Pro or Equipo (`sello_…`);
    /// `SELLO_CHAT_API_KEY` by default. Without one (or with an empty one), the
    /// requests are a visitor's, with a visitor's quota.
    pub fn api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(key.into());
        self
    }
    /// `SELLO_CHAT_BASE_URL`, or [`DEFAULT_BASE_URL`], by default.
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }
    /// How long a request may take until its answer starts: 60 seconds by
    /// default. An answer's stream isn't bounded by it.
    pub fn timeout(mut self, d: Duration) -> Self {
        self.timeout = Some(d);
        self
    }
    /// How many times a request refused for the quota (429) or unavailable
    /// (503) is tried again: 2 by default.
    pub fn max_retries(mut self, n: u32) -> Self {
        self.max_retries = Some(n);
        self
    }
    /// The `reqwest::Client` requests go through.
    pub fn http_client(mut self, c: reqwest::Client) -> Self {
        self.http = Some(c);
        self
    }

    /// The client.
    pub fn build(self) -> Client {
        Client {
            inner: Arc::new(Inner {
                http: self.http.unwrap_or_default(),
                api_key: self
                    .api_key
                    .or_else(|| std::env::var("SELLO_CHAT_API_KEY").ok())
                    .filter(|k| !k.is_empty()),
                base_url: self
                    .base_url
                    .or_else(|| std::env::var("SELLO_CHAT_BASE_URL").ok())
                    .unwrap_or_else(|| DEFAULT_BASE_URL.into())
                    .trim_end_matches('/')
                    .to_string(),
                timeout: self.timeout.unwrap_or(Duration::from_secs(60)),
                max_retries: self.max_retries.unwrap_or(2),
            }),
        }
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    /// A client with `SELLO_CHAT_API_KEY`, or a visitor's, and the defaults.
    pub fn new() -> Self {
        Self::builder().build()
    }

    /// Sets up a client.
    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// The answer's events as the server streams them: the question, the
    /// paragraphs it read, each piece of the text, the metrics… until
    /// [`Event::Done`]. A failed answer is [`Error::ChatAnswer`].
    pub async fn stream(&self, question: &Question) -> Result<EventStream> {
        let body = serde_json::to_vec(question).map_err(Error::Decode)?;
        let res = self
            .send(Method::POST, "/questions", Some(body), "text/event-stream")
            .await?;
        let sse = Sse {
            res,
            buf: Vec::new(),
            name: None,
            data: String::new(),
            lines: 0,
        };
        Ok(Box::pin(stream::unfold(Some(sse), |state| async move {
            let mut sse = state?;
            match sse.next().await {
                Ok(Some(Event::Done)) => Some((Ok(Event::Done), None)),
                Ok(Some(e)) => Some((Ok(e), Some(sse))),
                Ok(None) => None,
                Err(e) => Some((Err(e), None)),
            }
        })))
    }

    /// The whole answer to `question`, once it's done.
    pub async fn ask(&self, question: &Question) -> Result<Answer> {
        let mut events = self.stream(question).await?;
        let mut asked = None;
        let mut text = String::new();
        let mut fragments = BTreeMap::new();
        let (mut validation, mut metrics, mut related, mut citations) = (None, None, None, None);
        while let Some(e) = events.next().await {
            match e? {
                Event::Question(q) => asked = Some(q),
                Event::Token(t) => text.push_str(&t),
                Event::Fragments(f) => fragments.extend(f),
                Event::Validation(v) => validation = Some(v),
                Event::Metrics(m) => metrics = Some(m),
                Event::Related(r) => related = Some(r),
                Event::Citations(c) => citations = Some(c),
                _ => {}
            }
        }
        let question = asked.ok_or_else(|| {
            Error::Decode(serde::de::Error::custom(
                "the answer ended before its question",
            ))
        })?;
        Ok(Answer {
            id: question.id.clone(),
            question,
            text,
            fragments,
            validation,
            metrics,
            related,
            citations,
        })
    }

    /// The countries, their documentation, versions and example questions the
    /// server answers about.
    pub async fn configuration(&self) -> Result<Configuration> {
        self.json("/configuration").await
    }

    /// Questions a document of the documentation answers, for whoever names it
    /// (`@slug`) without asking anything.
    pub async fn suggestions(&self, slug: &str) -> Result<DocumentSuggestions> {
        self.json(&format!("/documents/{}/suggestions", seg(slug)))
            .await
    }

    /// Rates an answer: its `id` is the question's, as [`Answer::id`] has it.
    pub async fn rate(&self, rating: &Rating) -> Result<()> {
        let body = serde_json::to_vec(rating).map_err(Error::Decode)?;
        self.send(Method::POST, "/ratings", Some(body), "application/json")
            .await?;
        Ok(())
    }

    async fn json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let res = self
            .send(Method::GET, path, None, "application/json")
            .await?;
        let bytes = res.bytes().await.map_err(Error::Connection)?;
        serde_json::from_slice(&bytes).map_err(Error::Decode)
    }

    // The response once its headers came: the timeout bounds only that wait,
    // not an answer's stream.
    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
        accept: &str,
    ) -> Result<reqwest::Response> {
        let inner = &self.inner;
        let url = format!("{}{}", inner.base_url, path);
        let mut attempt = 0u32;
        loop {
            let mut req = inner
                .http
                .request(method.clone(), &url)
                .header("accept", accept)
                .header("user-agent", format!("sello-sdk-rust/{VERSION}"));
            if let Some(k) = &inner.api_key {
                req = req.bearer_auth(k);
            }
            if let Some(b) = &body {
                req = req
                    .header("content-type", "application/json")
                    .body(b.clone());
            }
            let res = match tokio::time::timeout(inner.timeout, req.send()).await {
                Err(_) => return Err(Error::Timeout),
                Ok(Err(e)) if e.is_timeout() => return Err(Error::Timeout),
                Ok(Err(e)) => return Err(Error::Connection(e)),
                Ok(Ok(res)) => res,
            };
            if res.status().is_success() {
                return Ok(res);
            }
            let status = res.status();
            let wait = retry_after(res.headers()).unwrap_or_else(|| backoff(attempt));
            let error = api_error(res).await;
            // Nothing was answered nor charged: the quota, or the server unavailable.
            if attempt < inner.max_retries
                && (status == StatusCode::TOO_MANY_REQUESTS
                    || status == StatusCode::SERVICE_UNAVAILABLE)
                && wait <= MAX_RETRY_AFTER
            {
                tokio::time::sleep(wait).await;
                attempt += 1;
                continue;
            }
            return Err(error);
        }
    }
}

// Reads text/event-stream: lines until a blank one make an event.
struct Sse {
    res: reqwest::Response,
    buf: Vec<u8>,
    name: Option<String>,
    data: String,
    lines: usize,
}

impl Sse {
    // The next event, or None at the end of the stream; an event without its
    // blank line at the end is dropped, as the format says.
    async fn next(&mut self) -> Result<Option<Event>> {
        loop {
            if let Some(i) = self.buf.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=i).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if let Some(e) = self.feed(&String::from_utf8_lossy(&line))? {
                    return Ok(Some(e));
                }
                continue;
            }
            match self.res.chunk().await.map_err(Error::Connection)? {
                Some(c) => self.buf.extend_from_slice(&c),
                None => return Ok(None),
            }
        }
    }

    fn feed(&mut self, line: &str) -> Result<Option<Event>> {
        if line.is_empty() {
            if self.lines == 0 && self.name.is_none() {
                return Ok(None);
            }
            let name = self.name.take().unwrap_or_else(|| "message".into());
            let data = std::mem::take(&mut self.data);
            self.lines = 0;
            return event(name, data).map(Some);
        }
        if let Some(v) = line.strip_prefix("event:") {
            self.name = Some(v.trim_start().to_string());
        } else if let Some(v) = line.strip_prefix("data:") {
            if self.lines > 0 {
                self.data.push('\n');
            }
            self.lines += 1;
            self.data.push_str(v.strip_prefix(' ').unwrap_or(v));
        }
        Ok(None)
    }
}

fn event(name: String, data: String) -> Result<Event> {
    fn parse<T: DeserializeOwned>(data: &str) -> Result<T> {
        serde_json::from_str(data).map_err(Error::Decode)
    }
    Ok(match name.as_str() {
        "question" => Event::Question(parse(&data)?),
        "validation" => Event::Validation(parse(&data)?),
        "fragments" => Event::Fragments(parse(&data)?),
        "token" => Event::Token(data),
        "metrics" => Event::Metrics(parse(&data)?),
        "related" => Event::Related(parse(&data)?),
        "citations" => Event::Citations(parse(&data)?),
        "done" => Event::Done,
        "fail" => return Err(Error::ChatAnswer(data)),
        _ => Event::Unknown { name, data },
    })
}
