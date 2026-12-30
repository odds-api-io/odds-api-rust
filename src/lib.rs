#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod client;
mod error;
pub mod params;
pub mod types;
#[cfg(feature = "ws")]
#[cfg_attr(docsrs, doc(cfg(feature = "ws")))]
pub mod ws;

pub use client::{Client, ClientBuilder, DroppingOddsPage, OddsSnapshot, UpdatedOdds, DEFAULT_BASE_URL};
pub use error::{ApiError, Error, RateLimit, Result};

/// Version of this crate, sent in the `User-Agent` header.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
