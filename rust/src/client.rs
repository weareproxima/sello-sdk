use std::future::{Future, IntoFuture};
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{self, Stream};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::error::{ApiError, Error, Result};
use crate::file::{filename_of, File};
use crate::types::{Document, DocumentStatus, Environment, Issuer, ProblemDetails};

/// The platform's URL.
pub const DEFAULT_BASE_URL: &str = "https://api.sello.tax";
/// This SDK's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);

/// The client of Sello's e-invoicing platform (`api.sello.tax`), with an API key
/// of one organization and one environment. Cheap to clone.
///
/// ```no_run
/// # async fn run() -> sello_sdk::Result<()> {
/// let client = sello_sdk::Client::new()?; // SELLO_API_KEY
/// let doc = client
///     .documents()
///     .create(&sello_sdk::CreateDocument { content: serde_json::json!({}), ..Default::default() })
///     .await?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
    timeout: Duration,
    max_retries: u32,
    headers: HeaderMap,
    issuer: Mutex<Option<Issuer>>,
}

/// Sets up a [`Client`].
#[derive(Default)]
pub struct ClientBuilder {
    api_key: Option<String>,
    base_url: Option<String>,
    timeout: Option<Duration>,
    max_retries: Option<u32>,
    http: Option<reqwest::Client>,
    headers: HeaderMap,
}

impl ClientBuilder {
    /// The platform's API key (`sello_test_…` or `sello_prod_…`); `SELLO_API_KEY` by default.
    pub fn api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(key.into());
        self
    }
    /// `SELLO_BASE_URL`, or [`DEFAULT_BASE_URL`], by default.
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }
    /// How long each attempt of a request may take: 60 seconds by default.
    pub fn timeout(mut self, d: Duration) -> Self {
        self.timeout = Some(d);
        self
    }
    /// How many times a failed request is tried again: 2 by default.
    pub fn max_retries(mut self, n: u32) -> Self {
        self.max_retries = Some(n);
        self
    }
    /// The `reqwest::Client` requests go through.
    pub fn http_client(mut self, c: reqwest::Client) -> Self {
        self.http = Some(c);
        self
    }
    /// A header sent with every request.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        if let (Ok(n), Ok(v)) = (HeaderName::try_from(name), HeaderValue::try_from(value)) {
            self.headers.insert(n, v);
        }
        self
    }

    pub fn build(self) -> Result<Client> {
        let api_key = self
            .api_key
            .or_else(|| std::env::var("SELLO_API_KEY").ok())
            .filter(|k| !k.is_empty())
            .ok_or_else(|| {
                Error::Config(
                    "no API key: pass one or set SELLO_API_KEY (sello_test_… or sello_prod_…)"
                        .into(),
                )
            })?;
        let base_url = self
            .base_url
            .or_else(|| std::env::var("SELLO_BASE_URL").ok())
            .unwrap_or_else(|| DEFAULT_BASE_URL.into())
            .trim_end_matches('/')
            .to_string();
        Ok(Client {
            inner: Arc::new(Inner {
                http: self.http.unwrap_or_default(),
                api_key,
                base_url,
                timeout: self.timeout.unwrap_or(Duration::from_secs(60)),
                max_retries: self.max_retries.unwrap_or(2),
                headers: self.headers,
                issuer: Mutex::new(None),
            }),
        })
    }
}

impl Client {
    /// A client with `SELLO_API_KEY` and the defaults.
    pub fn new() -> Result<Self> {
        Self::builder().build()
    }

    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// The key's environment, by its prefix.
    pub fn environment(&self) -> Option<Environment> {
        environment_of(&self.inner.api_key)
    }

