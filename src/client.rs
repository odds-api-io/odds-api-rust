use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::header::{HeaderMap, ACCEPT, CONTENT_TYPE, RETRY_AFTER, USER_AGENT};
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::params::*;
use crate::types::*;
use crate::{ApiError, Error, RateLimit, Result, VERSION};

/// The production REST endpoint.
pub const DEFAULT_BASE_URL: &str = "https://api.odds-api.io/v3";

const GRADE_BATCH: usize = 50;

/// Client for the REST API. Cheap to clone and safe to share between tasks.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    api_key: String,
    base_url: Url,
    http: reqwest::Client,
    user_agent: String,
    max_retries: u32,
    max_retry_delay: Duration,
    last_rate_limit: Mutex<Option<RateLimit>>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.inner.base_url.as_str())
            .finish_non_exhaustive()
    }
}

/// Configures a [`Client`].
#[derive(Clone)]
pub struct ClientBuilder {
    api_key: String,
    base_url: String,
    http: Option<reqwest::Client>,
    timeout: Duration,
    user_agent: Option<String>,
    max_retries: u32,
    max_retry_delay: Duration,
}

impl ClientBuilder {
    /// Overrides [`DEFAULT_BASE_URL`].
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    /// Bring your own `reqwest` client. [`timeout`](Self::timeout) is then not
    /// applied. Build it with `referer(false)`: the request URL holds your API
    /// key, and a redirect would otherwise pass it on.
    pub fn http_client(mut self, http: reqwest::Client) -> Self {
        self.http = Some(http);
        self
    }

    /// Per-request timeout (default 10 seconds).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Appends a product token such as `my-app/1.0` to the `User-Agent`.
    pub fn user_agent(mut self, token: impl Into<String>) -> Self {
        self.user_agent = Some(token.into());
        self
    }

    /// Retries after a 500, 502, 503 or 504, a network error, or a 429 whose `Retry-After` is no
    /// longer than the max retry delay (default 2). Bookmaker selection changes
    /// are never retried.
    pub fn max_retries(mut self, n: u32) -> Self {
        self.max_retries = n;
        self
    }

    /// Longest wait between retries (default 10 seconds).
    pub fn max_retry_delay(mut self, delay: Duration) -> Self {
        self.max_retry_delay = delay;
        self
    }

    pub fn build(self) -> Result<Client> {
        if self.api_key.trim().is_empty() {
            return Err(Error::InvalidParameter("the API key is empty".into()));
        }
        let base_url = Url::parse(self.base_url.trim_end_matches('/'))
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .ok_or_else(|| Error::InvalidParameter("base_url is not an http(s) URL".into()))?;
        let http = match self.http {
            Some(http) => http,
            None => reqwest::Client::builder()
                .timeout(self.timeout)
                // The URL holds the API key; a redirect must not pass it on.
                .referer(false)
                .build()
                .map_err(|e| Error::Transport(e.without_url()))?,
        };
        let mut user_agent = format!("odds-api-rust/{VERSION}");
        if let Some(token) = self.user_agent {
            user_agent = format!("{user_agent} {token}");
        }
        Ok(Client {
            inner: Arc::new(Inner {
                api_key: self.api_key.trim().to_owned(),
                base_url,
                http,
                user_agent,
                max_retries: self.max_retries,
                max_retry_delay: self.max_retry_delay,
                last_rate_limit: Mutex::new(None),
            }),
        })
    }
}

/// `/odds/multi` plus the WebSocket sequence number at that moment.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct OddsSnapshot {
    pub data: Vec<EventOdds>,
    /// Pass this as `last_seq` when you connect the WebSocket.
    pub seq: Option<i64>,
}

/// `/odds/updated` with its headers.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct UpdatedOdds {
    /// Only the markets that changed: merge by event, bookmaker and market name.
    pub data: Vec<EventOdds>,
    /// The `since` of the next call.
    pub next_since: Option<i64>,
    /// Server time, Unix seconds.
    pub server_time: Option<i64>,
    /// Requested market names that do not exist.
    pub unknown_markets: Vec<String>,
}

/// One page of `/dropping-odds` with its headers.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct DroppingOddsPage {
    pub data: Vec<DroppingOdds>,
    /// Entries across all pages.
    pub total: Option<i64>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

