//! Music while you work. [`free`] finds radio stations and tracks that play inside Pitwall itself;
//! the rest of this crate is Spotify, as a remote for the Spotify app you already run (on this
//! computer, your phone or a speaker), not a player inside Pitwall. The desktop web view cannot
//! play Spotify's protected audio on every platform, and Spotify's own app plays it best; Pitwall
//! shows what is playing and drives it through Spotify's Web API (Spotify Connect).
//!
//! Sign-in is Spotify's Authorization Code flow with PKCE: your Spotify app's Client ID is all it
//! needs (no client secret is kept anywhere). The browser opens Spotify's consent page, Spotify
//! returns to a one-off listener on `127.0.0.1`, and the refresh token is kept in the OS keychain;
//! access tokens live in memory only. Reading what plays works on any account; controlling
//! playback needs Spotify Premium, and the error says so.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use pw_session::secrets::SecretStore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub mod free;

/// The port Spotify returns to after sign-in: register `http://127.0.0.1:43827/callback` as the
/// app's redirect URI (Spotify takes loopback addresses over plain http).
pub const REDIRECT_PORT: u16 = 43827;

/// What Pitwall asks Spotify for: to read and drive playback, and to list your playlists.
pub const SCOPES: &[&str] = &[
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-currently-playing",
    "playlist-read-private",
    "playlist-modify-private",
];

/// The keychain service everything is kept under.
pub const SERVICE: &str = "pitwall.spotify";
const REFRESH: &str = "refresh-token";
const CLIENT: &str = "client-id";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MusicError {
    #[error("add your Spotify app's Client ID first")]
    NoClientId,
    #[error("a Client ID is the 32 letters and digits on your Spotify app's page")]
    BadClientId,
    #[error("not connected to Spotify")]
    NotConnected,
    #[error("controlling playback needs Spotify Premium; what is playing still shows")]
    Premium,
    #[error("no Spotify device is active: start Spotify on your computer or phone, or pick a device")]
    NoDevice,
    #[error("Spotify asks to wait {0} s")]
    RateLimited(u64),
    #[error("Spotify refused: {0}")]
    Refused(String),
    #[error("the sign-in did not finish in time; try again")]
    Timeout,
    #[error("port {0} is in use, so Spotify cannot return here: close what uses it and try again")]
    PortInUse(u16),
    #[error("the OS keychain: {0}")]
    Keychain(String),
    #[error("{0}")]
    Http(String),
}

pub type Result<T> = std::result::Result<T, MusicError>;

/// Where Spotify is: its accounts service, its Web API, and the port the sign-in returns to.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub accounts: String,
    pub api: String,
    pub redirect_port: u16,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            accounts: "https://accounts.spotify.com".into(),
            api: "https://api.spotify.com/v1".into(),
            redirect_port: REDIRECT_PORT,
        }
    }
}

impl Endpoints {
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.redirect_port)
    }
}

/// A track (or a podcast episode) as it shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub name: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    /// The smallest cover image of at least 64 pixels.
    pub art: Option<String>,
    pub uri: Option<String>,
    /// Its page on open.spotify.com.
    pub url: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: Option<String>,
    pub name: String,
    /// `Computer`, `Smartphone`, `Speaker`…
    pub kind: String,
    pub active: bool,
    pub volume: Option<u8>,
    /// Spotify refuses to change its volume (some phones).
    pub fixed_volume: bool,
}

/// What is playing, where.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Player {
    pub playing: bool,
    pub progress_ms: u64,
    pub track: Option<Track>,
    pub device: Option<Device>,
    pub shuffle: bool,
    /// `off`, `context` or `track`.
    pub repeat: String,
    /// The playlist or album it plays from.
    pub context: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub uri: String,
    pub tracks: u64,
    pub image: Option<String>,
    pub owner: Option<String>,
}

/// An album, as a search finds it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub name: String,
    pub artists: Vec<String>,
    pub uri: String,
    pub image: Option<String>,
    pub year: Option<String>,
}

