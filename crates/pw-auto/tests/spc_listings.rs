#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The listing check against a local stand-in for OpenFIGI's mapping endpoint.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use pw_auto::spc_listings::{ListingStatus, Lookup, verify};
use serde_json::{Value, json};

#[derive(Default)]
struct Seen {
    requests: Vec<Value>,
    keys: Vec<Option<String>>,
    limited_once: bool,
}

async fn mapping(
    State(s): State<Arc<Mutex<Seen>>>,
    headers: HeaderMap,
    axum::Json(jobs): axum::Json<Value>,
) -> Response {
    let mut s = s.lock().unwrap();
    if !s.limited_once {
        s.limited_once = true;
        let mut r = (StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
        r.headers_mut().insert("retry-after", "0".parse().unwrap());
        return r;
    }
    s.keys.push(
        headers
            .get("x-openfigi-apikey")
            .map(|v| v.to_str().unwrap().to_string()),
    );
    s.requests.push(jobs.clone());
    let answers: Vec<Value> = jobs
        .as_array()
        .unwrap()
        .iter()
        .map(|j| {
            let isin = j["idValue"].as_str().unwrap();
            let mic = j.get("micCode").and_then(Value::as_str);
            match (isin, mic) {
                ("US0378331005", Some("XNAS") | None) => json!({"data": [{"figi": "BBG000B9XRY4", "name": "APPLE INC", "ticker": "AAPL", "exchCode": "US"}]}),
                ("DE0007164600", None) => json!({"data": [{"figi": "BBG000BG7DY8", "name": "SAP SE", "ticker": "SAP", "exchCode": "GY"}]}),
                _ => json!({"warning": "No identifier found."}),
            }
        })
        .collect();
    axum::Json(Value::Array(answers)).into_response()
}

#[tokio::test]
async fn listings_are_checked_on_the_named_exchange_then_anywhere() {
    let state = Arc::new(Mutex::new(Seen::default()));
    let app = Router::new()
        .route("/v3/mapping", post(mapping))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let items = vec![
        Lookup {
            isin: "US0378331005".into(),
            mic: "XNAS".into(),
            ticker: "AAPL".into(),
        },
        // SAP named on Nasdaq: a real ISIN on another exchange.
        Lookup {
            isin: "DE0007164600".into(),
            mic: "XNAS".into(),
            ticker: "SAP".into(),
        },
        Lookup {
            isin: "US0378331006".into(),
            mic: "XNAS".into(),
            ticker: "FAKE".into(),
        },
    ];
    let found = verify(&base, Some("test-key"), &items).await.unwrap();
    let status: Vec<ListingStatus> = found.iter().map(|l| l.status).collect();
    assert_eq!(
        status,
        vec![
            ListingStatus::Listed,
            ListingStatus::OtherExchange,
            ListingStatus::NotFound
        ]
    );
    assert!(found[0].detail.contains("APPLE INC"));
    assert!(found[1].detail.contains("not on XNAS"), "{}", found[1].detail);
    {
        let s = state.lock().unwrap();
        // One request on the named exchange (after waiting out the 429), one anywhere for the misses.
        assert_eq!(s.requests.len(), 2);
        assert_eq!(s.requests[0][0]["micCode"], "XNAS");
        assert!(s.requests[1][0].get("micCode").is_none());
        assert_eq!(s.requests[1].as_array().unwrap().len(), 2);
        assert_eq!(s.keys[0].as_deref(), Some("test-key"));
    }

    // A service that cannot be reached leaves everything unchecked, never wrong.
    let none = verify("http://127.0.0.1:9/", None, &items[..1]).await.unwrap();
    assert_eq!(none[0].status, ListingStatus::Unchecked);
}
