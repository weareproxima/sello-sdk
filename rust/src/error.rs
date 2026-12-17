use std::fmt;

use crate::types::{Document, ProblemDetails};

/// Every error the SDK returns.
#[derive(Debug)]
pub enum Error {
    /// The platform answered with an error.
    Api(Box<ApiError>),
    /// The platform couldn't be reached, or the connection dropped.
    Connection(reqwest::Error),
    /// The request took longer than its timeout.
    Timeout,
    /// An answer that isn't what the contract says.
    Decode(serde_json::Error),
    /// The client can't be made as it was set up (no API key…).
    Config(String),
    /// A webhook's signature doesn't verify: refuse the request.
    WebhookVerification {
        /// `malformed`, `expired` or `mismatch`.
        reason: &'static str,
        message: &'static str,
    },
    /// `documents().wait_for` ran out of time with the document still `QUEUED`.
    WaitTimeout(Box<Document>),
    /// Sello Chat's answer failed: the server's sentence for the person, in
    /// Spanish (the technical error stays in its log).
    ChatAnswer(String),
}

/// An error the platform answered with: its status and its problem (RFC 9457),
/// whose `r#type` says which one —compare it with [`crate::problem_types`]— and
/// whose `detail` is written for a person, in Spanish.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub problem: ProblemDetails,
    /// The request's `X-Flow-ID`: give it to Sello's support.
    pub flow_id: Option<String>,
}

impl ApiError {
    /// Whether the problem is of `type`, one of [`crate::problem_types`].
    pub fn is_problem(&self, r#type: &str) -> bool {
        self.problem.r#type == r#type
    }
}

impl Error {
    /// The API's error, if it's one.
    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Error::Api(e) => Some(e),
            _ => None,
        }
    }

    /// Whether it's the API's problem of `type`.
    pub fn is_problem(&self, r#type: &str) -> bool {
        self.api().is_some_and(|e| e.is_problem(r#type))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(e) => {
                write!(f, "sello: {} {}", e.status, e.problem.title)?;
                if let Some(d) = &e.problem.detail {
                    write!(f, ": {d}")?;
                }
                Ok(())
            }
            Error::Connection(e) => write!(f, "sello: {e}"),
            Error::Timeout => write!(f, "sello: the request timed out"),
            Error::Decode(e) => write!(f, "sello: decoding the answer: {e}"),
            Error::Config(m) => write!(f, "sello: {m}"),
            Error::WebhookVerification { message, .. } => write!(f, "sello: webhook: {message}"),
            Error::WaitTimeout(d) => write!(f, "sello: document {} is still {}", d.id, d.status),
            Error::ChatAnswer(m) => write!(f, "sello: {m}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Connection(e) => Some(e),
            Error::Decode(e) => Some(e),
            _ => None,
        }
    }
}

/// The SDK's result.
pub type Result<T, E = Error> = std::result::Result<T, E>;