    pub(crate) fn request<O: Output>(&self, spec: Spec) -> Request<'_, O> {
        Request {
            client: self,
            spec,
            opts: Opts::default(),
            _o: PhantomData,
        }
    }

    /// The key's issuer (`GET /issuers/self`), asked for once.
    async fn self_issuer(&self) -> Result<Issuer> {
        let mut cached = self.inner.issuer.lock().await;
        if let Some(i) = cached.as_ref() {
            return Ok(i.clone());
        }
        let issuer: Issuer = self.organization().retrieve_issuer().await?;
        *cached = Some(issuer.clone());
        Ok(issuer)
    }

    // What the SDK completes from the key's issuer.
    async fn complete(&self, autofill: Autofill, body: &mut Value) -> Result<()> {
        fn missing(o: &serde_json::Map<String, Value>, k: &str) -> bool {
            !matches!(o.get(k), Some(Value::String(s)) if !s.is_empty())
        }
        let Some(obj) = body.as_object_mut() else {
            return Ok(());
        };
        let needs = match autofill {
            Autofill::Document => missing(obj, "country") || missing(obj, "issuer_id"),
            Autofill::Batch => {
                missing(obj, "country")
                    || obj
                        .get("documents")
                        .and_then(Value::as_array)
                        .is_some_and(|ds| {
                            ds.iter()
                                .any(|d| d.as_object().is_some_and(|o| missing(o, "issuer_id")))
                        })
            }
        };
        let issuer = if needs {
            Some(self.self_issuer().await?)
        } else {
            None
        };
        if let Some(i) = &issuer {
            if missing(obj, "country") {
                obj.insert("country".into(), Value::String(i.country.clone()));
            }
        }
        match autofill {
            Autofill::Document => {
                if let Some(i) = &issuer {
                    if missing(obj, "issuer_id") {
                        obj.insert("issuer_id".into(), Value::String(i.id.clone()));
                    }
                }
            }
            Autofill::Batch => {
                for d in obj
                    .get_mut("documents")
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    let Some(d) = d.as_object_mut() else { continue };
                    if let Some(i) = &issuer {
                        if missing(d, "issuer_id") {
                            d.insert("issuer_id".into(), Value::String(i.id.clone()));
                        }
                    }
                    if missing(d, "idempotency_key") {
                        d.insert(
                            "idempotency_key".into(),
                            Value::String(uuid::Uuid::new_v4().to_string()),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    async fn send(&self, mut spec: Spec, opts: &Opts) -> Result<reqwest::Response> {
        if let (Some(a), Some(body)) = (spec.autofill, spec.body.as_mut()) {
            self.complete(a, body).await?;
        }
        let inner = &self.inner;
        let mut url = format!("{}{}", inner.base_url, spec.path);
        if !spec.query.is_empty() {
            let q: Vec<String> = spec
                .query
                .iter()
                .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
                .collect();
            url.push('?');
            url.push_str(&q.join("&"));
        }
        let mut headers = HeaderMap::new();
        let set = |h: &mut HeaderMap, k: &'static str, v: &str| {
            if let Ok(v) = HeaderValue::from_str(v) {
                h.insert(k, v);
            }
        };
        set(
            &mut headers,
            "authorization",
            &format!("Bearer {}", inner.api_key),
        );
        set(
            &mut headers,
            "accept",
            spec.accept.unwrap_or("application/json"),
        );
        set(
            &mut headers,
            "user-agent",
            &format!("sello-sdk-rust/{VERSION}"),
        );
        if spec.idempotency_key {
            let key = opts
                .idempotency_key
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            set(&mut headers, "idempotency-key", &key);
        }
        if let (true, Some(w)) = (spec.prefer, opts.wait) {
            set(
                &mut headers,
                "prefer",
                &format!("wait={}", w.as_secs_f64().round() as u64),
            );
        }
        if let Some(f) = &opts.flow_id {
            set(&mut headers, "x-flow-id", f);
        }
        headers.extend(inner.headers.clone());
        headers.extend(opts.headers.clone());
        let payload = match &spec.body {
            Some(b) => {
                set(&mut headers, "content-type", "application/json");
                Some(serde_json::to_vec(b).map_err(Error::Decode)?)
            }
            None => None,
        };
        let retries = opts.max_retries.unwrap_or(inner.max_retries);
        let timeout = opts.timeout.unwrap_or(inner.timeout);

        let mut attempt = 0u32;
        loop {
            let mut req = inner
                .http
                .request(spec.method.clone(), &url)
                .headers(headers.clone())
                .timeout(timeout);
            if let Some(p) = &payload {
                req = req.body(p.clone());
            }
            match req.send().await {
                Err(e) => {
                    if spec.retry_safe && attempt < retries {
                        tokio::time::sleep(backoff(attempt)).await;
                        attempt += 1;
                        continue;
                    }
                    return Err(if e.is_timeout() {
                        Error::Timeout
                    } else {
                        Error::Connection(e)
                    });
                }
                Ok(res) if res.status().is_success() => return Ok(res),
                Ok(res) => {
                    let status = res.status();
                    let wait = retry_after(res.headers()).unwrap_or_else(|| backoff(attempt));
                    let error = api_error(res).await;
                    if attempt < retries
                        && retryable(status, spec.retry_safe)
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
    }

    pub(crate) async fn wait_for(&self, document_id: &str, timeout: Duration) -> Result<Document> {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut interval = Duration::from_secs(1);
        loop {
            let doc: Document = self.documents().retrieve(document_id).await?;
            if doc.status != DocumentStatus::Queued {
                return Ok(doc);
            }
            if tokio::time::Instant::now() + interval > deadline {
                return Err(Error::WaitTimeout(Box::new(doc)));
            }
            tokio::time::sleep(interval).await;
            interval = (interval * 3 / 2).min(Duration::from_secs(10));
        }
    }
}

/// The environment of an API key, by its prefix.
pub fn environment_of(api_key: &str) -> Option<Environment> {
    if api_key.starts_with("sello_test_") {
        Some(Environment::Test)
    } else if api_key.starts_with("sello_prod_") {
        Some(Environment::Production)
    } else {
        None
    }
}

pub(crate) async fn api_error(res: reqwest::Response) -> Error {
    let status = res.status().as_u16();
    let flow_id = res
        .headers()
        .get("x-flow-id")
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let reason = res
        .status()
        .canonical_reason()
        .unwrap_or("Error")
        .to_string();
    let text = res.text().await.unwrap_or_default();
    let mut problem =
        serde_json::from_str::<ProblemDetails>(&text).unwrap_or_else(|_| ProblemDetails {
            r#type: "about:blank".into(),
            title: reason.clone(),
            status: status as i32,
            detail: (!text.is_empty()).then(|| text.chars().take(500).collect()),
            ..Default::default()
        });
    if problem.r#type.is_empty() {
        problem.r#type = "about:blank".into();
    }
    if problem.title.is_empty() {
        problem.title = reason;
    }
    Error::Api(Box::new(ApiError {
        status,
        problem,
        flow_id,
    }))
}

/// `429` always —nothing was done—, the rest only for what's safe to send again.
fn retryable(status: StatusCode, safe: bool) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS
        || safe && (status == StatusCode::REQUEST_TIMEOUT || status.is_server_error())
}

/// 0.5 s, 1 s, 2 s… up to 8 s, with jitter.
pub(crate) fn backoff(attempt: u32) -> Duration {
    let base = (0.5 * 2f64.powi(attempt as i32)).min(8.0);
    let jitter = 0.75 + (uuid::Uuid::new_v4().as_u128() % 1000) as f64 / 4000.0;
    Duration::from_secs_f64(base * jitter)
}

/// `Retry-After`: seconds, or an HTTP date.
pub(crate) fn retry_after(h: &HeaderMap) -> Option<Duration> {
    let v = h.get("retry-after")?.to_str().ok()?.trim();
    if let Ok(s) = v.parse::<u64>() {
        return Some(Duration::from_secs(s));
    }
    let when = httpdate::parse_http_date(v).ok()?;
    Some(
        when.duration_since(std::time::SystemTime::now())
            .unwrap_or_default(),
    )
}

// Everything but RFC 3986's unreserved characters, as encodeURIComponent does
// but for its !'()*.
const UNRESERVED: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, UNRESERVED).to_string()
}

/// A path segment, escaped.
pub(crate) fn seg(s: &str) -> String {
    enc(s)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Autofill {
    Document,
    Batch,
}

/// A request as the generated resources describe it.
#[derive(Clone, Debug)]
pub(crate) struct Spec {
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Option<Value>,
    pub idempotency_key: bool,
    pub prefer: bool,
    pub accept: Option<&'static str>,
    pub retry_safe: bool,
    pub autofill: Option<Autofill>,
}

impl Spec {
    pub fn new(method: Method, path: String) -> Self {
        Spec {
            method,
            path,
            query: vec![],
            body: None,
            idempotency_key: false,
            prefer: false,
            accept: None,
            retry_safe: true,
            autofill: None,
        }
    }

    pub fn body<T: Serialize>(mut self, body: &T) -> Self {
        // A body that can't be encoded would be a bug of the generated types.
        self.body = Some(serde_json::to_value(body).expect("the request's body encodes as JSON"));
        self
    }
}

/// Builds a query from the members that are set.
#[derive(Default)]
pub(crate) struct Query(pub Vec<(String, String)>);

impl Query {
    pub fn add(&mut self, name: &str, v: Option<impl ToString>) {
        if let Some(v) = v {
            self.0.push((name.into(), v.to_string()));
        }
    }

    pub fn add_all<T: ToString>(&mut self, name: &str, vs: &Option<Vec<T>>, comma: bool) {
        let Some(vs) = vs.as_ref().filter(|v| !v.is_empty()) else {
            return;
        };
        if comma {
            self.0.push((
                name.into(),
                vs.iter().map(T::to_string).collect::<Vec<_>>().join(","),
            ));
        } else {
            self.0
                .extend(vs.iter().map(|v| (name.to_string(), v.to_string())));
        }
    }
}

#[derive(Clone, Default)]
struct Opts {
    idempotency_key: Option<String>,
    wait: Option<Duration>,
    flow_id: Option<String>,
    timeout: Option<Duration>,
    max_retries: Option<u32>,
    headers: HeaderMap,
}

/// What an answer is read as.
pub trait Output: Send + 'static {
    type Value: Send;
    #[doc(hidden)]
    fn read(res: reqwest::Response) -> impl Future<Output = Result<Self::Value>> + Send;
}

/// A JSON answer, as `T`.
pub struct Json<T>(PhantomData<fn() -> T>);
/// A file.
pub struct FileOut;
/// No answer.
pub struct Empty;
/// A page of `T`.
pub struct PageOf<T>(PhantomData<fn() -> T>);

impl<T: DeserializeOwned + Send + 'static> Output for Json<T> {
    type Value = T;
    async fn read(res: reqwest::Response) -> Result<T> {
        let bytes = res.bytes().await.map_err(Error::Connection)?;
        serde_json::from_slice(&bytes).map_err(Error::Decode)
    }
}

impl Output for FileOut {
    type Value = File;
    async fn read(res: reqwest::Response) -> Result<File> {
        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let filename = res
            .headers()
            .get("content-disposition")
            .and_then(|v| v.to_str().ok())
            .and_then(filename_of);
        let data = res.bytes().await.map_err(Error::Connection)?.to_vec();
        Ok(File {
            data,
            content_type,
            filename,
        })
    }
}

impl Output for Empty {
    type Value = ();
    async fn read(_: reqwest::Response) -> Result<()> {
        Ok(())
    }
}

impl<T: DeserializeOwned + Send + 'static> Output for PageOf<T> {
    type Value = Page<T>;
    async fn read(res: reqwest::Response) -> Result<Page<T>> {
        Json::<Page<T>>::read(res).await
    }
}

