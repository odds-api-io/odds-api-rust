use std::time::Duration;

use odds_api_io::params::*;
use odds_api_io::types::{GradeSelection, SgpQuoteLeg};
use odds_api_io::{Client, Error};
use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "secret-key-123";

fn client(s: &MockServer) -> Client {
    Client::builder(KEY)
        .base_url(format!("{}/v3/", s.uri()))
        .max_retry_delay(Duration::from_millis(20))
        .build()
        .unwrap()
}

#[tokio::test]
async fn odds_decode_strings_numbers_nulls_and_unknown_fields() {
    let s = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/odds"))
        .and(query_param("eventId", "7"))
        .and(query_param("bookmakers", "Bet365,Betfair Exchange"))
        .and(query_param("markets", "ML"))
        .and(query_param("apiKey", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "7", "homeId": null, "league": null, "brandNew": {"x": 1},
            "scores": {"home": 1, "away": null, "periods": {"p1": {"home": 1, "away": 0}}},
            "bookmakers": {"Bet365": [{"name": "ML", "odds": [
                {"home": "2.10", "draw": 3.4, "away": null, "1X": "1.30", "depthHome": 12.5, "hdp": -0.5}]}]}
        })))
        .mount(&s)
        .await;
    let odds = client(&s)
        .odds(&OddsParams::new(7, ["Bet365", "Betfair Exchange"]).markets(["ML"]))
        .await
        .unwrap();
    assert_eq!((odds.id, odds.home_id), (7, None));
    assert_eq!(odds.scores.as_ref().unwrap().away, None);
    let line = &odds.market("Bet365", "ML").unwrap().odds[0];
    assert_eq!(line.home.as_ref().unwrap().as_str(), "2.10");
    assert_eq!(line.draw.as_ref().unwrap().to_f64(), Some(3.4));
    assert!(line.away.is_none());
    assert_eq!(line.price("1X").unwrap().as_str(), "1.30");
    assert_eq!(line.price("depthHome").unwrap().to_f64(), Some(12.5));
    assert_eq!(line.price("home").unwrap().as_str(), "2.10");
    assert_eq!(line.hdp, Some(-0.5));
}

#[tokio::test]
async fn null_list_is_empty_and_rate_limit_is_kept() {
    let s = MockServer::start().await;
    Mock::given(path("/v3/events"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-RateLimit-Limit", "5000")
                .insert_header("X-RateLimit-Remaining", "4999")
                .insert_header("X-RateLimit-Reset", "2026-12-30T11:00:00Z")
                .set_body_string("null"),
        )
        .mount(&s)
        .await;
    let c = client(&s);
    assert!(c.last_rate_limit().is_none());
    let p = EventsParams {
        sport: "football".into(),
        ..Default::default()
    };
    assert!(c.events(&p).await.unwrap().is_empty());
    let rl = c.last_rate_limit().unwrap();
    assert_eq!((rl.limit, rl.remaining), (Some(5000), Some(4999)));
}

#[tokio::test]
async fn retries_5xx_then_succeeds() {
    let s = MockServer::start().await;
    Mock::given(path("/v3/sports"))
        .respond_with(ResponseTemplate::new(503).insert_header("Retry-After", "5"))
        .up_to_n_times(2)
        .mount(&s)
        .await;
    Mock::given(path("/v3/sports"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"name": "Football", "slug": "football"}])))
        .mount(&s)
        .await;
    assert_eq!(client(&s).sports().await.unwrap()[0].slug, "football");
    assert_eq!(s.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn long_429_and_put_are_not_retried() {
    let s = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "600")
                .set_body_json(json!({"error": "Rate limit exceeded"})),
        )
        .mount(&s)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&s)
        .await;
    let c = client(&s);
    let err = c.sports().await.unwrap_err();
    assert!(err.is_rate_limited());
    let api = err.as_api().unwrap();
    assert_eq!(api.message, "Rate limit exceeded");
    assert_eq!(api.retry_after, Some(Duration::from_secs(600)));
    assert_eq!(c.select_bookmakers(&["Bet365"]).await.unwrap_err().status(), Some(500));
    assert_eq!(s.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn errors_never_show_the_key() {
    let s = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"error": format!("bad key {KEY}")})))
        .mount(&s)
        .await;
    let c = client(&s);
    let api = c.sports().await.unwrap_err();
    let dead = Client::builder(KEY)
        .base_url("http://127.0.0.1:1")
        .max_retries(0)
        .build()
        .unwrap();
    let transport = dead.sports().await.unwrap_err();
    assert!(matches!(transport, Error::Transport(_)));
    for text in [
        format!("{api} {api:?}"),
        format!("{transport} {transport:?}"),
        format!("{c:?}"),
    ] {
        assert!(!text.contains(KEY), "{text}");
    }
}

