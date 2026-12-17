//! The client of Sello's e-invoicing platform (`api.sello.tax`): it emits,
//! reads, corrects, cancels and annuls electronic tax documents with an API key
//! of one organization and one environment.
//!
//! ```no_run
//! # async fn run() -> sello_sdk::Result<()> {
//! use std::time::Duration;
//!
//! let client = sello_sdk::Client::new()?; // SELLO_API_KEY: sello_test_… or sello_prod_…
//! let body = sello_sdk::CreateDocument { content: serde_json::json!({ "identificacion": {} }), ..Default::default() };
//! let doc = client.documents().create(&body).wait(Duration::from_secs(5)).await?;
//! # Ok(()) }
//! ```

pub mod chat;
mod client;
mod error;
mod file;
mod nullable;
mod resources;
mod types;
pub mod webhooks;

pub mod hn;
pub mod sv;

pub use client::{
    environment_of, Client, ClientBuilder, Empty, FileOut, Json, Output, Page, PageOf, Request,
    DEFAULT_BASE_URL, VERSION,
};
pub use error::{ApiError, Error, Result};
pub use file::File;
pub use resources::*;
pub use types::*;
