//! Response types.
//!
//! Missing and `null` fields decode to `None` or an empty value, and fields
//! this version does not know are ignored, so new API fields never break a build.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// A decimal price, kept exactly as the API sent it (`"1.85"`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Decimal(String);

impl Decimal {
    /// The price as sent.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The price as a float, or `None` when it is not a number (`"N/A"`).
    pub fn to_f64(&self) -> Option<f64> {
        self.0.trim().parse().ok().filter(|v: &f64| v.is_finite())
    }

    fn from_value(v: &Value) -> Option<Self> {
        match v {
            Value::String(s) if !s.is_empty() => Some(Self(s.clone())),
            Value::Number(n) => Some(Self(n.to_string())),
            _ => None,
        }
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Decimal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::String(s) => Ok(Self(s)),
            Value::Number(n) => Ok(Self(n.to_string())),
            _ => Err(serde::de::Error::custom("expected a price string or number")),
        }
    }
}

pub(crate) mod de {
    use super::*;

    pub fn or_default<'de, D, T>(d: D) -> Result<T, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de> + Default,
    {
        Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
    }

    pub fn string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::String(s) => s,
            Value::Null => String::new(),
            Value::Number(n) => n.to_string(),
            _ => return Err(serde::de::Error::custom("expected a string")),
        })
    }

    pub fn opt_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
        let bad = || serde::de::Error::custom("expected a numeric id");
        match Value::deserialize(d)? {
            Value::Null => Ok(None),
            Value::Number(n) => n.as_i64().map(Some).ok_or_else(bad),
            Value::String(s) if s.trim().is_empty() => Ok(None),
            Value::String(s) => s.trim().parse().map(Some).map_err(|_| bad()),
            _ => Err(bad()),
        }
    }

    pub fn id<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
        Ok(opt_id(d)?.unwrap_or_default())
    }
}

impl OddsLine {
    /// The price of any outcome key as it appears in the API response:
    /// `home`, `over`, `1X`, `odd`, `layHome` and so on.
    pub fn price(&self, key: &str) -> Option<Decimal> {
        match key {
            "home" => self.home.clone(),
            "draw" => self.draw.clone(),
            "away" => self.away.clone(),
            "over" => self.over.clone(),
            "under" => self.under.clone(),
            "exactly" => self.exactly.clone(),
            "yes" => self.yes.clone(),
            "no" => self.no.clone(),
            "odds" => self.odds.clone(),
            other => self.extra.get(other).and_then(Decimal::from_value),
        }
    }
}

impl EventOdds {
    /// The named market at a bookmaker.
    pub fn market(&self, bookmaker: &str, name: &str) -> Option<&Market> {
        self.bookmakers.get(bookmaker)?.iter().find(|m| m.name == name)
    }
}

impl ValueBet {
    /// The edge in percent (`expected_value - 100`).
    pub fn edge(&self) -> f64 {
        self.expected_value - 100.0
    }
}

/// One selection for [`Client::grade`](crate::Client::grade).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GradeSelection {
    /// Your own reference, echoed back.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(rename = "eventId")]
    pub event_id: i64,
    /// Market name exactly as served on `/odds`.
    pub market: String,
    /// `home`, `away`, `draw`, `over`, `under`, `yes`, `no` and so on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    /// The line as served on `/odds`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdp: Option<f64>,
    /// Required for labelled markets and player props.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `lose` or `void`.
    #[serde(rename = "tieRule", skip_serializing_if = "Option::is_none")]
    pub tie_rule: Option<String>,
    /// `full_match` or `rest_of_match`, for in-play spreads.
    #[serde(rename = "lineBasis", skip_serializing_if = "Option::is_none")]
    pub line_basis: Option<String>,
    /// The score when the price was taken, for `rest_of_match` lines.
    #[serde(rename = "scoreAtBet", skip_serializing_if = "Option::is_none")]
    pub score_at_bet: Option<ScoreAtBet>,
}

/// A home and away score.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ScoreAtBet {
    pub home: i64,
    pub away: i64,
}

/// One leg for [`Client::sgp_quote`](crate::Client::sgp_quote).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SgpQuoteLeg {
    #[serde(rename = "legId", skip_serializing_if = "Option::is_none")]
    pub leg_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub market: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdp: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    /// The single price you saw; the quote says when it has moved.
    #[serde(rename = "expectedPrice", skip_serializing_if = "Option::is_none")]
    pub expected_price: Option<String>,
}

