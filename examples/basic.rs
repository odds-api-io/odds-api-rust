//! Upcoming matches and their prices: `ODDS_API_KEY=... cargo run --example basic`
use odds_api_io::params::{EventsParams, OddsParams};
use odds_api_io::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::new(std::env::var("ODDS_API_KEY")?)?;
    let events = client
        .events(&EventsParams {
            sport: "football".into(),
            status: vec!["pending".into()],
            bookmaker: Some("Bet365".into()),
            limit: Some(3),
            ..Default::default()
        })
        .await?;
    for event in &events {
        println!("{} v {} ({})", event.home, event.away, event.date);
        let odds = client
            .odds(&OddsParams::new(event.id, ["Bet365"]).markets(["ML"]))
            .await?;
        if let Some(line) = odds.market("Bet365", "ML").and_then(|m| m.odds.first()) {
            println!("  home {:?} draw {:?} away {:?}", line.home, line.draw, line.away);
        }
    }
    println!("{:?}", client.last_rate_limit());
    Ok(())
}