#[tokio::test]
async fn bodies_batches_and_headers() {
    let s = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v3/settlements/grade"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"grades": [{"ref": "a", "eventId": 1, "result": "won", "final": true, "reason": null}]}),
        ))
        .mount(&s)
        .await;
    Mock::given(method("POST"))
        .and(path("/v3/sgp/quote"))
        .and(body_json(json!({"eventId": 5, "bookmakers": "BetMGM,BetRivers",
            "legs": [{"legId": "x"}, {"market": "Totals", "side": "over", "hdp": 2.5}]})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"eventId": 5, "quotes": [{"bookmaker": "BetMGM", "status": "ok", "price": "3.10"}]}),
            ),
        )
        .mount(&s)
        .await;
    Mock::given(path("/v3/odds/updated"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Next-Since", "1700000010")
                .insert_header("X-Unknown-Markets", "Foo, Bar")
                .set_body_string("[]"),
        )
        .mount(&s)
        .await;
    let c = client(&s);
    let sel = GradeSelection {
        event_id: 1,
        market: "ML".into(),
        side: Some("home".into()),
        ..Default::default()
    };
    let grades = c.grade(&vec![sel; 51]).await.unwrap();
    assert_eq!(grades.len(), 2, "51 selections go out in two requests");
    assert!(grades[0].is_final);
    let q = c
        .sgp_quote(
            5,
            &["BetMGM", "BetRivers"],
            &[
                SgpQuoteLeg::by_id("x"),
                SgpQuoteLeg::by_market("Totals", "over", Some(2.5)),
            ],
        )
        .await
        .unwrap();
    assert_eq!(q.quotes[0].price.as_ref().unwrap().as_str(), "3.10");
    let u = c
        .updated_odds(&UpdatedOddsParams {
            since: 1700000000,
            bookmaker: "Bet365".into(),
            sport: "football".into(),
            markets: vec!["ML".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(u.next_since, Some(1700000010));
    assert_eq!(u.unknown_markets, ["Foo", "Bar"]);
}

#[tokio::test]
async fn missing_parameters_send_nothing() {
    let s = MockServer::start().await;
    let c = client(&s);
    assert!(matches!(
        c.events(&EventsParams::default()).await,
        Err(Error::InvalidParameter(_))
    ));
    assert!(matches!(
        c.odds(&OddsParams::default()).await,
        Err(Error::InvalidParameter(_))
    ));
    assert!(matches!(c.settlements(&[]).await, Err(Error::InvalidParameter(_))));
    assert!(s.received_requests().await.unwrap().is_empty());
    assert!(Client::new(" ").is_err());
}

#[tokio::test]
async fn a_redirect_does_not_pass_the_key_on() {
    let (a, b) = (MockServer::start().await, MockServer::start().await);
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", format!("{}/x", b.uri())))
        .mount(&a)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("[]"))
        .mount(&b)
        .await;
    client(&a).sports().await.unwrap();
    let seen = format!("{:?}", b.received_requests().await.unwrap());
    assert!(!seen.contains(KEY), "{seen}");
}