impl SgpQuoteLeg {
    /// A leg by the id from [`Client::sgp_legs`](crate::Client::sgp_legs).
    pub fn by_id(leg_id: impl Into<String>) -> Self {
        Self {
            leg_id: Some(leg_id.into()),
            ..Self::default()
        }
    }

    /// A leg by market name and side, as served on `/odds`.
    pub fn by_market(market: impl Into<String>, side: impl Into<String>, hdp: Option<f64>) -> Self {
        Self {
            market: Some(market.into()),
            side: Some(side.into()),
            hdp,
            ..Self::default()
        }
    }
}

/// A name and slug pair, used for sports and leagues.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Named {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::string")]
    pub slug: String,
}

/// One entry of `GET /leagues`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct League {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::string")]
    pub slug: String,
    #[serde(rename = "eventsCount")]
    pub events_count: Option<i64>,
}

/// One entry of `GET /bookmakers`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Bookmaker {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::or_default")]
    pub active: bool,
    /// When the bookmaker was added (RFC 3339).
    #[serde(rename = "createdAt")]
    pub created_at: Option<String>,
    /// `ok`, `degraded` or `down`.
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    /// `maintenance` or `unavailable` when the status is not `ok`.
    pub reason: Option<String>,
    /// For example `sgp`.
    #[serde(deserialize_with = "de::or_default")]
    pub features: Vec<String>,
}

/// Response of the `/bookmakers/selected` endpoints.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SelectedBookmakers {
    #[serde(deserialize_with = "de::or_default")]
    pub bookmakers: Vec<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub count: i64,
    pub message: Option<String>,
    pub added: Option<i64>,
}

/// One market a sport serves.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct MarketInfo {
    /// Market name, as used on `/odds`.
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    /// `moneyline`, `line`, `outcomes`, `yesno` or `labelled`.
    #[serde(deserialize_with = "de::string")]
    pub shape: String,
    /// `match`, `first-half`, `second-half`, `quarter`, `set`, `game` or `inning`.
    #[serde(deserialize_with = "de::string")]
    pub period: String,
    #[serde(deserialize_with = "de::or_default")]
    pub prematch: bool,
    #[serde(deserialize_with = "de::or_default")]
    pub live: bool,
}

/// Response of `GET /markets` for one sport.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Markets {
    #[serde(deserialize_with = "de::or_default")]
    pub sport: Named,
    #[serde(deserialize_with = "de::or_default")]
    pub markets: Vec<MarketInfo>,
}

/// A home and away value.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SideValues {
    #[serde(deserialize_with = "de::or_default")]
    pub home: f64,
    #[serde(deserialize_with = "de::or_default")]
    pub away: f64,
}

/// Score of one period. Wickets and overs are cricket only.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PeriodScore {
    pub home: Option<f64>,
    pub away: Option<f64>,
    pub wickets: Option<SideValues>,
    pub overs: Option<SideValues>,
}

/// Event score. Period keys and their meaning: <https://docs.odds-api.io/guides/live-events#period-scores>.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Score {
    /// `None` when an event settled without a result.
    pub home: Option<f64>,
    /// `None` when an event settled without a result.
    pub away: Option<f64>,
    #[serde(deserialize_with = "de::or_default")]
    pub periods: BTreeMap<String, PeriodScore>,
}

/// Live match clock.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Clock {
    pub minute: Option<i64>,
    #[serde(rename = "playedSeconds")]
    pub played_seconds: Option<i64>,
    pub period: Option<i64>,
    #[serde(deserialize_with = "de::or_default")]
    pub running: bool,
    #[serde(rename = "statusDetail")]
    pub status_detail: Option<String>,
    /// `home` or `away`.
    pub serve: Option<String>,
    #[serde(rename = "injuryTime")]
    pub injury_time: Option<i64>,
    /// Unix seconds. Wall time, only on feeds without a played clock.
    #[serde(rename = "periodStartedAt")]
    pub period_started_at: Option<i64>,
}

/// Match format of an esports event.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct EsportsFormat {
    /// `bestOf` or `firstTo`.
    #[serde(rename = "type", deserialize_with = "de::string")]
    pub kind: String,
    #[serde(deserialize_with = "de::or_default")]
    pub games: i64,
}

