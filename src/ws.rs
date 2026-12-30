//! Real-time odds, scores and status over WebSocket.
//!
//! [`Stream`] reconnects on its own and resumes from the highest `seq` it has
//! seen, so missed updates are replayed. WebSocket access is a plan add-on.
//!
//! ```no_run
//! use odds_api_io::ws::{Config, Stream};
//!
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let mut stream = Stream::new(Config {
//!     api_key: std::env::var("ODDS_API_KEY")?,
//!     markets: vec!["ML".into(), "Totals".into()],
//!     sports: vec!["football".into()],
//!     ..Default::default()
//! })?;
//! loop {
//!     let msg = stream.next().await?;
//!     match msg.kind.as_str() {
//!         // `markets` is the complete set for (id, bookie): replace, do not merge.
//!         "created" | "updated" => println!("{} {} {}", msg.id, msg.bookie, msg.markets.len()),
//!         "deleted" | "no_markets" => println!("{} {} gone", msg.id, msg.bookie),
//!         // Rebuild from REST, then `stream.set_last_seq(snapshot.seq)`.
//!         "resync_required" => println!("resync: {:?}", msg.reason),
//!         _ => {}
//!     }
//! }
//! # }
//! ```

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
use tokio::time::Instant;
use yawc::{Frame, MaybeTlsStream, OpCode, Options, WebSocket, WebSocketError};

use crate::types::{Clock, Market, Score};

/// The production WebSocket endpoint.
pub const DEFAULT_URL: &str = "wss://api.odds-api.io/v3/ws";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A throttled key may open one new connection per minute.
const THROTTLE_WAIT: Duration = Duration::from_secs(60);
/// 403s retried after the server dropped a live connection; a restarting
/// server can refuse briefly, a revoked key must still stop the stream.
const FORBIDDEN_RETRIES: u32 = 3;

/// What to subscribe to, and how to reconnect.
#[derive(Clone)]
pub struct Config {
    /// Required.
    pub api_key: String,
    /// Overrides [`DEFAULT_URL`].
    pub url: String,
    /// Required for the odds channel, at most 40.
    pub markets: Vec<String>,
    /// `odds`, `scores`, `status`. Empty means odds only.
    pub channels: Vec<String>,
    /// Sport slugs, at most 10.
    pub sports: Vec<String>,
    /// League slugs, at most 20. Not together with `event_ids`.
    pub leagues: Vec<String>,
    /// At most 50. Not together with `leagues`.
    pub event_ids: Vec<i64>,
    /// `live` or `prematch`.
    pub status: Option<String>,
    /// Skip updates whose markets did not change.
    pub dedupe: bool,
    /// Resume point, from an earlier stream or `Client::odds_snapshot`.
    pub last_seq: Option<i64>,
    /// Failed reconnects in a row before giving up. `None` means no limit.
    pub max_reconnect_attempts: Option<u32>,
    /// Longest wait between reconnects.
    pub max_reconnect_delay: Duration,
    /// Reconnect when nothing, not even a ping, arrives for this long.
    pub read_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            url: DEFAULT_URL.into(),
            markets: vec![],
            channels: vec![],
            sports: vec![],
            leagues: vec![],
            event_ids: vec![],
            status: None,
            dedupe: false,
            last_seq: None,
            max_reconnect_attempts: None,
            max_reconnect_delay: Duration::from_secs(30),
            read_timeout: Duration::from_secs(90),
        }
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("url", &self.url)
            .field("markets", &self.markets)
            .field("channels", &self.channels)
            .field("last_seq", &self.last_seq)
            .finish_non_exhaustive()
    }
}

/// One message from the feed. Fields a message type does not use are empty.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Message {
    /// `welcome`, `created`, `updated`, `deleted`, `no_markets`, `score`,
    /// `status`, `clock`, `resync_required` or `replay_complete`. A message this version cannot
    /// read arrives as `undecodable`, with the reason in `warning`: reload that
    /// event over REST.
    #[serde(rename = "type", deserialize_with = "crate::types::de::string")]
    pub kind: String,
    #[serde(deserialize_with = "crate::types::de::opt_id")]
    pub seq: Option<i64>,
    #[serde(deserialize_with = "crate::types::de::opt_id")]
    pub timestamp: Option<i64>,
    /// Event id.
    #[serde(deserialize_with = "crate::types::de::id")]
    pub id: i64,
    #[serde(deserialize_with = "crate::types::de::string")]
    pub bookie: String,
    pub url: Option<String>,
    pub date: Option<String>,
    /// The complete set for `(id, bookie)`: replace, do not merge.
    #[serde(deserialize_with = "crate::types::de::or_default")]
    pub markets: Vec<Market>,
    pub scores: Option<Score>,
    pub clock: Option<Clock>,
    /// Event status, on `status` messages.
    pub status: Option<String>,
    /// On `resync_required`.
    pub reason: Option<String>,
    /// On `replay_complete`: `replayed`, `snapshot`, `resync_required` or `live`.
    pub outcome: Option<String>,
    /// On `replay_complete` and `resync_required`: the resume point you sent.
    pub last_seq: Option<i64>,
    /// On `replay_complete` and `resync_required`: the server's newest `seq`.
    pub current_seq: Option<i64>,
    pub message: Option<String>,
    pub warning: Option<String>,
}

