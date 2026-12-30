#![cfg(feature = "ws")]
use std::time::Duration;

use futures_util::SinkExt;
use odds_api_io::ws::{Config, Error, Stream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::Message as M;

const KEY: &str = "secret-key-123";

fn cfg(l: &TcpListener) -> Config {
    Config {
        api_key: KEY.into(),
        url: format!("ws://{}/v3/ws", l.local_addr().unwrap()),
        markets: vec!["ML".into()],
        max_reconnect_delay: Duration::from_millis(20),
        ..Default::default()
    }
}

async fn serve(l: &TcpListener, msgs: &[&str], close: (u16, &str)) -> String {
    let (io, _) = l.accept().await.unwrap();
    let mut uri = String::new();
    #[allow(clippy::result_large_err)]
    let on_request = |r: &Request, resp: Response| {
        uri = r.uri().to_string();
        assert!(r.headers()["sec-websocket-extensions"]
            .to_str()
            .unwrap()
            .contains("permessage-deflate"));
        Ok(resp)
    };
    let mut ws = accept_hdr_async(io, on_request).await.unwrap();
    for m in msgs {
        ws.send(M::text(*m)).await.unwrap();
    }
    let frame = CloseFrame {
        code: CloseCode::from(close.0),
        reason: close.1.to_owned().into(),
    };
    ws.close(Some(frame)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    uri
}

async fn refuse(l: &TcpListener, status: &str) {
    let (mut io, _) = l.accept().await.unwrap();
    let mut buf = [0; 4096];
    let _ = io.read(&mut buf).await.unwrap();
    io.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
        .await
        .unwrap();
}

#[tokio::test]
async fn resumes_from_the_highest_seq_and_stops_when_replaced() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut s = Stream::new(cfg(&l)).unwrap();
    let server = tokio::spawn(async move {
        let a = serve(&l, &[
            r#"{"type":"welcome","message":"hi"}"#,
            r#"{"type":"updated","seq":12,"id":"99","bookie":"Bet365","markets":[{"name":"ML","odds":[{"home":"2.10"}]}]}"#,
            r#"{"type":"deleted","seq":11,"id":"98","bookie":"Bet365"}"#,
        ], (1012, "restart")).await;
        refuse(&l, "503 Service Unavailable").await;
        // A 403 while the server restarts is retried after a live connection dropped.
        refuse(&l, "403 Forbidden").await;
        let b = serve(
            &l,
            &[r#"{"type":"resync_required","reason":"too old","seq":50}"#],
            (1012, ""),
        )
        .await;
        let c = serve(&l, &[], (1008, "newer connection on this key")).await;
        (a, b, c)
    });
    assert_eq!(s.next().await.unwrap().kind, "welcome");
    let m = s.next().await.unwrap();
    assert_eq!(
        (m.id, m.markets[0].odds[0].home.as_ref().unwrap().as_str()),
        (99, "2.10")
    );
    assert_eq!(s.next().await.unwrap().kind, "deleted");
    assert_eq!(
        s.last_seq(),
        Some(12),
        "a lower seq does not move the resume point back"
    );
    assert_eq!(s.next().await.unwrap().kind, "resync_required");
    assert_eq!(s.last_seq(), None);
    assert!(matches!(s.next().await, Err(Error::Replaced)));
    let (a, b, c) = server.await.unwrap();
    assert!(
        a.contains("markets=ML") && a.contains("replayComplete=true") && !a.contains("lastSeq"),
        "{a}"
    );
    assert!(b.contains("lastSeq=12"), "{b}");
    assert!(!c.contains("lastSeq"), "{c}");
}

#[tokio::test]
async fn first_403_and_attempt_limit_are_final() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let c = cfg(&l);
    let server = tokio::spawn(async move {
        refuse(&l, "403 Forbidden").await;
        refuse(&l, "500 Oops").await;
        refuse(&l, "500 Oops").await;
    });
    assert!(matches!(
        Stream::new(c.clone()).unwrap().next().await,
        Err(Error::Refused { status: 403, .. })
    ));
    let mut s = Stream::new(Config {
        max_reconnect_attempts: Some(1),
        ..c
    })
    .unwrap();
    assert!(matches!(s.next().await, Err(Error::Refused { status: 500, .. })));
    server.await.unwrap();
}

#[test]
fn bad_config_is_refused_and_debug_hides_the_key() {
    assert!(Stream::new(Config::default()).is_err());
    assert!(Stream::new(Config {
        api_key: KEY.into(),
        ..Default::default()
    })
    .is_err());
    let ok = Config {
        api_key: KEY.into(),
        markets: vec!["ML".into()],
        ..Default::default()
    };
    assert!(!format!("{ok:?} {:?}", Stream::new(ok.clone()).unwrap()).contains(KEY));
}

#[tokio::test]
async fn cancelled_next_keeps_the_handshake_and_the_read_deadline() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut s = Stream::new(Config {
        read_timeout: Duration::from_millis(300),
        ..cfg(&l)
    })
    .unwrap();
    let server = tokio::spawn(async move {
        // A slow handshake, then silence.
        let (io, _) = l.accept().await.unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
        let mut ws = tokio_tungstenite::accept_async(io).await.unwrap();
        ws.send(M::text(r#"{"type":"welcome"}"#)).await.unwrap();
        // The next connection can only come from the read timeout.
        let second = tokio::time::timeout(Duration::from_secs(3), l.accept()).await;
        drop(ws);
        second.is_ok()
    });
    let mut kinds = vec![];
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let end = tokio::time::Instant::now() + Duration::from_millis(900);
    while tokio::time::Instant::now() < end {
        tokio::select! {
            m = s.next() => kinds.push(m.unwrap().kind),
            _ = tick.tick() => {}
        }
    }
    assert_eq!(kinds, ["welcome"]);
    assert!(server.await.unwrap(), "a silent connection is replaced");
}

#[tokio::test]
async fn an_unreadable_message_does_not_stop_the_stream() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut s = Stream::new(cfg(&l)).unwrap();
    tokio::spawn(async move {
        let bad = r#"{"type":"updated","seq":5,"id":"9","bookie":"Bet365","markets":"oops"}"#;
        serve(
            &l,
            &[bad, r#"{"type":"deleted","seq":6,"id":"9","bookie":"Bet365"}"#],
            (1012, ""),
        )
        .await
    });
    let m = s.next().await.unwrap();
    assert_eq!(
        (m.kind.as_str(), m.id, m.bookie.as_str(), m.seq),
        ("undecodable", 9, "Bet365", Some(5))
    );
    assert_eq!(s.next().await.unwrap().kind, "deleted");
    assert_eq!(s.last_seq(), Some(6));
}

#[tokio::test]
async fn a_redirect_does_not_show_the_key() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let c = Config {
        api_key: format!("{KEY}\n"),
        max_reconnect_attempts: Some(0),
        ..cfg(&l)
    };
    let server = tokio::spawn(async move {
        refuse(&l, &format!("301 Moved\r\nLocation: https://example.com/?apiKey={KEY}")).await;
    });
    let e = Stream::new(c).unwrap().next().await.unwrap_err();
    assert!(!format!("{e} {e:?}").contains(KEY), "{e:?}");
    server.await.unwrap();
}