/// Extra fields on esports events.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Esports {
    #[serde(deserialize_with = "de::or_default")]
    pub game: Named,
    #[serde(deserialize_with = "de::or_default")]
    pub league: Named,
    pub region: Option<String>,
    pub format: Option<EsportsFormat>,
}

/// A match, as returned by the `/events` and `/historical/events` endpoints.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Event {
    #[serde(deserialize_with = "de::id")]
    pub id: i64,
    #[serde(deserialize_with = "de::string")]
    pub home: String,
    #[serde(deserialize_with = "de::string")]
    pub away: String,
    #[serde(rename = "homeId", deserialize_with = "de::opt_id")]
    pub home_id: Option<i64>,
    #[serde(rename = "awayId", deserialize_with = "de::opt_id")]
    pub away_id: Option<i64>,
    /// Start time (RFC 3339).
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    /// `pending`, `live`, `settled` or `cancelled`.
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    #[serde(deserialize_with = "de::or_default")]
    pub sport: Named,
    #[serde(deserialize_with = "de::or_default")]
    pub league: Named,
    pub scores: Option<Score>,
    #[serde(rename = "bookmakerCount")]
    pub bookmaker_count: Option<i64>,
    /// On a cancelled event that was re-issued: the id to use instead.
    #[serde(rename = "replacedBy", deserialize_with = "de::opt_id")]
    pub replaced_by: Option<i64>,
    pub clock: Option<Clock>,
    pub esports: Option<Esports>,
}

/// A team or player.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Participant {
    #[serde(deserialize_with = "de::id")]
    pub id: i64,
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::string")]
    pub sport: String,
    /// Esports only.
    pub game: Option<String>,
    /// Esports only.
    #[serde(rename = "shortCode")]
    pub short_code: Option<String>,
}

/// One level of an exchange order book.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PriceSize {
    #[serde(deserialize_with = "de::or_default")]
    pub price: f64,
    #[serde(deserialize_with = "de::or_default")]
    pub size: f64,
}

/// Order book of one outcome.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OrderBookOutcome {
    #[serde(deserialize_with = "de::or_default")]
    pub back: Vec<PriceSize>,
    #[serde(deserialize_with = "de::or_default")]
    pub lay: Vec<PriceSize>,
    #[serde(rename = "lastTraded")]
    pub last_traded: Option<f64>,
    pub matched: Option<f64>,
}

/// Exchange order book, with `include_order_book`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OrderBook {
    #[serde(rename = "marketMatched")]
    pub market_matched: Option<f64>,
    pub home: Option<OrderBookOutcome>,
    pub draw: Option<OrderBookOutcome>,
    pub away: Option<OrderBookOutcome>,
    pub over: Option<OrderBookOutcome>,
    pub under: Option<OrderBookOutcome>,
    pub yes: Option<OrderBookOutcome>,
    pub no: Option<OrderBookOutcome>,
}

/// One line of a market. Which fields are set depends on the market shape.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OddsLine {
    /// The line, on spreads and totals.
    pub hdp: Option<f64>,
    /// Outcome or player name on labelled markets.
    pub label: Option<String>,
    pub home: Option<Decimal>,
    pub draw: Option<Decimal>,
    pub away: Option<Decimal>,
    pub over: Option<Decimal>,
    pub under: Option<Decimal>,
    /// Three-way corner lines: the count lands exactly on `hdp`.
    pub exactly: Option<Decimal>,
    pub yes: Option<Decimal>,
    pub no: Option<Decimal>,
    /// Price of a labelled outcome.
    pub odds: Option<Decimal>,
    /// Limit published by the bookmaker for this line, in its own currency units.
    pub max: Option<f64>,
    /// With `line_updated_at`: when this line was last written.
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
    #[serde(rename = "orderBook")]
    pub order_book: Option<OrderBook>,
    /// Every other field as sent, for example `1X`, `X2`, `odd`, `layHome` or `depthHome`. See [`OddsLine::price`].
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// One market at one bookmaker.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Market {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
    /// In-play football spreads: `rest_of_match` or `full_match`.
    pub basis: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub odds: Vec<OddsLine>,
}