/// Why the stream stopped, or why one connection ended.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The configuration is not usable; nothing was sent.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
    /// The server refused the connection: 400 for a bad filter, 401 for the
    /// key, 403 without WebSocket access, 429 when throttled.
    #[error("connection refused with status {status}")]
    #[non_exhaustive]
    Refused { status: u16 },
    /// A newer connection on the same key replaced this one.
    #[error("replaced by a newer connection on the same key")]
    Replaced,
    /// The server closed the connection.
    #[error("connection closed ({code:?}): {reason}")]
    #[non_exhaustive]
    Closed { code: Option<u16>, reason: String },
    /// Nothing arrived within the read timeout, or connecting took too long.
    #[error("timed out")]
    Timeout,
    /// The connection failed.
    #[error("connection failed: {0}")]
    Transport(String),
}

type Socket = WebSocket<MaybeTlsStream<tokio::net::TcpStream>>;
type Connecting = Pin<Box<dyn Future<Output = Result<Socket, Error>> + Send>>;

/// Kept in the stream rather than in `next`, so a cancelled `next` neither
/// restarts a handshake nor resets the read deadline.
enum State {
    Idle,
    Connecting(Connecting),
    Open { socket: Box<Socket>, deadline: Instant },
}

/// A feed that reconnects and resumes. Call [`next`](Self::next) in a loop.
pub struct Stream {
    cfg: Config,
    state: State,
    failures: u32,
    forbidden_retries: u32,
    wait: Option<Instant>,
}

impl fmt::Debug for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stream")
            .field("cfg", &self.cfg)
            .field("connected", &matches!(self.state, State::Open { .. }))
            .finish_non_exhaustive()
    }
}

impl Stream {
    /// Checks the configuration. The connection opens on the first [`next`](Self::next).
    pub fn new(mut cfg: Config) -> Result<Self, Error> {
        cfg.api_key = cfg.api_key.trim().to_owned();
        if cfg.api_key.is_empty() {
            return Err(Error::InvalidConfig("the API key is empty".into()));
        }
        let wants_odds = cfg.channels.is_empty() || cfg.channels.iter().any(|c| c == "odds");
        if wants_odds && cfg.markets.is_empty() {
            return Err(Error::InvalidConfig("markets is required for the odds channel".into()));
        }
        if !cfg.leagues.is_empty() && !cfg.event_ids.is_empty() {
            return Err(Error::InvalidConfig("use leagues or event_ids, not both".into()));
        }
        build_url(&cfg)?;
        Ok(Self {
            cfg,
            state: State::Idle,
            failures: 0,
            forbidden_retries: 0,
            wait: None,
        })
    }

    /// The highest `seq` seen: store it to continue after a restart.
    pub fn last_seq(&self) -> Option<i64> {
        self.cfg.last_seq
    }

    /// Sets the resume point, for example to the `seq` of a fresh REST
    /// snapshot after `resync_required`.
    pub fn set_last_seq(&mut self, seq: Option<i64>) {
        self.cfg.last_seq = seq;
    }

    /// The next message. Connects when needed, and reconnects with backoff.
    ///
    /// An error means the stream has stopped for good: the server refused the
    /// key or the filters, a newer connection replaced this one, or
    /// `max_reconnect_attempts` ran out. Safe to use in `tokio::select!`.
    pub async fn next(&mut self) -> Result<Message, Error> {
        loop {
            if let Some(until) = self.wait {
                tokio::time::sleep_until(until).await;
                self.wait = None;
            }
            let err = match self.step().await {
                Ok(Some(msg)) => {
                    // A server that accepts and drops again must still see the backoff grow.
                    if msg.kind != "welcome" {
                        self.failures = 0;
                        self.forbidden_retries = 0;
                    }
                    // The old resume point is useless after a resync, and
                    // sending it again would only ask for the same resync.
                    if msg.kind == "resync_required" {
                        self.cfg.last_seq = None;
                    } else if msg.seq > self.cfg.last_seq {
                        self.cfg.last_seq = msg.seq;
                    }
                    return Ok(msg);
                }
                Ok(None) => continue,
                Err(e) => e,
            };
            let delay = self.after_failure(err)?;
            self.wait = Some(Instant::now() + delay);
        }
    }

    /// Decides whether to reconnect, and after how long.
    fn after_failure(&mut self, err: Error) -> Result<Duration, Error> {
        let was_connected = matches!(std::mem::replace(&mut self.state, State::Idle), State::Open { .. });
        if was_connected && dropped_by_server(&err) {
            self.forbidden_retries = FORBIDDEN_RETRIES;
        }
        let min = match &err {
            Error::Replaced | Error::InvalidConfig(_) => return Err(err),
            Error::Refused { status: 429 } => THROTTLE_WAIT,
            Error::Refused { status: 500..=599 } => Duration::ZERO,
            Error::Refused { status: 403 } if self.forbidden_retries > 0 => {
                self.forbidden_retries -= 1;
                Duration::ZERO
            }
            Error::Refused { .. } => return Err(err),
            Error::Closed { code: Some(1013), .. } => Duration::from_secs(3),
            _ => Duration::ZERO,
        };
        self.failures += 1;
        if self.cfg.max_reconnect_attempts.is_some_and(|max| self.failures > max) {
            return Err(err);
        }
        let backoff = Duration::from_secs(1 << (self.failures - 1).min(6)).min(self.cfg.max_reconnect_delay);
        Ok(backoff.max(min))
    }

