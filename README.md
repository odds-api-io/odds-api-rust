# odds-api-io

Rust client for [Odds-API.io](https://odds-api.io): pre-match and live odds from 500+ bookmakers, including exchanges and prediction markets, over REST and WebSocket, with historical closing lines and a result settlement and grading API.

Docs: <https://docs.odds-api.io>
Pricing: <https://odds-api.io/pricing>

## Install

```toml
[dependencies]
odds-api-io = "0.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

You need an API key from [odds-api.io/pricing](https://odds-api.io/pricing). Rust 1.85 or newer.

## Quickstart

```rust,no_run
use odds_api_io::params::{EventsParams, OddsParams};
use odds_api_io::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::new(std::env::var("ODDS_API_KEY")?)?;

    let events = client
        .events(&EventsParams {
            sport: "football".into(),
            league: Some("england-premier-league".into()),
            ..Default::default()
        })
        .await?;

    let odds = client
        .odds(&OddsParams::new(events[0].id, ["Bet365", "SingBet"]).markets(["ML", "Totals"]))
        .await?;

    for (bookmaker, markets) in &odds.bookmakers {
        for market in markets {
            println!("{bookmaker} {}: {:?}", market.name, market.odds);
        }
    }
    Ok(())
}
```

Prices are `Decimal` values that keep the exact string the API sent; call `to_f64()` for a number. Keys without a field of their own, such as `1X`, are read with `line.price("1X")`.

Market names must match exactly. `client.markets("football")` lists the names a sport serves.

## WebSocket

`ws::Stream` reconnects on its own and resumes where it left off. WebSocket access is a plan add-on.

```rust,no_run
use odds_api_io::params::OddsParams;
use odds_api_io::ws::{Config, Stream};
use odds_api_io::Client;

# async fn run() -> Result<(), Box<dyn std::error::Error>> {
let key = std::env::var("ODDS_API_KEY")?;
let params = OddsParams::new(123456, ["Bet365"]).markets(["ML", "Totals"]);

// A snapshot with its sequence number, then the stream from that point on.
let snapshot = Client::new(&key)?.odds_snapshot(&params).await?;
let mut stream = Stream::new(Config {
    api_key: key,
    markets: params.markets.clone(),
    event_ids: params.event_ids.clone(),
    last_seq: snapshot.seq,
    ..Default::default()
})?;

loop {
    let msg = stream.next().await?;
    if msg.kind == "updated" {
        // The complete set for this event and bookmaker: replace, do not merge.
        println!("{} {} {:?}", msg.id, msg.bookie, msg.markets);
    }
}
# }
```

`next()` returns an error only when the stream has stopped for good: the server refused the key or the filters, or a newer connection on the same key replaced this one. Without the WebSocket part: `default-features = false`.

## Methods

| Area | Methods |
|------|---------|
| Catalogue | `sports`, `leagues`, `markets`, `bookmakers`, `selected_bookmakers`, `select_bookmakers`, `clear_selected_bookmakers` |
| Events | `events`, `event`, `live_events`, `search_events` |
| Odds | `odds`, `odds_multi`, `odds_snapshot`, `updated_odds`, `movements`, `odds_summary`, `odds_summary_multi` |
| Analysis | `value_bets`, `arbitrage_bets`, `dropping_odds` |
| Historical | `historical_events`, `search_historical_events`, `historical_odds`, `closing_lines` |
| Settlement | `settlements`, `grade` |
| Same game parlays | `sgp_bookmakers`, `sgp_legs`, `sgp_quote` |
| Outrights | `outrights`, `outright_odds`, `outright_results` |
| Participants | `participants`, `participant`, `participant_logo` |
| Mappings | `mappings` |

Which endpoints a key can use depends on the plan. Parameters and responses are described in the [API reference](https://docs.odds-api.io/api-reference/introduction).

## Errors and retries

```rust,no_run
# async fn run(client: odds_api_io::Client) {
use odds_api_io::Error;

match client.sports().await {
    Ok(sports) => println!("{}", sports.len()),
    Err(Error::Api(e)) => println!("{} {} {:?}", e.status, e.message, e.rate_limit),
    Err(e) => println!("{e}"),
}
# }
```

Requests are retried twice after a 500, 502, 503, 504 or a network error, and after a 429 that asks for a wait of 10 seconds or less. Changes to your bookmaker selection are never retried. Change this, the timeout or the HTTP client with `Client::builder(key)`. Errors never contain your API key.

## Other languages

[Python](https://github.com/odds-api-io/odds-api-python), [Node.js](https://github.com/odds-api-io/odds-api-node), [Go](https://github.com/odds-api-io/odds-api-go), [PHP](https://github.com/odds-api-io/odds-api-php), [R](https://github.com/odds-api-io/odds-api-r)

## License

MIT