/// Odds of one event, keyed by bookmaker.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct EventOdds {
    #[serde(deserialize_with = "de::id")]
    pub id: i64,
    #[serde(deserialize_with = "de::string")]
    pub home: String,
    #[serde(deserialize_with = "de::string")]
    pub away: String,
    #[serde(rename = "homeId", deserialize_with = "de::opt_id")]
    pub home_id: Option<i64>,
    #[serde(rename = "awayId", deserialize_with = "de::opt_id")]
    pub away_id: Option<i64>,
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    #[serde(deserialize_with = "de::or_default")]
    pub sport: Named,
    #[serde(deserialize_with = "de::or_default")]
    pub league: Named,
    pub scores: Option<Score>,
    #[serde(rename = "replacedBy", deserialize_with = "de::opt_id")]
    pub replaced_by: Option<i64>,
    /// Event links, keyed by bookmaker.
    #[serde(deserialize_with = "de::or_default")]
    pub urls: BTreeMap<String, String>,
    /// The bookmakers' own event ids, where known.
    #[serde(rename = "bookmakerIds", deserialize_with = "de::or_default")]
    pub bookmaker_ids: BTreeMap<String, String>,
    #[serde(deserialize_with = "de::or_default")]
    pub bookmakers: BTreeMap<String, Vec<Market>>,
}

/// One price in a movement history. On totals the over price is in `home` and the under price in `away`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct MovementPoint {
    pub home: Option<f64>,
    pub draw: Option<f64>,
    pub away: Option<f64>,
    pub hdp: Option<Decimal>,
    pub max: Option<f64>,
    /// Unix milliseconds.
    #[serde(deserialize_with = "de::or_default")]
    pub timestamp: i64,
}

/// Response of `GET /odds/movements`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Movements {
    #[serde(rename = "eventid", deserialize_with = "de::id")]
    pub event_id: i64,
    #[serde(deserialize_with = "de::string")]
    pub bookmaker: String,
    pub opening: Option<MovementPoint>,
    pub latest: Option<MovementPoint>,
    #[serde(deserialize_with = "de::or_default")]
    pub movements: Vec<MovementPoint>,
}

/// One outcome aggregated across bookmakers.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SummaryOutcome {
    pub best: Option<f64>,
    #[serde(rename = "bestBookmakers", deserialize_with = "de::or_default")]
    pub best_bookmakers: Vec<String>,
    pub average: Option<f64>,
    pub median: Option<f64>,
    pub worst: Option<f64>,
    pub fair: Option<f64>,
    #[serde(rename = "sharpFair")]
    pub sharp_fair: Option<f64>,
    pub excluded: Option<i64>,
}

/// Best exchange price for an outcome.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ExchangeQuote {
    pub best: Option<f64>,
    #[serde(deserialize_with = "de::string")]
    pub venue: String,
    pub liquidity: Option<f64>,
    pub currency: Option<String>,
}

/// Implied return of a line, in percent.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SummaryPayout {
    pub best: Option<f64>,
    pub average: Option<f64>,
}

/// One line of a summary market.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SummaryLine {
    pub hdp: Option<f64>,
    #[serde(deserialize_with = "de::or_default")]
    pub main: bool,
    #[serde(deserialize_with = "de::or_default")]
    pub books: i64,
    #[serde(rename = "fairBooks")]
    pub fair_books: Option<i64>,
    /// Keyed `home`/`draw`/`away`, `over`/`under` or `yes`/`no`.
    #[serde(deserialize_with = "de::or_default")]
    pub outcomes: BTreeMap<String, SummaryOutcome>,
    pub payout: Option<SummaryPayout>,
    #[serde(deserialize_with = "de::or_default")]
    pub exchanges: BTreeMap<String, ExchangeQuote>,
}

/// One market of an odds summary.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SummaryMarket {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    pub basis: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub lines: Vec<SummaryLine>,
}

/// Response of `GET /odds/summary`. Plans without access get `demo: true` and a sample.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct EventSummary {
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    #[serde(deserialize_with = "de::string")]
    pub home: String,
    #[serde(deserialize_with = "de::string")]
    pub away: String,
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    #[serde(rename = "computedAt")]
    pub computed_at: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub demo: bool,
    pub message: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub markets: Vec<SummaryMarket>,
}

/// Event details, with `include_event_details`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct EventInfo {
    #[serde(deserialize_with = "de::string")]
    pub home: String,
    #[serde(deserialize_with = "de::string")]
    pub away: String,
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    #[serde(deserialize_with = "de::string")]
    pub sport: String,
    #[serde(deserialize_with = "de::string")]
    pub league: String,
}