/// One page of a list: its items and where the next one starts.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// The next page's cursor; `None` on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl<T> Page<T> {
    pub fn has_next_page(&self) -> bool {
        self.next.as_deref().is_some_and(|n| !n.is_empty())
    }
}

/// A request, to `.await`, with the options it may take first.
#[must_use = "a request does nothing until it's awaited"]
pub struct Request<'a, O: Output> {
    client: &'a Client,
    spec: Spec,
    opts: Opts,
    _o: PhantomData<O>,
}

impl<'a, O: Output> Request<'a, O> {
    /// The request's `Idempotency-Key`, where the operation takes one; the SDK
    /// makes one otherwise, and sends the same one in its retries.
    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.opts.idempotency_key = Some(key.into());
        self
    }
    /// How long to wait for the tax authority's verdict, up to 10 seconds
    /// (`Prefer: wait`), where the operation takes it.
    pub fn wait(mut self, d: Duration) -> Self {
        self.opts.wait = Some(d);
        self
    }
    /// The request's `X-Flow-ID`.
    pub fn flow_id(mut self, id: impl Into<String>) -> Self {
        self.opts.flow_id = Some(id.into());
        self
    }
    /// This request's timeout, per attempt.
    pub fn timeout(mut self, d: Duration) -> Self {
        self.opts.timeout = Some(d);
        self
    }
    /// This request's retries.
    pub fn max_retries(mut self, n: u32) -> Self {
        self.opts.max_retries = Some(n);
        self
    }
    /// A header sent with this request.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        if let (Ok(n), Ok(v)) = (HeaderName::try_from(name), HeaderValue::try_from(value)) {
            self.opts.headers.insert(n, v);
        }
        self
    }

    /// Sends it.
    pub async fn send(self) -> Result<O::Value> {
        let res = self.client.send(self.spec, &self.opts).await?;
        O::read(res).await
    }
}

impl<'a, T: DeserializeOwned + Send + 'static> Request<'a, PageOf<T>> {
    /// Every item of every page, asking for each page as it's needed.
    pub fn into_stream(self) -> impl Stream<Item = Result<T>> + 'a {
        let Request {
            client, spec, opts, ..
        } = self;
        let state = (Some(String::new()), Vec::<T>::new().into_iter());
        stream::try_unfold(state, move |(mut cursor, mut items)| {
            let (spec, opts) = (spec.clone(), opts.clone());
            async move {
                loop {
                    if let Some(item) = items.next() {
                        return Ok(Some((item, (cursor, items))));
                    }
                    let Some(c) = cursor.take() else {
                        return Ok(None);
                    };
                    let mut spec = spec.clone();
                    spec.query.retain(|(k, _)| k != "cursor");
                    if !c.is_empty() {
                        spec.query.push(("cursor".into(), c));
                    }
                    let page = PageOf::<T>::read(client.send(spec, &opts).await?).await?;
                    cursor = page.next.filter(|n| !n.is_empty());
                    items = page.items.into_iter();
                }
            }
        })
    }
}

impl<'a, O: Output> IntoFuture for Request<'a, O> {
    type Output = Result<O::Value>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<O::Value>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.send())
    }
}
