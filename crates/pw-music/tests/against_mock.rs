#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Sign-in, refresh, reading and driving playback against a stand-in for Spotify.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use pw_music::{Control, Endpoints, MusicError, Spotify};
use pw_session::secrets::{MemoryStore, SecretStore};
use serde_json::{Value, json};

#[derive(Default)]
struct Mock {
    /// Every API call, as `METHOD path?query`.
    calls: Vec<String>,
    /// The bearer tokens the API saw.
    bearers: Vec<String>,
    /// Token requests by grant type.
    grants: Vec<String>,
    /// The PKCE verifier the code was traded with.
    verifier: Option<String>,
    premium: bool,
    device: bool,
}

type S = Arc<Mutex<Mock>>;

async fn token(
    State(s): State<S>,
    Form(f): Form<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let mut m = s.lock().unwrap();
    let grant = f.get("grant_type").cloned().unwrap_or_default();
    m.grants.push(grant.clone());
    match grant.as_str() {
        "authorization_code" => {
            assert_eq!(f.get("code").map(String::as_str), Some("the-code"));
            assert_eq!(
                f.get("client_id").map(String::as_str),
                Some("0123456789abcdef0123456789abcdef")
            );
            m.verifier = f.get("code_verifier").cloned();
            Json(json!({"access_token": "a1", "expires_in": 3600, "refresh_token": "r1"})).into_response()
        }
        "refresh_token" if f.get("refresh_token").map(String::as_str) == Some("r1") => {
            Json(json!({"access_token": "a2", "expires_in": 3600})).into_response()
        }
        _ => (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response(),
    }
}

fn record(s: &S, h: &HeaderMap, what: String) {
    let mut m = s.lock().unwrap();
    m.calls.push(what);
    if let Some(b) = h.get("authorization").and_then(|v| v.to_str().ok()) {
        m.bearers.push(b.trim_start_matches("Bearer ").to_string());
    }
}

async fn me(State(s): State<S>, h: HeaderMap) -> impl IntoResponse {
    record(&s, &h, "GET /me".into());
    Json(json!({"display_name": "Sigma", "id": "u1"}))
}

async fn player(State(s): State<S>, h: HeaderMap) -> impl IntoResponse {
    record(&s, &h, "GET /me/player".into());
    if !s.lock().unwrap().device {
        return StatusCode::NO_CONTENT.into_response();
    }
    Json(json!({"is_playing": true, "progress_ms": 1000, "repeat_state": "off", "shuffle_state": false,
        "device": {"id": "d1", "name": "Laptop", "type": "Computer", "is_active": true, "volume_percent": 40},
        "item": {"type": "track", "name": "Focus", "duration_ms": 180000, "artists": [{"name": "A"}], "album": {"name": "B", "images": []}}}))
    .into_response()
}

async fn control(
    State(s): State<S>,
    h: HeaderMap,
    uri: axum::http::Uri,
    method: axum::http::Method,
    body: String,
) -> impl IntoResponse {
    record(
        &s,
        &h,
        format!(
            "{method} {}{}",
            uri.path(),
            uri.query().map(|q| format!("?{q}")).unwrap_or_default()
        ),
    );
    if !body.is_empty() {
        s.lock().unwrap().calls.push(format!("body {body}"));
    }
    let m = s.lock().unwrap();
    if !m.premium {
        return (StatusCode::FORBIDDEN, Json(json!({"error": {"status": 403, "message": "Player command failed: Premium required", "reason": "PREMIUM_REQUIRED"}}))).into_response();
    }
    if !m.device {
        return (StatusCode::NOT_FOUND, Json(json!({"error": {"status": 404, "message": "Player command failed: No active device found", "reason": "NO_ACTIVE_DEVICE"}}))).into_response();
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn playlists(State(s): State<S>, h: HeaderMap, Query(_q): Query<Value>) -> impl IntoResponse {
    record(&s, &h, "GET /me/playlists".into());
    Json(
        json!({"items": [{"id": "p1", "name": "Deep work", "uri": "spotify:playlist:p1", "tracks": {"total": 42}, "images": [], "owner": {"display_name": "Sigma"}}]}),
    )
}

async fn free_port() -> u16 {
    let l = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    l.local_addr().unwrap().port()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sign_in_read_and_drive_playback() {
    let state: S = Arc::new(Mutex::new(Mock::default()));
    let app = Router::new()
        .route("/api/token", post(token))
        .route("/v1/me", get(me))
        .route("/v1/me/player", get(player).put(control))
        .route("/v1/me/player/play", put(control))
        .route("/v1/me/player/pause", put(control))
        .route("/v1/me/player/next", post(control))
        .route("/v1/me/player/volume", put(control))
        .route("/v1/me/playlists", get(playlists))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let endpoints = Endpoints {
        accounts: base.clone(),
        api: format!("{base}/v1"),
        redirect_port: free_port().await,
    };
    let spotify = Spotify::new(secrets.clone(), endpoints.clone());

    // Nothing works before a Client ID, and a wrong one is refused.
    assert_eq!(spotify.player().await.unwrap_err(), MusicError::NotConnected);
    assert_eq!(
        spotify
            .connect(|_| Ok(()), Duration::from_secs(1))
            .await
            .unwrap_err(),
        MusicError::NoClientId
    );
    assert_eq!(
        spotify.set_client_id(Some("nope")).unwrap_err(),
        MusicError::BadClientId
    );
    spotify
        .set_client_id(Some("0123456789abcdef0123456789abcdef"))
        .unwrap();

    // Sign in: the "browser" opens the consent URL, Spotify sends it back to the loopback.
    let opened: Arc<Mutex<Option<String>>> = Arc::default();
    let seen = opened.clone();
    let redirect = endpoints.redirect_uri();
    let name = spotify
        .connect(
            move |url| {
                *seen.lock().unwrap() = Some(url.to_string());
                let u = url::Url::parse(url).unwrap();
                let q: std::collections::HashMap<String, String> = u.query_pairs().into_owned().collect();
                let back = format!("{redirect}?code=the-code&state={}", q["state"]);
                tokio::spawn(async move {
                    // A stray request first (a browser's favicon), then the answer.
                    let _ = reqwest::get(format!("{}/favicon.ico", back.split("/callback").next().unwrap()))
                        .await;
                    let page = reqwest::get(back).await.unwrap().text().await.unwrap();
                    assert!(page.contains("connected to Spotify"), "{page}");
                });
                Ok(())
            },
            Duration::from_secs(10),
        )
        .await
        .unwrap();
    assert_eq!(name, "Sigma");
    let url = opened.lock().unwrap().clone().unwrap();
    assert!(
        url.contains("code_challenge_method=S256") && url.contains("user-modify-playback-state"),
        "{url}"
    );
    assert!(url.contains(
        &url::form_urlencoded::byte_serialize(endpoints.redirect_uri().as_bytes()).collect::<String>()
    ));
    // The verifier traded is the one whose challenge went to the consent page.
    let verifier = state.lock().unwrap().verifier.clone().unwrap();
    let challenge = {
        use base64::Engine as _;
        use sha2::Digest as _;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()))
    };
    assert!(url.contains(&challenge));
    assert!(spotify.connected());
    assert_eq!(
        secrets
            .get(pw_music::SERVICE, "refresh-token")
            .unwrap()
            .as_deref(),
        Some("r1"),
        "kept in the keychain"
    );

    // Nothing plays yet: no device.
    assert_eq!(spotify.player().await.unwrap(), None);
    state.lock().unwrap().device = true;
    let p = spotify.player().await.unwrap().unwrap();
    assert!(p.playing);
    assert_eq!(p.track.unwrap().name, "Focus");
    assert_eq!(spotify.playlists().await.unwrap()[0].tracks, 42);

    // Controls need Premium; then they go through.
    assert_eq!(
        spotify.control(&Control::Pause).await.unwrap_err(),
        MusicError::Premium
    );
    state.lock().unwrap().premium = true;
    spotify.control(&Control::Pause).await.unwrap();
    spotify.control(&Control::Volume { percent: 150 }).await.unwrap();
    spotify
        .control(&Control::PlayContext {
            uri: "spotify:playlist:p1".into(),
            device: Some("d1".into()),
        })
        .await
        .unwrap();
    state.lock().unwrap().device = false;
    assert_eq!(
        spotify.control(&Control::Next).await.unwrap_err(),
        MusicError::NoDevice
    );
    let calls = state.lock().unwrap().calls.clone();
    assert!(
        calls.contains(&"PUT /v1/me/player/volume?volume_percent=100".to_string()),
        "{calls:?}"
    );
    assert!(
        calls.contains(&"PUT /v1/me/player/play?device_id=d1".to_string()),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c.contains("spotify:playlist:p1")),
        "{calls:?}"
    );

    // A second Spotify (the app started again) refreshes from the keychain.
    let again = Spotify::new(secrets.clone(), endpoints.clone());
    state.lock().unwrap().device = true;
    assert!(again.player().await.unwrap().is_some());
    assert!(
        state.lock().unwrap().bearers.contains(&"a2".to_string()),
        "a refreshed token"
    );
    assert!(
        state
            .lock()
            .unwrap()
            .grants
            .contains(&"refresh_token".to_string())
    );

    // Disconnect forgets the sign-in; a new Client ID does too.
    again.disconnect().unwrap();
    assert!(!again.connected());
    assert_eq!(again.player().await.unwrap_err(), MusicError::NotConnected);
    assert!(again.client_id().is_some(), "the Client ID stays");
}