    async fn step(&mut self) -> Result<Option<Message>, Error> {
        match &mut self.state {
            State::Idle => {
                let cfg = self.cfg.clone();
                self.state = State::Connecting(Box::pin(async move { connect(&cfg).await }));
                Ok(None)
            }
            State::Connecting(connecting) => {
                let socket = Box::new(connecting.as_mut().await?);
                self.state = State::Open {
                    socket,
                    deadline: Instant::now() + self.cfg.read_timeout,
                };
                Ok(None)
            }
            State::Open { socket, deadline } => {
                let frame = tokio::time::timeout_at(*deadline, socket.next_frame())
                    .await
                    .map_err(|_| Error::Timeout)?
                    .map_err(|e| transport(e, &self.cfg.api_key))?;
                *deadline = Instant::now() + self.cfg.read_timeout;
                match frame.opcode() {
                    OpCode::Text | OpCode::Binary => Ok(Some(decode(frame.payload()))),
                    OpCode::Close => Err(closed(&frame)),
                    _ => Ok(None),
                }
            }
        }
    }
}

/// A message this version cannot read is handed over as `undecodable`.
/// Failing instead would reconnect, and the replay would send it again.
fn decode(payload: &[u8]) -> Message {
    serde_json::from_slice(payload).unwrap_or_else(|e| {
        let raw: Value = serde_json::from_slice(payload).unwrap_or_default();
        let int = |key: &str| raw[key].as_i64().or_else(|| raw[key].as_str()?.parse().ok());
        Message {
            kind: "undecodable".into(),
            seq: int("seq"),
            id: int("id").unwrap_or_default(),
            bookie: raw["bookie"].as_str().unwrap_or_default().to_owned(),
            warning: Some(e.to_string()),
            ..Message::default()
        }
    })
}

fn dropped_by_server(err: &Error) -> bool {
    match err {
        Error::Closed { code, .. } => matches!(code, None | Some(1001 | 1006 | 1012)),
        Error::Transport(_) | Error::Timeout => true,
        _ => false,
    }
}

fn closed(frame: &Frame) -> Error {
    let code = frame.close_code().map(u16::from);
    let reason = frame.close_reason().ok().flatten().unwrap_or_default().to_owned();
    if code == Some(1008) && reason.contains("newer connection") {
        return Error::Replaced;
    }
    Error::Closed { code, reason }
}

fn transport(err: WebSocketError, api_key: &str) -> Error {
    match err {
        WebSocketError::InvalidStatusCode(status) => Error::Refused { status },
        WebSocketError::ConnectionClosed => Error::Closed {
            code: None,
            reason: String::new(),
        },
        // The URL holds the API key, and a redirect target can repeat it.
        e => Error::Transport(e.to_string().replace(api_key, "REDACTED")),
    }
}

async fn connect(cfg: &Config) -> Result<Socket, Error> {
    // The server requires permessage-deflate.
    let options = Options::default()
        .with_balanced_compression()
        .with_limits(32 << 20, 64 << 20);
    let request =
        yawc::HttpRequestBuilder::new().header("User-Agent", concat!("odds-api-rust/", env!("CARGO_PKG_VERSION")));
    let connecting = async {
        WebSocket::connect(build_url(cfg)?)
            .with_options(options)
            .with_request(request)
            .await
            .map_err(|e| transport(e, &cfg.api_key))
    };
    tokio::time::timeout(CONNECT_TIMEOUT, connecting)
        .await
        .map_err(|_| Error::Timeout)?
}

fn build_url(cfg: &Config) -> Result<Url, Error> {
    let mut url = Url::parse(&cfg.url)
        .ok()
        .filter(|u| matches!(u.scheme(), "ws" | "wss"))
        .ok_or_else(|| Error::InvalidConfig("url is not a ws(s) URL".into()))?;
    let ids: Vec<String> = cfg.event_ids.iter().map(i64::to_string).collect();
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("apiKey", &cfg.api_key);
        for (key, list) in [
            ("markets", &cfg.markets),
            ("channels", &cfg.channels),
            ("sport", &cfg.sports),
            ("leagues", &cfg.leagues),
            ("eventIds", &ids),
        ] {
            if !list.is_empty() {
                q.append_pair(key, &list.join(","));
            }
        }
        if let Some(status) = &cfg.status {
            q.append_pair("status", status);
        }
        if cfg.dedupe {
            q.append_pair("dedupe", "true");
        }
        if let Some(seq) = cfg.last_seq {
            q.append_pair("lastSeq", &seq.to_string());
        }
        q.append_pair("replayComplete", "true");
    }
    Ok(url)
}
