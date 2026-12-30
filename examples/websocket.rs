//! Live prices: `ODDS_API_KEY=... cargo run --example websocket`
use odds_api_io::ws::{Config, Stream};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = Stream::new(Config {
        api_key: std::env::var("ODDS_API_KEY")?,
        markets: vec!["ML".into(), "Totals".into()],
        sports: vec!["football".into()],
        ..Default::default()
    })?;
    for _ in 0..20 {
        let msg = stream.next().await?;
        println!(
            "{} {} {} markets={} seq={:?}",
            msg.kind,
            msg.id,
            msg.bookie,
            msg.markets.len(),
            msg.seq
        );
    }
    Ok(())
}