/// Market, line and label of an entry.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct MarketRef {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    pub hdp: Option<f64>,
    pub label: Option<String>,
}

/// One leg of an arbitrage opportunity.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ArbitrageLeg {
    #[serde(deserialize_with = "de::string")]
    pub side: String,
    #[serde(deserialize_with = "de::string")]
    pub bookmaker: String,
    pub odds: Option<Decimal>,
    /// Price after exchange fees, when fees apply.
    #[serde(rename = "netOdds")]
    pub net_odds: Option<Decimal>,
    /// Limit reported by the bookmaker, when known.
    #[serde(rename = "maxStake")]
    pub max_stake: Option<f64>,
    #[serde(rename = "oddsUpdatedAt")]
    pub odds_updated_at: Option<String>,
    pub href: Option<String>,
    #[serde(rename = "directLink")]
    pub direct_link: Option<String>,
    pub label: Option<String>,
    #[serde(rename = "bookmakerFixtureId")]
    pub bookmaker_fixture_id: Option<String>,
}

/// Amount allocated to one leg.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OptimalStake {
    #[serde(deserialize_with = "de::string")]
    pub side: String,
    #[serde(deserialize_with = "de::string")]
    pub bookmaker: String,
    #[serde(deserialize_with = "de::or_default")]
    pub stake: f64,
    #[serde(rename = "potentialReturn", deserialize_with = "de::or_default")]
    pub potential_return: f64,
}

/// One entry of `GET /arbitrage-bets`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Arbitrage {
    #[serde(deserialize_with = "de::string")]
    pub id: String,
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    #[serde(deserialize_with = "de::or_default")]
    pub market: MarketRef,
    /// Percentage of `total_stake`: 2.48 means 2.48%.
    #[serde(rename = "profitMargin", deserialize_with = "de::or_default")]
    pub profit_margin: f64,
    #[serde(rename = "impliedProbability", deserialize_with = "de::or_default")]
    pub implied_probability: f64,
    #[serde(rename = "totalStake", deserialize_with = "de::or_default")]
    pub total_stake: f64,
    #[serde(deserialize_with = "de::or_default")]
    pub legs: Vec<ArbitrageLeg>,
    #[serde(rename = "optimalStakes", deserialize_with = "de::or_default")]
    pub optimal_stakes: Vec<OptimalStake>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
    #[serde(rename = "firstSeenAt")]
    pub first_seen_at: Option<String>,
    pub event: Option<EventInfo>,
}

/// Reference prices behind a value entry.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ReferenceMarket {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    pub hdp: Option<f64>,
    pub home: Option<Decimal>,
    pub draw: Option<Decimal>,
    pub away: Option<Decimal>,
    pub max: Option<f64>,
}

/// The bookmaker's prices behind a value entry.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct BookmakerOdds {
    pub home: Option<Decimal>,
    pub draw: Option<Decimal>,
    pub away: Option<Decimal>,
    pub hdp: Option<Decimal>,
    pub href: Option<String>,
    #[serde(rename = "homeDirectLink")]
    pub home_direct_link: Option<String>,
    #[serde(rename = "drawDirectLink")]
    pub draw_direct_link: Option<String>,
    #[serde(rename = "awayDirectLink")]
    pub away_direct_link: Option<String>,
}

/// One entry of `GET /value-bets`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ValueBet {
    #[serde(deserialize_with = "de::string")]
    pub id: String,
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    #[serde(deserialize_with = "de::string")]
    pub bookmaker: String,
    #[serde(deserialize_with = "de::or_default")]
    pub market: ReferenceMarket,
    #[serde(rename = "betSide")]
    pub bet_side: Option<String>,
    /// Bookmaker price / fair price x 100: 103.42 is a 3.42% edge.
    #[serde(rename = "expectedValue", deserialize_with = "de::or_default")]
    pub expected_value: f64,
    #[serde(rename = "expectedValueUpdatedAt")]
    pub expected_value_updated_at: Option<String>,
    #[serde(rename = "firstSeenAt")]
    pub first_seen_at: Option<String>,
    #[serde(rename = "bookmakerOddsUpdatedAt")]
    pub bookmaker_odds_updated_at: Option<String>,
    #[serde(rename = "bookmakerOdds", deserialize_with = "de::or_default")]
    pub bookmaker_odds: BookmakerOdds,
    pub event: Option<EventInfo>,
}