struct Raw {
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Client {
    /// A client with default settings. Get a key at <https://odds-api.io/pricing>.
    pub fn new(api_key: impl Into<String>) -> Result<Self> {
        Self::builder(api_key).build()
    }

    /// A client with your own settings.
    pub fn builder(api_key: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            api_key: api_key.into(),
            base_url: DEFAULT_BASE_URL.into(),
            http: None,
            timeout: Duration::from_secs(10),
            user_agent: None,
            max_retries: 2,
            max_retry_delay: Duration::from_secs(10),
        }
    }

    /// Rate-limit headers of the most recent response that carried them.
    pub fn last_rate_limit(&self) -> Option<RateLimit> {
        self.inner
            .last_rate_limit
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn url(&self, path: &str, query: &Query) -> Url {
        let mut url = self.inner.base_url.clone();
        url.set_path(&format!("{}{path}", self.inner.base_url.path().trim_end_matches('/')));
        url.query_pairs_mut()
            .extend_pairs(query.0.iter().map(|(k, v)| (*k, v.as_str())))
            .append_pair("apiKey", &self.inner.api_key);
        url
    }

    async fn send(&self, method: Method, path: &str, query: Query, body: Option<serde_json::Value>) -> Result<Raw> {
        let c = &self.inner;
        let url = self.url(path, &query);
        let retries = if method == Method::PUT { 0 } else { c.max_retries };
        let mut attempt = 0;
        loop {
            let mut req = c
                .http
                .request(method.clone(), url.clone())
                .header(USER_AGENT, &c.user_agent)
                .header(ACCEPT, "application/json");
            if let Some(body) = &body {
                req = req.header(CONTENT_TYPE, "application/json").body(body.to_string());
            }
            let wait = match Self::exchange(req).await {
                Ok((status, headers, bytes)) => {
                    let limit = rate_limit(&headers);
                    if let Some(limit) = &limit {
                        *c.last_rate_limit.lock().unwrap_or_else(|e| e.into_inner()) = Some(limit.clone());
                    }
                    if (200..300).contains(&status) {
                        return Ok(Raw { headers, body: bytes });
                    }
                    let err = self.api_error(status, &headers, &bytes, limit, path);
                    match self.retry_delay(&err, attempt) {
                        Some(wait) if attempt < retries => wait,
                        _ => return Err(Error::Api(Box::new(err))),
                    }
                }
                // The URL holds the API key, so it never leaves in an error.
                Err(e) if attempt >= retries || e.is_builder() => return Err(Error::Transport(e.without_url())),
                Err(_) => self.backoff(attempt),
            };
            tokio::time::sleep(wait).await;
            attempt += 1;
        }
    }

    async fn exchange(req: reqwest::RequestBuilder) -> reqwest::Result<(u16, HeaderMap, Vec<u8>)> {
        let resp = req.send().await?;
        let (status, headers) = (resp.status().as_u16(), resp.headers().clone());
        Ok((status, headers, resp.bytes().await?.to_vec()))
    }

    fn backoff(&self, attempt: u32) -> Duration {
        Duration::from_millis(500 << attempt.min(10)).min(self.inner.max_retry_delay)
    }

    fn retry_delay(&self, e: &ApiError, attempt: u32) -> Option<Duration> {
        let max = self.inner.max_retry_delay;
        match e.status {
            429 => e.retry_after.filter(|d| *d <= max),
            500 | 502 | 503 | 504 => Some(e.retry_after.map_or_else(|| self.backoff(attempt), |d| d.min(max))),
            _ => None,
        }
    }

    fn api_error(&self, status: u16, h: &HeaderMap, body: &[u8], limit: Option<RateLimit>, path: &str) -> ApiError {
        let body = String::from_utf8_lossy(body).replace(&self.inner.api_key, "REDACTED");
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        let message = ["error", "message"]
            .iter()
            .find_map(|k| parsed[*k].as_str().filter(|s| !s.is_empty()))
            .unwrap_or(body.trim())
            .to_owned();
        ApiError {
            status,
            message,
            body,
            retry_after: header(h, RETRY_AFTER.as_str())
                .and_then(|v| v.trim().parse().ok())
                .map(Duration::from_secs),
            rate_limit: limit,
            path: path.to_owned(),
        }
    }

    fn decode<T: DeserializeOwned>(&self, path: &str, raw: &Raw) -> Result<T> {
        serde_json::from_slice(&raw.body).map_err(|source| Error::Decode {
            path: path.to_owned(),
            source,
        })
    }

    /// List endpoints answer `null` instead of `[]` in places.
    async fn get<T: DeserializeOwned + Default>(&self, path: &str, query: Query) -> Result<T> {
        let raw = self.send(Method::GET, path, query, None).await?;
        Ok(self.decode::<Option<T>>(path, &raw)?.unwrap_or_default())
    }

    // Catalogue

    /// All sports. `GET /sports`
    pub async fn sports(&self) -> Result<Vec<Named>> {
        self.get("/sports", Query::default()).await
    }

    /// Leagues with upcoming events, or every league with `all`. `GET /leagues`
    pub async fn leagues(&self, sport: &str, all: bool) -> Result<Vec<League>> {
        self.get("/leagues", Query::default().req("sport", sport)?.flag("all", all))
            .await
    }

    /// The exact market names a sport serves. `GET /markets`
    pub async fn markets(&self, sport: &str) -> Result<Markets> {
        self.get("/markets", Query::default().req("sport", sport)?).await
    }

    /// All bookmakers and their status. `GET /bookmakers`
    pub async fn bookmakers(&self) -> Result<Vec<Bookmaker>> {
        self.get("/bookmakers", Query::default()).await
    }

    /// The bookmakers selected on your key. `GET /bookmakers/selected`
    pub async fn selected_bookmakers(&self) -> Result<SelectedBookmakers> {
        self.get("/bookmakers/selected", Query::default()).await
    }

    /// Adds bookmakers to your selection. `PUT /bookmakers/selected/select`
    pub async fn select_bookmakers<S: AsRef<str>>(&self, bookmakers: &[S]) -> Result<SelectedBookmakers> {
        let q = Query::default().req_list("bookmakers", &strs(bookmakers))?;
        let path = "/bookmakers/selected/select";
        let raw = self.send(Method::PUT, path, q, None).await?;
        self.decode(path, &raw)
    }

    /// Clears your selection. How often you can do this is limited. `PUT /bookmakers/selected/clear`
    pub async fn clear_selected_bookmakers(&self) -> Result<SelectedBookmakers> {
        let path = "/bookmakers/selected/clear";
        let raw = self.send(Method::PUT, path, Query::default(), None).await?;
        self.decode(path, &raw)
    }

    // Events

    /// Events of a sport or league. `GET /events`
    pub async fn events(&self, params: &EventsParams) -> Result<Vec<Event>> {
        self.get("/events", params.query()?).await
    }

    /// One event. `GET /events/{id}`
    pub async fn event(&self, id: i64) -> Result<Event> {
        let path = format!("/events/{id}");
        let raw = self.send(Method::GET, &path, Query::default(), None).await?;
        self.decode(&path, &raw)
    }

    /// Events in play. `GET /events/live`
    pub async fn live_events(&self, sport: Option<&str>) -> Result<Vec<Event>> {
        self.get("/events/live", Query::default().opt("sport", &sport)).await
    }

    /// Search by team or player name. `status` is `upcoming` or `live`. `GET /events/search`
    pub async fn search_events(&self, text: &str, status: Option<&str>) -> Result<Vec<Event>> {
        self.get(
            "/events/search",
            Query::default().req("query", text)?.opt("status", &status),
        )
        .await
    }

    // Odds

    /// Odds of one event. `GET /odds`
    pub async fn odds(&self, params: &OddsParams) -> Result<EventOdds> {
        let raw = self.send(Method::GET, "/odds", params.single()?, None).await?;
        self.decode("/odds", &raw)
    }

    /// Odds of up to 10 events. `GET /odds/multi`
    pub async fn odds_multi(&self, params: &OddsParams) -> Result<Vec<EventOdds>> {
        self.get("/odds/multi", params.multi()?).await
    }

    /// Like [`odds_multi`](Self::odds_multi), plus the sequence number a
    /// WebSocket stream can start from.
    pub async fn odds_snapshot(&self, params: &OddsParams) -> Result<OddsSnapshot> {
        let path = "/odds/multi";
        let raw = self
            .send(Method::GET, path, params.multi()?.flag("includeSeq", true), None)
            .await?;
        Ok(OddsSnapshot {
            data: self.decode::<Option<_>>(path, &raw)?.unwrap_or_default(),
            seq: header_int(&raw.headers, "x-oddsapi-seq"),
        })
    }

    /// Markets that changed since a timestamp, for one bookmaker and sport.
    /// Pass `next_since` back as the next `since`. `GET /odds/updated`
    pub async fn updated_odds(&self, params: &UpdatedOddsParams) -> Result<UpdatedOdds> {
        let path = "/odds/updated";
        let raw = self.send(Method::GET, path, params.query()?, None).await?;
        Ok(UpdatedOdds {
            data: self.decode::<Option<_>>(path, &raw)?.unwrap_or_default(),
            next_since: header_int(&raw.headers, "x-next-since"),
            server_time: header_int(&raw.headers, "x-server-time"),
            unknown_markets: header(&raw.headers, "x-unknown-markets")
                .map(|v| {
                    v.split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// Price history of one market at one bookmaker. `line` selects a line on
    /// spreads and totals. `GET /odds/movements`
    pub async fn movements(
        &self,
        event_id: i64,
        bookmaker: &str,
        market: &str,
        line: Option<&str>,
    ) -> Result<Movements> {
        let q = Query::default()
            .req_id("eventId", event_id)?
            .req("bookmaker", bookmaker)?
            .req("market", market)?
            .opt("marketLine", &line);
        self.get("/odds/movements", q).await
    }

    /// Best, average, median, worst and fair price per line. `GET /odds/summary`
    pub async fn odds_summary(&self, params: &SummaryParams) -> Result<EventSummary> {
        self.get("/odds/summary", params.single()?).await
    }

    /// Summary of up to 10 events. `GET /odds/summary/multi`
    pub async fn odds_summary_multi(&self, params: &SummaryParams) -> Result<Vec<EventSummary>> {
        self.get("/odds/summary/multi", params.multi()?).await
    }

    // Analysis

    /// Prices above a fair-price estimate at one bookmaker. `GET /value-bets`
    pub async fn value_bets(&self, params: &ValueBetsParams) -> Result<Vec<ValueBet>> {
        self.get("/value-bets", params.query()?).await
    }

    /// Price gaps across bookmakers. `GET /arbitrage-bets`
    pub async fn arbitrage_bets(&self, params: &ArbitrageParams) -> Result<Vec<Arbitrage>> {
        self.get("/arbitrage-bets", params.query()?).await
    }

    /// Prices that have fallen since opening. `GET /dropping-odds`
    pub async fn dropping_odds(&self, params: &DroppingOddsParams) -> Result<DroppingOddsPage> {
        let path = "/dropping-odds";
        let raw = self.send(Method::GET, path, params.query(), None).await?;
        Ok(DroppingOddsPage {
            data: self.decode::<Option<_>>(path, &raw)?.unwrap_or_default(),
            total: header_int(&raw.headers, "x-total-count"),
            page: header_int(&raw.headers, "x-page"),
            per_page: header_int(&raw.headers, "x-per-page"),
        })
    }

    // Historical

    /// Finished events of one league, at most 31 days per call. `GET /historical/events`
    pub async fn historical_events(&self, sport: &str, league: &str, from: &str, to: &str) -> Result<Vec<Event>> {
        let q = Query::default()
            .req("sport", sport)?
            .req("league", league)?
            .req("from", from)?
            .req("to", to)?;
        self.get("/historical/events", q).await
    }

    /// Search finished events by name. The range defaults to the last 31 days.
    /// `GET /historical/events/search`
    pub async fn search_historical_events(
        &self,
        text: &str,
        sport: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Vec<Event>> {
        let q = Query::default()
            .req("query", text)?
            .opt("sport", &sport)
            .opt("from", &from)
            .opt("to", &to);
        self.get("/historical/events/search", q).await
    }

    /// Odds of a finished event. `GET /historical/odds`
    pub async fn historical_odds(&self, params: &OddsParams) -> Result<EventOdds> {
        let raw = self
            .send(Method::GET, "/historical/odds", params.single()?, None)
            .await?;
        self.decode("/historical/odds", &raw)
    }

    /// One page of closing lines across up to 10 leagues; page with `skip`.
    /// `GET /historical/closing-lines`
    pub async fn closing_lines(&self, params: &ClosingLinesParams) -> Result<Vec<EventOdds>> {
        self.get("/historical/closing-lines", params.query()?).await
    }

    // Settlement

    /// Status and final scores of events. More than 50 ids are split into
    /// several requests. `GET /settlements`
    pub async fn settlements(&self, event_ids: &[i64]) -> Result<Settlements> {
        if event_ids.is_empty() {
            return Err(Error::InvalidParameter("eventIds is required".into()));
        }
        let mut out = Settlements::default();
        for batch in event_ids.chunks(GRADE_BATCH) {
            let page: Settlements = self
                .get("/settlements", Query::default().list("eventIds", batch))
                .await?;
            out.settlements.extend(page.settlements);
            out.not_found.extend(page.not_found);
        }
        Ok(out)
    }

    /// Grades selections against the result, in order. More than 50 are split
    /// into several requests. Re-send the ones that are not final, at most
    /// once a minute. `POST /settlements/grade`
    pub async fn grade(&self, selections: &[GradeSelection]) -> Result<Vec<Grade>> {
        if selections.is_empty() {
            return Err(Error::InvalidParameter("selections is required".into()));
        }
        let path = "/settlements/grade";
        let mut out = Vec::with_capacity(selections.len());
        for batch in selections.chunks(GRADE_BATCH) {
            let body = json!({ "selections": batch });
            let raw = self.send(Method::POST, path, Query::default(), Some(body)).await?;
            out.extend(self.decode::<Grades>(path, &raw)?.grades);
        }
        Ok(out)
    }

    // Outrights (paid add-on)

    /// Tournaments and seasons with outright prices. `GET /outrights`
    pub async fn outrights(&self, params: &OutrightsParams) -> Result<Vec<Outright>> {
        self.get("/outrights", params.query()?).await
    }

    /// Outright prices per bookmaker. `GET /outrights/odds`
    pub async fn outright_odds<S: AsRef<str>>(&self, id: i64, bookmakers: &[S]) -> Result<OutrightOdds> {
        let q = Query::default()
            .req_id("id", id)?
            .req_list("bookmakers", &strs(bookmakers))?;
        self.get("/outrights/odds", q).await
    }

    /// Final positions and winners. `GET /outrights/results`
    pub async fn outright_results(&self, id: i64) -> Result<OutrightResults> {
        self.get("/outrights/results", Query::default().req_id("id", id)?).await
    }

    // Participants and mappings

    /// Teams and players of a sport. `GET /participants`
    pub async fn participants(&self, sport: &str, search: Option<&str>) -> Result<Vec<Participant>> {
        self.get(
            "/participants",
            Query::default().req("sport", sport)?.opt("search", &search),
        )
        .await
    }

    /// One participant. `GET /participants/{id}`
    pub async fn participant(&self, id: i64) -> Result<Participant> {
        let path = format!("/participants/{id}");
        let raw = self.send(Method::GET, &path, Query::default(), None).await?;
        self.decode(&path, &raw)
    }

    /// Logo as PNG bytes. `GET /participants/{id}/logo`
    pub async fn participant_logo(&self, id: i64) -> Result<Vec<u8>> {
        let path = format!("/participants/{id}/logo");
        Ok(self.send(Method::GET, &path, Query::default(), None).await?.body)
    }

    /// A bookmaker's own event, market and outcome ids. `GET /mappings`
    pub async fn mappings(&self, params: &MappingsParams) -> Result<MappingsPage> {
        self.get("/mappings", params.query()?).await
    }

    // Same game parlays

    /// Bookmakers that quote same game parlays now. `GET /sgp/bookmakers`
    pub async fn sgp_bookmakers(&self, sport: Option<&str>) -> Result<Vec<SgpBookmaker>> {
        self.get("/sgp/bookmakers", Query::default().opt("sport", &sport)).await
    }

    /// Legs of a pre-match event. `GET /sgp/legs`
    pub async fn sgp_legs(&self, params: &SgpLegsParams) -> Result<SgpLegs> {
        self.get("/sgp/legs", params.query()?).await
    }

    /// Quotes 2 to 20 legs of one event at each bookmaker. A quote can take
    /// several seconds; raise [`ClientBuilder::timeout`] if needed. `POST /sgp/quote`
    pub async fn sgp_quote<S: AsRef<str>>(
        &self,
        event_id: i64,
        bookmakers: &[S],
        legs: &[SgpQuoteLeg],
    ) -> Result<SgpQuotes> {
        let path = "/sgp/quote";
        let body = json!({ "eventId": event_id, "bookmakers": strs(bookmakers).join(","), "legs": legs });
        let raw = self.send(Method::POST, path, Query::default(), Some(body)).await?;
        self.decode(path, &raw)
    }
}

fn strs<S: AsRef<str>>(v: &[S]) -> Vec<String> {
    v.iter().map(|s| s.as_ref().to_owned()).collect()
}

fn header<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name)?.to_str().ok()
}

fn header_int(h: &HeaderMap, name: &str) -> Option<i64> {
    header(h, name)?.trim().parse().ok()
}

fn rate_limit(h: &HeaderMap) -> Option<RateLimit> {
    let out = RateLimit {
        limit: header_int(h, "x-ratelimit-limit"),
        remaining: header_int(h, "x-ratelimit-remaining"),
        reset: header(h, "x-ratelimit-reset").map(str::to_owned),
    };
    (out != RateLimit::default()).then_some(out)
}