/// What a Spotify search found.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub playlists: Vec<Playlist>,
}

/// Where things stand: whether a Client ID is set and an account connected.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub client_id: Option<String>,
    pub connected: bool,
    /// The Spotify account's display name, once read.
    pub user: Option<String>,
    /// What to register as the Spotify app's redirect URI.
    pub redirect_uri: String,
}

/// Something to do with playback.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "action")]
pub enum Control {
    Play,
    Pause,
    Next,
    Previous,
    Volume {
        percent: u8,
    },
    Shuffle {
        on: bool,
    },
    /// `off`, `context` or `track`.
    Repeat {
        mode: String,
    },
    Seek {
        ms: u64,
    },
    /// Moves playback to a device (and keeps it playing).
    Transfer {
        device: String,
    },
    /// Plays a playlist, album or artist (`spotify:playlist:…`), on a device if given.
    PlayContext {
        uri: String,
        device: Option<String>,
    },
    /// Plays these tracks (`spotify:track:…`), the first now and the rest after, on a device if
    /// given.
    PlayTracks {
        uris: Vec<String>,
        device: Option<String>,
    },
}

/// Spotify, for one person on this computer.
pub struct Spotify {
    http: reqwest::Client,
    endpoints: Endpoints,
    secrets: Arc<dyn SecretStore>,
    access: Mutex<Option<(String, Instant)>>,
    user: Mutex<Option<String>>,
}

/// A Client ID as Spotify writes it: 32 hexadecimal characters.
pub fn valid_client_id(id: &str) -> bool {
    id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())
}

fn random(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).expect("the OS gives random bytes");
    b
}

/// A PKCE verifier (86 characters from 64 random bytes) and its S256 challenge.
pub fn pkce() -> (String, String) {
    let verifier = URL_SAFE_NO_PAD.encode(random(64));
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// The page the browser shows after Spotify returns.
fn page(title: &str, body: &str) -> String {
    let html = format!(
        "<!doctype html><meta charset=utf-8><title>{title}</title><body style=\"font:16px system-ui;padding:3rem;background:#07111F;color:#E9EEF4\"><h1 style=\"font-size:1.4rem\">{title}</h1><p>{body}</p></body>"
    );
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    )
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

/// The smallest image of at least 64 pixels (Spotify lists them largest first).
fn image(images: Option<&Value>) -> Option<String> {
    let list = images?.as_array()?;
    list.iter()
        .rev()
        .find(|i| i.get("width").and_then(Value::as_u64).is_none_or(|w| w >= 64))
        .or_else(|| list.first())
        .and_then(|i| str_of(i, "url"))
}

pub fn parse_device(v: &Value) -> Device {
    Device {
        id: str_of(v, "id"),
        name: str_of(v, "name").unwrap_or_else(|| "A device".into()),
        kind: str_of(v, "type").unwrap_or_default(),
        active: v.get("is_active").and_then(Value::as_bool).unwrap_or(false),
        volume: v
            .get("volume_percent")
            .and_then(Value::as_u64)
            .map(|x| x.min(100) as u8),
        fixed_volume: v
            .get("supports_volume")
            .and_then(Value::as_bool)
            .is_some_and(|s| !s),
    }
}

pub fn parse_track(v: &Value) -> Option<Track> {
    let name = str_of(v, "name")?;
    let episode = v.get("type").and_then(Value::as_str) == Some("episode");
    let artists = if episode {
        v.get("show")
            .and_then(|s| str_of(s, "name"))
            .into_iter()
            .collect()
    } else {
        v.get("artists")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| str_of(x, "name")).collect())
            .unwrap_or_default()
    };
    let holder = if episode { v.get("show") } else { v.get("album") };
    Some(Track {
        name,
        artists,
        album: holder.and_then(|h| str_of(h, "name")),
        art: image(holder.and_then(|h| h.get("images")).or_else(|| v.get("images"))),
        uri: str_of(v, "uri"),
        url: v.get("external_urls").and_then(|u| str_of(u, "spotify")),
        duration_ms: v.get("duration_ms").and_then(Value::as_u64).unwrap_or(0),
    })
}