/// Event details of a dropping odds entry.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct DroppingEvent {
    #[serde(deserialize_with = "de::string")]
    pub home: String,
    #[serde(deserialize_with = "de::string")]
    pub away: String,
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    #[serde(deserialize_with = "de::or_default")]
    pub sport: Named,
    #[serde(deserialize_with = "de::or_default")]
    pub league: Named,
}

/// Drop in percent.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OddsDrop {
    #[serde(rename = "sinceOpening", deserialize_with = "de::or_default")]
    pub since_opening: f64,
    #[serde(rename = "12h")]
    pub h12: Option<f64>,
    #[serde(rename = "24h")]
    pub h24: Option<f64>,
    #[serde(rename = "48h")]
    pub h48: Option<f64>,
}

/// Opening and current price.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct DroppingMovement {
    #[serde(deserialize_with = "de::or_default")]
    pub opening: f64,
    #[serde(deserialize_with = "de::or_default")]
    pub current: f64,
    #[serde(deserialize_with = "de::or_default")]
    pub drop: OddsDrop,
}

/// One entry of `GET /dropping-odds`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct DroppingOdds {
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    pub event: Option<DroppingEvent>,
    #[serde(deserialize_with = "de::or_default")]
    pub market: MarketRef,
    #[serde(rename = "betSide", deserialize_with = "de::string")]
    pub bet_side: String,
    #[serde(deserialize_with = "de::or_default")]
    pub odds: DroppingMovement,
    /// Unix milliseconds.
    #[serde(rename = "lastMovedAt")]
    pub last_moved_at: Option<i64>,
    /// Unix milliseconds.
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<i64>,
}

/// Settlement record of one event.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Settlement {
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    #[serde(deserialize_with = "de::string")]
    pub sport: String,
    /// `pending`, `live`, `awaiting_result`, `settled` or `cancelled`.
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    /// `true` when you can stop polling.
    #[serde(rename = "final", deserialize_with = "de::or_default")]
    pub is_final: bool,
    #[serde(rename = "settledAt")]
    pub settled_at: Option<String>,
    pub scores: Option<Score>,
    #[serde(rename = "replacedBy", deserialize_with = "de::opt_id")]
    pub replaced_by: Option<i64>,
}

/// Response of `GET /settlements`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Settlements {
    #[serde(deserialize_with = "de::or_default")]
    pub settlements: Vec<Settlement>,
    #[serde(rename = "notFound", deserialize_with = "de::or_default")]
    pub not_found: Vec<String>,
}

/// The score a grade was based on.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct GradeBasis {
    #[serde(deserialize_with = "de::string")]
    pub scope: String,
    pub home: Option<f64>,
    pub away: Option<f64>,
}

/// Result of one selection.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Grade {
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    /// `won`, `lost`, `void`, `half_won`, `half_lost`, `pending` or `ungradeable`.
    #[serde(deserialize_with = "de::string")]
    pub result: String,
    pub reason: Option<String>,
    #[serde(rename = "final", deserialize_with = "de::or_default")]
    pub is_final: bool,
    /// Early grade that can still change. If you need a confirmed result, wait for `is_final`.
    #[serde(deserialize_with = "de::or_default")]
    pub provisional: bool,
    pub basis: Option<GradeBasis>,
    #[serde(rename = "replacedBy", deserialize_with = "de::opt_id")]
    pub replaced_by: Option<i64>,
}

/// Response of `POST /settlements/grade`, one grade per selection.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Grades {
    #[serde(deserialize_with = "de::or_default")]
    pub grades: Vec<Grade>,
}

/// One entry of `GET /outrights`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Outright {
    #[serde(deserialize_with = "de::id")]
    pub id: i64,
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    #[serde(deserialize_with = "de::or_default")]
    pub sport: Named,
    #[serde(deserialize_with = "de::or_default")]
    pub league: Named,
    /// `race`, `standings` or `season`.
    pub kind: Option<String>,
    pub gender: Option<String>,
    pub discipline: Option<String>,
    #[serde(rename = "bookmakerCount")]
    pub bookmaker_count: Option<i64>,
}

