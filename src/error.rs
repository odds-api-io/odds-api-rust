use std::fmt;
use std::time::Duration;

/// Result with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong. No variant ever contains the API key.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The API answered with a non-2xx status.
    #[error(transparent)]
    Api(Box<ApiError>),
    /// The request failed before a complete response arrived.
    #[error("request failed: {0}")]
    Transport(#[source] reqwest::Error),
    /// The response was not the JSON this version expects.
    #[error("could not decode the {path} response: {source}")]
    Decode {
        path: String,
        #[source]
        source: serde_json::Error,
    },
    /// A parameter is missing or invalid; nothing was sent.
    #[error("invalid parameter: {0}")]
    InvalidParameter(String),
}

impl Error {
    /// The API error, when the server answered.
    pub fn as_api(&self) -> Option<&ApiError> {
        match self {
            Error::Api(e) => Some(e),
            _ => None,
        }
    }

    /// The HTTP status, when the server answered.
    pub fn status(&self) -> Option<u16> {
        self.as_api().map(|e| e.status)
    }

    /// `true` on 429.
    pub fn is_rate_limited(&self) -> bool {
        self.status() == Some(429)
    }

    /// `true` on 404.
    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }
}

/// A non-2xx response.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ApiError {
    pub status: u16,
    /// The server's own message, or the raw body.
    pub message: String,
    /// The raw response body.
    pub body: String,
    /// How long the server asked to wait (`Retry-After`).
    pub retry_after: Option<Duration>,
    pub rate_limit: Option<RateLimit>,
    /// Request path, without the query.
    pub path: String,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} returned {}: {}", self.path, self.status, self.message)
    }
}

impl std::error::Error for ApiError {}

/// The `X-RateLimit-*` headers of a response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RateLimit {
    pub limit: Option<i64>,
    pub remaining: Option<i64>,
    /// When the window resets, as sent by the server.
    pub reset: Option<String>,
}