pub fn parse_player(v: &Value) -> Player {
    Player {
        playing: v.get("is_playing").and_then(Value::as_bool).unwrap_or(false),
        progress_ms: v.get("progress_ms").and_then(Value::as_u64).unwrap_or(0),
        track: v.get("item").and_then(parse_track),
        device: v.get("device").map(parse_device),
        shuffle: v.get("shuffle_state").and_then(Value::as_bool).unwrap_or(false),
        repeat: str_of(v, "repeat_state").unwrap_or_else(|| "off".into()),
        context: v.get("context").and_then(|c| str_of(c, "uri")),
    }
}

pub fn parse_album(v: &Value) -> Option<Album> {
    Some(Album {
        name: str_of(v, "name")?,
        artists: v
            .get("artists")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| str_of(x, "name")).collect())
            .unwrap_or_default(),
        uri: str_of(v, "uri")?,
        image: image(v.get("images")),
        year: str_of(v, "release_date").map(|d| d.chars().take(4).collect()),
    })
}

/// A search answer; Spotify leaves `null` holes in its lists, which are skipped.
pub fn parse_search(v: &Value) -> SearchResults {
    let items = |k: &str| {
        v.get(k)
            .and_then(|x| x.get("items"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    SearchResults {
        tracks: items("tracks").iter().filter_map(parse_track).collect(),
        albums: items("albums").iter().filter_map(parse_album).collect(),
        playlists: items("playlists").iter().filter_map(parse_playlist).collect(),
    }
}

pub fn parse_playlist(v: &Value) -> Option<Playlist> {
    Some(Playlist {
        id: str_of(v, "id")?,
        name: str_of(v, "name").unwrap_or_default(),
        uri: str_of(v, "uri")?,
        tracks: v
            .get("tracks")
            .and_then(|t| t.get("total"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        image: image(v.get("images")),
        owner: v.get("owner").and_then(|o| str_of(o, "display_name")),
    })
}

impl Spotify {
    pub fn new(secrets: Arc<dyn SecretStore>, endpoints: Endpoints) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .unwrap_or_default(),
            endpoints,
            secrets,
            access: Mutex::new(None),
            user: Mutex::new(None),
        }
    }

    fn keychain<T>(r: std::result::Result<T, pw_session::secrets::StoreError>) -> Result<T> {
        r.map_err(|e| MusicError::Keychain(e.0))
    }

    pub fn client_id(&self) -> Option<String> {
        self.secrets.get(SERVICE, CLIENT).ok().flatten()
    }

    /// Sets (or, with `None`, removes) the Spotify app's Client ID. Another app's sign-in does
    /// not carry over, so a new Client ID disconnects.
    pub fn set_client_id(&self, id: Option<&str>) -> Result<()> {
        match id.map(str::trim).filter(|s| !s.is_empty()) {
            None => {
                self.disconnect()?;
                Self::keychain(self.secrets.delete(SERVICE, CLIENT))
            }
            Some(id) => {
                if !valid_client_id(id) {
                    return Err(MusicError::BadClientId);
                }
                if self.client_id().as_deref() != Some(id) {
                    self.disconnect()?;
                }
                Self::keychain(self.secrets.set(SERVICE, CLIENT, id))
            }
        }
    }

    pub fn connected(&self) -> bool {
        self.secrets.get(SERVICE, REFRESH).ok().flatten().is_some()
    }

    pub fn status(&self) -> Status {
        Status {
            client_id: self.client_id(),
            connected: self.connected(),
            user: self
                .user
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            redirect_uri: self.endpoints.redirect_uri(),
        }
    }

    /// Spotify's consent page for this Client ID, PKCE challenge and state.
    pub fn authorize_url(&self, client_id: &str, challenge: &str, state: &str) -> String {
        let mut u = url::Url::parse(&format!("{}/authorize", self.endpoints.accounts)).expect("a URL");
        u.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &self.endpoints.redirect_uri())
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", challenge)
            .append_pair("state", state)
            .append_pair("scope", &SCOPES.join(" "));
        u.to_string()
    }

    /// Signs in: listens on the loopback port, opens Spotify's consent page with `open`, waits up
    /// to `wait` for Spotify to return, trades the code for tokens and keeps the refresh token in
    /// the keychain. The account's display name.
    pub async fn connect(
        &self,
        open: impl FnOnce(&str) -> std::result::Result<(), String>,
        wait: Duration,
    ) -> Result<String> {
        let client_id = self.client_id().ok_or(MusicError::NoClientId)?;
        let port = self.endpoints.redirect_port;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .map_err(|_| MusicError::PortInUse(port))?;
        let (verifier, challenge) = pkce();
        let state: String = random(16).iter().map(|b| format!("{b:02x}")).collect();
        open(&self.authorize_url(&client_id, &challenge, &state)).map_err(MusicError::Http)?;
        let code = tokio::time::timeout(wait, async {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    continue;
                };
                let mut buf = vec![0u8; 8192];
                let mut n = 0;
                while n < buf.len() {
                    match sock.read(&mut buf[n..]).await {
                        Ok(0) | Err(_) => break,
                        Ok(k) => {
                            n += k;
                            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let target = head
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let Ok(u) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
                    continue;
                };
                if u.path() != "/callback" {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                    continue;
                }
                let q: std::collections::HashMap<String, String> = u.query_pairs().into_owned().collect();
                if q.get("state") != Some(&state) {
                    let _ = sock
                        .write_all(
                            page(
                                "Not this sign-in",
                                "This answer is for another sign-in. Start it again from Pitwall.",
                            )
                            .as_bytes(),
                        )
                        .await;
                    continue;
                }
                if let Some(e) = q.get("error") {
                    let _ = sock
                        .write_all(
                            page(
                                "Spotify did not connect",
                                &format!("Spotify said: {e}. You can close this tab."),
                            )
                            .as_bytes(),
                        )
                        .await;
                    return Err(MusicError::Refused(e.clone()));
                }
                let Some(code) = q.get("code").cloned() else {
                    continue;
                };
                let _ = sock
                    .write_all(
                        page(
                            "Pitwall is connected to Spotify",
                            "You can close this tab and go back to Pitwall.",
                        )
                        .as_bytes(),
                    )
                    .await;
                return Ok(code);
            }
        })
        .await
        .map_err(|_| MusicError::Timeout)??;
        let redirect = self.endpoints.redirect_uri();
        let tokens = self
            .token_request(&[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &redirect),
                ("client_id", &client_id),
                ("code_verifier", &verifier),
            ])
            .await?;
        self.keep(&tokens)?;
        let me = self
            .call(reqwest::Method::GET, "/me", None)
            .await?
            .unwrap_or_default();
        let name = str_of(&me, "display_name")
            .or_else(|| str_of(&me, "id"))
            .unwrap_or_else(|| "your account".into());
        *self
            .user
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(name.clone());
        Ok(name)
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<Value> {
        let r = self
            .http
            .post(format!("{}/api/token", self.endpoints.accounts))
            .form(form)
            .send()
            .await
            .map_err(|e| MusicError::Http(format!("Spotify could not be reached: {e}")))?;
        let status = r.status();
        let body: Value = r.json().await.unwrap_or_default();
        if !status.is_success() {
            let e = str_of(&body, "error").unwrap_or_default();
            let d = str_of(&body, "error_description").unwrap_or_default();
            return Err(if e == "invalid_grant" {
                MusicError::NotConnected
            } else {
                MusicError::Refused(format!("{e} {d}").trim().to_string())
            });
        }
        Ok(body)
    }

    /// Keeps a token answer: the access token in memory, a refresh token (when Spotify sends a
    /// new one) in the keychain.
    fn keep(&self, tokens: &Value) -> Result<String> {
        let access = str_of(tokens, "access_token")
            .ok_or_else(|| MusicError::Http("Spotify sent no access token".into()))?;
        let life = tokens.get("expires_in").and_then(Value::as_u64).unwrap_or(3600);
        *self
            .access
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((
            access.clone(),
            Instant::now() + Duration::from_secs(life.saturating_sub(60)),
        ));
        if let Some(r) = str_of(tokens, "refresh_token") {
            Self::keychain(self.secrets.set(SERVICE, REFRESH, &r))?;
        }
        Ok(access)
    }

    /// A valid access token: the one in memory, else a fresh one from the refresh token.
    async fn token(&self) -> Result<String> {
        if let Some((t, until)) = self
            .access
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            && Instant::now() < until
        {
            return Ok(t);
        }
        let refresh = self
            .secrets
            .get(SERVICE, REFRESH)
            .ok()
            .flatten()
            .ok_or(MusicError::NotConnected)?;
        let client_id = self.client_id().ok_or(MusicError::NoClientId)?;
        match self
            .token_request(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh),
                ("client_id", &client_id),
            ])
            .await
        {
            Ok(t) => self.keep(&t),
            Err(MusicError::NotConnected) => {
                // Revoked or expired for good: sign in again.
                let _ = self.secrets.delete(SERVICE, REFRESH);
                Err(MusicError::NotConnected)
            }
            Err(e) => Err(e),
        }
    }

    /// One Web API call; `None` for an answer without a body (204, 202).
    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Option<Value>> {
        for attempt in 0..2 {
            let token = self.token().await?;
            let mut req = self
                .http
                .request(method.clone(), format!("{}{path}", self.endpoints.api))
                .bearer_auth(&token);
            req = match &body {
                Some(b) => req.json(b),
                None if method != reqwest::Method::GET => req.header("Content-Length", "0"),
                None => req,
            };
            let r = req
                .send()
                .await
                .map_err(|e| MusicError::Http(format!("Spotify could not be reached: {e}")))?;
            let status = r.status().as_u16();
            let retry = r
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(1);
            let text = r.text().await.unwrap_or_default();
            let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let reason = json
                .get("error")
                .and_then(|e| str_of(e, "reason"))
                .unwrap_or_default();
            let message = json
                .get("error")
                .and_then(|e| str_of(e, "message"))
                .unwrap_or_else(|| text.chars().take(200).collect());
            match status {
                200..=299 => return Ok((!text.trim().is_empty() && !json.is_null()).then_some(json)),
                401 if attempt == 0 => {
                    // The access token went stale early: refresh once and try again.
                    *self
                        .access
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                    continue;
                }
                401 => return Err(MusicError::NotConnected),
                403 if reason == "PREMIUM_REQUIRED" || message.to_ascii_lowercase().contains("premium") => {
                    return Err(MusicError::Premium);
                }
                404 if reason == "NO_ACTIVE_DEVICE" || message.to_ascii_lowercase().contains("device") => {
                    return Err(MusicError::NoDevice);
                }
                429 => return Err(MusicError::RateLimited(retry)),
                _ => {
                    return Err(MusicError::Refused(
                        format!("{status} {message}").trim().to_string(),
                    ));
                }
            }
        }
        Err(MusicError::NotConnected)
    }

    /// What plays now, where; `None` when nothing plays on any device.
    pub async fn player(&self) -> Result<Option<Player>> {
        Ok(self
            .call(reqwest::Method::GET, "/me/player?additional_types=episode", None)
            .await?
            .map(|v| parse_player(&v)))
    }

    pub async fn devices(&self) -> Result<Vec<Device>> {
        let v = self
            .call(reqwest::Method::GET, "/me/player/devices", None)
            .await?
            .unwrap_or_default();
        Ok(v.get("devices")
            .and_then(Value::as_array)
            .map(|d| d.iter().map(parse_device).collect())
            .unwrap_or_default())
    }

    /// Your playlists (the first 50).
    pub async fn playlists(&self) -> Result<Vec<Playlist>> {
        let me = self.call(reqwest::Method::GET, "/me", None).await?.unwrap_or_default();
        let owner = str_of(&me, "id").ok_or_else(|| MusicError::Refused("Spotify did not return the connected account ID".into()))?;
        let v = self
            .call(reqwest::Method::GET, "/me/playlists?limit=50", None)
            .await?
            .unwrap_or_default();
        Ok(v.get("items")
            .and_then(Value::as_array)
            .map(|d| d.iter().filter(|p| p.get("owner").and_then(|o| str_of(o, "id")).as_deref() == Some(owner.as_str())).filter_map(parse_playlist).collect())
            .unwrap_or_default())
    }

    pub async fn create_private_playlist(&self, name: &str) -> Result<Playlist> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(MusicError::Refused("Enter a playlist name of 1–100 characters".into()));
        }
        let v = self.call(reqwest::Method::POST, "/me/playlists", Some(serde_json::json!({
            "name": name, "public": false, "collaborative": false
        }))).await?.unwrap_or_default();
        parse_playlist(&v).ok_or_else(|| MusicError::Refused("Spotify did not return the new playlist".into()))
    }

    pub async fn add_to_private_playlist(&self, id: &str, uri: &str) -> Result<()> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric())
            || !uri.strip_prefix("spotify:track:").is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return Err(MusicError::Refused("Choose a Spotify playlist and track".into()));
        }
        let me = self.call(reqwest::Method::GET, "/me", None).await?.unwrap_or_default();
        let path = format!("/playlists/{id}");
        let playlist = self.call(reqwest::Method::GET, &path, None).await?.unwrap_or_default();
        let owner = playlist.get("owner").and_then(|o| str_of(o, "id"));
        if owner.is_none() || owner != str_of(&me, "id") || playlist.get("public").and_then(Value::as_bool) != Some(false) {
            return Err(MusicError::Refused("Only a private playlist owned by the connected Spotify account can be edited".into()));
        }
        self.call(reqwest::Method::POST, &format!("{path}/items"), Some(serde_json::json!({"uris": [uri]}))).await?;
        Ok(())
    }

    /// Tracks, albums and playlists matching words (ten of each).
    pub async fn search(&self, query: &str) -> Result<SearchResults> {
        let words = query.trim();
        if words.is_empty() {
            return Ok(SearchResults::default());
        }
        let q: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
        let v = self
            .call(
                reqwest::Method::GET,
                &format!("/search?q={q}&type=track,album,playlist&limit=10"),
                None,
            )
            .await?
            .unwrap_or_default();
        Ok(parse_search(&v))
    }

    pub async fn control(&self, c: &Control) -> Result<()> {
        use reqwest::Method as M;
        let q = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
        let (method, path, body) = match c {
            Control::Play => (M::PUT, "/me/player/play".to_string(), None),
            Control::Pause => (M::PUT, "/me/player/pause".to_string(), None),
            Control::Next => (M::POST, "/me/player/next".to_string(), None),
            Control::Previous => (M::POST, "/me/player/previous".to_string(), None),
            Control::Volume { percent } => (
                M::PUT,
                format!("/me/player/volume?volume_percent={}", (*percent).min(100)),
                None,
            ),
            Control::Shuffle { on } => (M::PUT, format!("/me/player/shuffle?state={on}"), None),
            Control::Repeat { mode } => {
                let m = match mode.as_str() {
                    "track" | "context" => mode.as_str(),
                    _ => "off",
                };
                (M::PUT, format!("/me/player/repeat?state={m}"), None)
            }
            Control::Seek { ms } => (M::PUT, format!("/me/player/seek?position_ms={ms}"), None),
            Control::Transfer { device } => (
                M::PUT,
                "/me/player".to_string(),
                Some(json!({"device_ids": [device], "play": true})),
            ),
            Control::PlayContext { uri, device } => (
                M::PUT,
                match device {
                    Some(d) => format!("/me/player/play?device_id={}", q(d)),
                    None => "/me/player/play".to_string(),
                },
                Some(json!({"context_uri": uri})),
            ),
            Control::PlayTracks { uris, device } => (
                M::PUT,
                match device {
                    Some(d) => format!("/me/player/play?device_id={}", q(d)),
                    None => "/me/player/play".to_string(),
                },
                Some(json!({"uris": uris.iter().take(50).collect::<Vec<_>>()})),
            ),
        };
        self.call(method, &path, body).await.map(|_| ())
    }

    /// Forgets the sign-in (the Client ID stays).
    pub fn disconnect(&self) -> Result<()> {
        *self
            .access
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self
            .user
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        Self::keychain(self.secrets.delete(SERVICE, REFRESH))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pkce_pair_is_what_spotify_asks_for() {
        let (v, c) = pkce();
        assert!((43..=128).contains(&v.len()), "{}", v.len());
        assert!(
            v.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        );
        assert_eq!(c, URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())));
        assert_ne!(pkce().0, v, "random each time");
        assert!(valid_client_id("0123456789abcdef0123456789ABCDEF"));
        assert!(!valid_client_id("not-an-id"));
    }

    #[test]
    fn a_search_answer_skips_spotifys_holes() {
        let v = json!({
            "tracks": {"items": [{"type": "track", "name": "T", "uri": "spotify:track:1", "artists": [{"name": "A"}], "album": {"name": "Al"}}]},
            "albums": {"items": [{"name": "Al", "uri": "spotify:album:2", "release_date": "2019-04-01", "artists": [{"name": "A"}]}]},
            "playlists": {"items": [null, {"id": "p", "name": "Focus", "uri": "spotify:playlist:p", "tracks": {"total": 40}}]}
        });
        let r = parse_search(&v);
        assert_eq!((r.tracks.len(), r.albums.len(), r.playlists.len()), (1, 1, 1));
        assert_eq!(r.albums[0].year.as_deref(), Some("2019"));
        assert_eq!(r.playlists[0].tracks, 40);
    }

    #[test]
    fn a_player_answer_reads_as_it_shows() {
        let v = json!({
            "is_playing": true, "progress_ms": 61000, "shuffle_state": true, "repeat_state": "context",
            "context": {"uri": "spotify:playlist:abc"},
            "device": {"id": "d1", "name": "Laptop", "type": "Computer", "is_active": true, "volume_percent": 55, "supports_volume": true},
            "item": {"type": "track", "name": "Focus", "uri": "spotify:track:1", "duration_ms": 200000,
                     "external_urls": {"spotify": "https://open.spotify.com/track/1"},
                     "artists": [{"name": "A"}, {"name": "B"}],
                     "album": {"name": "Deep Work", "images": [{"url": "big", "width": 640}, {"url": "mid", "width": 300}, {"url": "small", "width": 64}]}}
        });
        let p = parse_player(&v);
        assert!(p.playing && p.shuffle);
        assert_eq!(p.repeat, "context");
        let t = p.track.unwrap();
        assert_eq!(
            (t.name.as_str(), t.artists.join(", ").as_str()),
            ("Focus", "A, B")
        );
        assert_eq!(t.art.as_deref(), Some("small"));
        assert_eq!(p.device.unwrap().volume, Some(55));
        let ep = parse_track(&json!({"type": "episode", "name": "Ep", "show": {"name": "Show", "images": [{"url": "s", "width": 300}]}})).unwrap();
        assert_eq!((ep.artists[0].as_str(), ep.art.as_deref()), ("Show", Some("s")));
    }
}