/// One runner of an outright market. Make Cut runners have `yes`/`no`, the others `odds`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OutrightRunner {
    #[serde(deserialize_with = "de::string")]
    pub label: String,
    #[serde(rename = "participantId", deserialize_with = "de::opt_id")]
    pub participant_id: Option<i64>,
    pub odds: Option<Decimal>,
    #[serde(rename = "layOdds")]
    pub lay_odds: Option<Decimal>,
    pub yes: Option<Decimal>,
    pub no: Option<Decimal>,
    #[serde(rename = "layYes")]
    pub lay_yes: Option<Decimal>,
    #[serde(rename = "layNo")]
    pub lay_no: Option<Decimal>,
}

/// One outright market at one bookmaker.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OutrightMarket {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub odds: Vec<OutrightRunner>,
}

/// Response of `GET /outrights/odds`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OutrightOdds {
    #[serde(deserialize_with = "de::id")]
    pub id: i64,
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    #[serde(deserialize_with = "de::or_default")]
    pub sport: Named,
    #[serde(deserialize_with = "de::or_default")]
    pub league: Named,
    pub kind: Option<String>,
    pub gender: Option<String>,
    pub discipline: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub bookmakers: BTreeMap<String, Vec<OutrightMarket>>,
}

/// Final position of one participant.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OutrightResultRow {
    #[serde(deserialize_with = "de::string")]
    pub label: String,
    #[serde(rename = "participantId", deserialize_with = "de::opt_id")]
    pub participant_id: Option<i64>,
    pub position: Option<i64>,
    #[serde(deserialize_with = "de::or_default")]
    pub tied: bool,
    #[serde(rename = "madeCut")]
    pub made_cut: Option<bool>,
    /// `finished`, `cut`, `withdrawn`, `disqualified` or `dnf`.
    #[serde(deserialize_with = "de::string")]
    pub status: String,
}

/// Winner of a player market.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OutrightPlayerResult {
    #[serde(deserialize_with = "de::string")]
    pub market: String,
    #[serde(deserialize_with = "de::string")]
    pub label: String,
    #[serde(rename = "participantId", deserialize_with = "de::opt_id")]
    pub participant_id: Option<i64>,
}

/// Response of `GET /outrights/results`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct OutrightResults {
    #[serde(deserialize_with = "de::id")]
    pub id: i64,
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    pub kind: Option<String>,
    pub gender: Option<String>,
    pub discipline: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub results: Vec<OutrightResultRow>,
    /// Participant ids per market.
    #[serde(deserialize_with = "de::or_default")]
    pub winners: BTreeMap<String, Vec<i64>>,
    #[serde(deserialize_with = "de::or_default")]
    pub players: Vec<OutrightPlayerResult>,
}

/// A bookmaker's own ids for one of our outcomes.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Mapping {
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    #[serde(deserialize_with = "de::string")]
    pub home: String,
    #[serde(deserialize_with = "de::string")]
    pub away: String,
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    #[serde(deserialize_with = "de::or_default")]
    pub sport: Named,
    #[serde(deserialize_with = "de::or_default")]
    pub league: Named,
    #[serde(deserialize_with = "de::string")]
    pub bookmaker: String,
    #[serde(deserialize_with = "de::string")]
    pub market: String,
    pub label: Option<String>,
    pub hdp: Option<f64>,
    pub side: Option<String>,
    #[serde(rename = "nativeEventId")]
    pub native_event_id: Option<String>,
    #[serde(rename = "marketId")]
    pub market_id: Option<String>,
    #[serde(rename = "outcomeId")]
    pub outcome_id: Option<String>,
    #[serde(rename = "outcomeLabel")]
    pub outcome_label: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub extra: BTreeMap<String, Value>,
    #[serde(deserialize_with = "de::or_default")]
    pub active: bool,
    #[serde(rename = "firstSeenAt")]
    pub first_seen_at: Option<String>,
    #[serde(rename = "lastCheckedAt")]
    pub last_checked_at: Option<String>,
}

/// Response of `GET /mappings`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct MappingsPage {
    #[serde(deserialize_with = "de::or_default")]
    pub data: Vec<Mapping>,
    /// Set while more pages remain.
    #[serde(rename = "nextCursor")]
    pub next_cursor: Option<String>,
}

/// A bookmaker that quotes same game parlays.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SgpBookmaker {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::or_default")]
    pub sports: Vec<String>,
    #[serde(rename = "maxLegs")]
    pub max_legs: Option<i64>,
    /// `live`, `paused` or `degraded`.
    #[serde(deserialize_with = "de::string")]
    pub status: String,
}

