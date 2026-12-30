//! Request parameters.
//!
//! Every struct implements `Default`, so set what you need and end with
//! `..Default::default()`. New API parameters are added as new fields.
//!
//! ```
//! use odds_api_io::params::EventsParams;
//!
//! let params = EventsParams {
//!     sport: "football".into(),
//!     league: Some("england-premier-league".into()),
//!     ..Default::default()
//! };
//! # let _ = params;
//! ```
//!
//! Dates are RFC 3339 strings such as `2026-10-28T10:00:00Z`.

use crate::{Error, Result};

#[derive(Default)]
pub(crate) struct Query(pub Vec<(&'static str, String)>);

impl Query {
    pub fn opt<T: ToString>(mut self, key: &'static str, v: &Option<T>) -> Self {
        if let Some(v) = v {
            self.0.push((key, v.to_string()));
        }
        self
    }

    pub fn list<T: ToString>(mut self, key: &'static str, v: &[T]) -> Self {
        let joined = v
            .iter()
            .map(|s| s.to_string().trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        if !joined.is_empty() {
            self.0.push((key, joined));
        }
        self
    }

    pub fn flag(mut self, key: &'static str, v: bool) -> Self {
        if v {
            self.0.push((key, "true".into()));
        }
        self
    }

    pub fn req(mut self, key: &'static str, v: &str) -> Result<Self> {
        if v.trim().is_empty() {
            return Err(Error::InvalidParameter(format!("{key} is required")));
        }
        self.0.push((key, v.to_owned()));
        Ok(self)
    }

    pub fn req_id(mut self, key: &'static str, v: i64) -> Result<Self> {
        if v <= 0 {
            return Err(Error::InvalidParameter(format!("{key} is required")));
        }
        self.0.push((key, v.to_string()));
        Ok(self)
    }

    pub fn req_list<T: ToString>(self, key: &'static str, v: &[T]) -> Result<Self> {
        let before = self.0.len();
        let q = self.list(key, v);
        if q.0.len() == before {
            return Err(Error::InvalidParameter(format!("{key} is required")));
        }
        Ok(q)
    }
}

/// `GET /events`.
#[derive(Debug, Clone, Default)]
pub struct EventsParams {
    /// Sport slug, required.
    pub sport: String,
    pub league: Option<String>,
    pub participant_id: Option<i64>,
    /// `pending`, `live`, `settled`, `cancelled`.
    pub status: Vec<String>,
    pub from: Option<String>,
    /// Defaults to 14 days from now on the server.
    pub to: Option<String>,
    /// Only events with odds from this bookmaker.
    pub bookmaker: Option<String>,
    /// A response is capped at 5000 events; page with `skip`.
    pub limit: Option<u32>,
    pub skip: Option<u32>,
}

impl EventsParams {
    pub(crate) fn query(&self) -> Result<Query> {
        Ok(Query::default()
            .req("sport", &self.sport)?
            .opt("league", &self.league)
            .opt("participantId", &self.participant_id)
            .list("status", &self.status)
            .opt("from", &self.from)
            .opt("to", &self.to)
            .opt("bookmaker", &self.bookmaker)
            .opt("limit", &self.limit)
            .opt("skip", &self.skip))
    }
}

/// `GET /odds`, `/odds/multi` and `/historical/odds`.
#[derive(Debug, Clone, Default)]
pub struct OddsParams {
    /// One event id, or up to 10 for the multi calls.
    pub event_ids: Vec<i64>,
    /// Bookmaker names, required.
    pub bookmakers: Vec<String>,
    /// Exact market names, as listed by [`Client::markets`](crate::Client::markets).
    /// Recommended: a full response can be very large.
    pub markets: Vec<String>,
    /// Add exchange order books. Not on `/historical/odds`.
    pub include_order_book: bool,
    /// Add `updated_at` to every line. Not on `/historical/odds`.
    pub line_updated_at: bool,
}

impl OddsParams {
    /// Odds of one event at the given bookmakers.
    pub fn new<B, S>(event_id: i64, bookmakers: B) -> Self
    where
        B: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            event_ids: vec![event_id],
            bookmakers: bookmakers.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Keep only these markets.
    pub fn markets<M, S>(mut self, markets: M) -> Self
    where
        M: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.markets = markets.into_iter().map(Into::into).collect();
        self
    }

    fn rest(&self, q: Query) -> Result<Query> {
        Ok(q.req_list("bookmakers", &self.bookmakers)?
            .list("markets", &self.markets)
            .flag("includeOrderBook", self.include_order_book)
            .flag("lineUpdatedAt", self.line_updated_at))
    }

    pub(crate) fn single(&self) -> Result<Query> {
        match self.event_ids[..] {
            [id] => self.rest(Query::default().req_id("eventId", id)?),
            _ => Err(Error::InvalidParameter("this call takes exactly one event id".into())),
        }
    }

    pub(crate) fn multi(&self) -> Result<Query> {
        self.rest(Query::default().req_list("eventIds", &self.event_ids)?)
    }
}

/// `GET /odds/updated`.
#[derive(Debug, Clone, Default)]
pub struct UpdatedOddsParams {
    /// Unix seconds, at most 90 seconds old, or the previous `next_since`.
    pub since: i64,
    pub bookmaker: String,
    pub sport: String,
    /// Exact market names, required, at most 40.
    pub markets: Vec<String>,
    pub limit: Option<u32>,
    pub include_order_book: bool,
    pub line_updated_at: bool,
}

impl UpdatedOddsParams {
    pub(crate) fn query(&self) -> Result<Query> {
        Ok(Query::default()
            .req_id("since", self.since)?
            .req("bookmaker", &self.bookmaker)?
            .req("sport", &self.sport)?
            .req_list("markets", &self.markets)?
            .opt("limit", &self.limit)
            .flag("includeOrderBook", self.include_order_book)
            .flag("lineUpdatedAt", self.line_updated_at))
    }
}

/// `GET /odds/summary` and `/odds/summary/multi`.
#[derive(Debug, Clone, Default)]
pub struct SummaryParams {
    /// One event id, or up to 10 for the multi call.
    pub event_ids: Vec<i64>,
    /// Defaults to ML, Spread and Totals on the server.
    pub markets: Vec<String>,
    /// `main` (default) or `all`.
    pub lines: Option<String>,
    pub bookmakers: Vec<String>,
    pub include_exchanges: bool,
}

impl SummaryParams {
    fn rest(&self, q: Query) -> Query {
        q.list("markets", &self.markets)
            .opt("lines", &self.lines)
            .list("bookmakers", &self.bookmakers)
            .flag("includeExchanges", self.include_exchanges)
    }

    pub(crate) fn single(&self) -> Result<Query> {
        match self.event_ids[..] {
            [id] => Ok(self.rest(Query::default().req_id("eventId", id)?)),
            _ => Err(Error::InvalidParameter("this call takes exactly one event id".into())),
        }
    }

    pub(crate) fn multi(&self) -> Result<Query> {
        Ok(self.rest(Query::default().req_list("eventIds", &self.event_ids)?))
    }
}

/// `GET /historical/closing-lines`. All fields but `limit` and `skip` are required.
#[derive(Debug, Clone, Default)]
pub struct ClosingLinesParams {
    pub sport: String,
    /// Up to 10 league slugs.
    pub leagues: Vec<String>,
    /// `from` and `to` span at most 366 days.
    pub from: String,
    pub to: String,
    pub markets: Vec<String>,
    pub bookmakers: Vec<String>,
    /// At most 100.
    pub limit: Option<u32>,
    pub skip: Option<u32>,
}

impl ClosingLinesParams {
    pub(crate) fn query(&self) -> Result<Query> {
        Ok(Query::default()
            .req("sport", &self.sport)?
            .req_list("leagues", &self.leagues)?
            .req("from", &self.from)?
            .req("to", &self.to)?
            .req_list("markets", &self.markets)?
            .req_list("bookmakers", &self.bookmakers)?
            .opt("limit", &self.limit)
            .opt("skip", &self.skip))
    }
}

/// `GET /value-bets`.
#[derive(Debug, Clone, Default)]
pub struct ValueBetsParams {
    /// Required.
    pub bookmaker: String,
    pub sport: Option<String>,
    /// Requires `sport`.
    pub league: Option<String>,
    pub include_event_details: bool,
}

impl ValueBetsParams {
    pub(crate) fn query(&self) -> Result<Query> {
        Ok(Query::default()
            .req("bookmaker", &self.bookmaker)?
            .opt("sport", &self.sport)
            .opt("league", &self.league)
            .flag("includeEventDetails", self.include_event_details))
    }
}

/// `GET /arbitrage-bets`.
#[derive(Debug, Clone, Default)]
pub struct ArbitrageParams {
    /// Required.
    pub bookmakers: Vec<String>,
    pub sport: Option<String>,
    /// Requires `sport`.
    pub league: Option<String>,
    pub markets: Vec<String>,
    /// Minimum margin in percent.
    pub min_profit: Option<f64>,
    /// Every bookmaker combination per event, market and line.
    pub all_combinations: bool,
    /// At most 500 (server default 50).
    pub limit: Option<u32>,
    pub include_event_details: bool,
}

impl ArbitrageParams {
    pub(crate) fn query(&self) -> Result<Query> {
        Ok(Query::default()
            .req_list("bookmakers", &self.bookmakers)?
            .opt("sport", &self.sport)
            .opt("league", &self.league)
            .list("markets", &self.markets)
            .opt("minProfit", &self.min_profit)
            .flag("allCombinations", self.all_combinations)
            .opt("limit", &self.limit)
            .flag("includeEventDetails", self.include_event_details))
    }
}

/// `GET /dropping-odds`.
#[derive(Debug, Clone, Default)]
pub struct DroppingOddsParams {
    pub sport: Option<String>,
    /// One league slug. Requires `sport`; not together with `leagues`.
    pub league: Option<String>,
    /// Several league slugs.
    pub leagues: Vec<String>,
    pub markets: Vec<String>,
    /// `opening` (default), `12h`, `24h` or `48h`.
    pub time_window: Option<String>,
    /// `drop` (default), `recent` or `kickoff`.
    pub sort: Option<String>,
    /// Minimum drop in percent.
    pub min_drop: Option<f64>,
    /// At most 200 (server default 50).
    pub limit: Option<u32>,
    /// 1-indexed.
    pub page: Option<u32>,
    pub include_event_details: bool,
}

impl DroppingOddsParams {
    pub(crate) fn query(&self) -> Query {
        Query::default()
            .opt("sport", &self.sport)
            .opt("league", &self.league)
            .list("leagues", &self.leagues)
            .list("markets", &self.markets)
            .opt("timeWindow", &self.time_window)
            .opt("sort", &self.sort)
            .opt("minDrop", &self.min_drop)
            .opt("limit", &self.limit)
            .opt("page", &self.page)
            .flag("includeEventDetails", self.include_event_details)
    }
}

/// `GET /outrights`.
#[derive(Debug, Clone, Default)]
pub struct OutrightsParams {
    /// Required.
    pub sport: String,
    pub league: Option<String>,
    pub status: Vec<String>,
    /// `race`, `standings` or `season`.
    pub kind: Option<String>,
}

impl OutrightsParams {
    pub(crate) fn query(&self) -> Result<Query> {
        Ok(Query::default()
            .req("sport", &self.sport)?
            .opt("league", &self.league)
            .list("status", &self.status)
            .opt("kind", &self.kind))
    }
}

/// `GET /mappings`. Without ids it is a bulk sync that pages with `cursor`.
#[derive(Debug, Clone, Default)]
pub struct MappingsParams {
    /// Required.
    pub bookmaker: String,
    pub event_ids: Vec<i64>,
    pub market_ids: Vec<String>,
    pub outcome_id: Option<String>,
    pub market: Option<String>,
    pub active: Option<bool>,
    pub sport: Option<String>,
    pub league: Option<String>,
    pub limit: Option<u32>,
    /// `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

impl MappingsParams {
    pub(crate) fn query(&self) -> Result<Query> {
        Ok(Query::default()
            .req("bookmaker", &self.bookmaker)?
            .list("eventIds", &self.event_ids)
            .list("marketIds", &self.market_ids)
            .opt("outcomeId", &self.outcome_id)
            .opt("market", &self.market)
            .opt("active", &self.active)
            .opt("sport", &self.sport)
            .opt("league", &self.league)
            .opt("limit", &self.limit)
            .opt("cursor", &self.cursor))
    }
}

/// `GET /sgp/legs`.
#[derive(Debug, Clone, Default)]
pub struct SgpLegsParams {
    /// A pre-match event, required.
    pub event_id: i64,
    /// Required, at most 8.
    pub bookmakers: Vec<String>,
    pub markets: Vec<String>,
    /// At most 1000 (server default 200).
    pub limit: Option<u32>,
    pub skip: Option<u32>,
}

impl SgpLegsParams {
    pub(crate) fn query(&self) -> Result<Query> {
        Ok(Query::default()
            .req_id("eventId", self.event_id)?
            .req_list("bookmakers", &self.bookmakers)?
            .list("markets", &self.markets)
            .opt("limit", &self.limit)
            .opt("skip", &self.skip))
    }
}