/// One bookmaker's view of a leg.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SgpLegBookmaker {
    #[serde(deserialize_with = "de::or_default")]
    pub eligible: bool,
    pub price: Option<Decimal>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
}

/// A leg that can go into a same game parlay.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SgpLeg {
    /// Pass this to [`SgpQuoteLeg::by_id`].
    #[serde(rename = "legId", deserialize_with = "de::string")]
    pub leg_id: String,
    #[serde(deserialize_with = "de::string")]
    pub market: String,
    pub hdp: Option<f64>,
    pub label: Option<String>,
    #[serde(deserialize_with = "de::string")]
    pub side: String,
    #[serde(deserialize_with = "de::or_default")]
    pub bookmakers: BTreeMap<String, SgpLegBookmaker>,
}

/// Whether a bookmaker's legs could be checked.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SgpLegsBookmaker {
    #[serde(deserialize_with = "de::string")]
    pub bookmaker: String,
    /// `ok`, `leg_unavailable`, `unsupported` or `temporarily_unavailable`.
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    #[serde(deserialize_with = "de::or_default")]
    pub retryable: bool,
    #[serde(rename = "nextAction")]
    pub next_action: Option<String>,
    /// For display. Branch on `status` and `next_action`.
    pub reason: Option<String>,
    /// Seconds.
    #[serde(rename = "retryAfter")]
    pub retry_after: Option<i64>,
}

/// Response of `GET /sgp/legs`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SgpLegs {
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    #[serde(deserialize_with = "de::string")]
    pub date: String,
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    #[serde(deserialize_with = "de::or_default")]
    pub bookmakers: Vec<SgpLegsBookmaker>,
    #[serde(deserialize_with = "de::or_default")]
    pub legs: Vec<SgpLeg>,
    #[serde(rename = "hasMore", deserialize_with = "de::or_default")]
    pub has_more: bool,
}

/// A leg as priced by one bookmaker.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SgpQuotedLeg {
    #[serde(rename = "legId", deserialize_with = "de::string")]
    pub leg_id: String,
    pub price: Option<Decimal>,
    pub hdp: Option<f64>,
    #[serde(rename = "priceMoved", deserialize_with = "de::or_default")]
    pub price_moved: bool,
}

/// One bookmaker's answer to a quote request.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SgpQuote {
    #[serde(deserialize_with = "de::string")]
    pub bookmaker: String,
    /// `ok`, `not_combinable`, `leg_unavailable`, `suspended`, `unsupported`, `timeout` or `temporarily_unavailable`.
    #[serde(deserialize_with = "de::string")]
    pub status: String,
    pub price: Option<Decimal>,
    #[serde(rename = "legsMultiplied")]
    pub legs_multiplied: Option<Decimal>,
    #[serde(rename = "priceAdjustmentPct")]
    pub price_adjustment_pct: Option<Decimal>,
    #[serde(deserialize_with = "de::or_default")]
    pub legs: Vec<SgpQuotedLeg>,
    /// The legs that made the quote fail, when named.
    #[serde(rename = "legIds", deserialize_with = "de::or_default")]
    pub leg_ids: Vec<String>,
    #[serde(rename = "durationMs")]
    pub duration_ms: Option<i64>,
    #[serde(rename = "quotedAt")]
    pub quoted_at: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub cached: bool,
    #[serde(rename = "cacheExpiresAt")]
    pub cache_expires_at: Option<String>,
    #[serde(deserialize_with = "de::or_default")]
    pub retryable: bool,
    /// Seconds.
    #[serde(rename = "retryAfter")]
    pub retry_after: Option<i64>,
    /// `change_legs`, `remove_leg`, `refresh_legs`, `retry`, `retry_later` or `choose_other_bookmaker`.
    #[serde(rename = "nextAction")]
    pub next_action: Option<String>,
    /// For display. Branch on `status` and `next_action`.
    pub reason: Option<String>,
}

/// Response of `POST /sgp/quote`, in request order.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SgpQuotes {
    #[serde(rename = "eventId", deserialize_with = "de::id")]
    pub event_id: i64,
    #[serde(deserialize_with = "de::or_default")]
    pub quotes: Vec<SgpQuote>,
}
