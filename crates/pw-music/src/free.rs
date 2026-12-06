//! Music that plays inside Pitwall, whatever else plays on the computer: internet radio from the
//! Radio Browser directory and full tracks from Audius. Neither needs an account or a key. Pitwall
//! asks them what there is; the window plays the streams itself.
//!
//! Only `https` streams a desktop web view can play are offered (MP3, AAC, Ogg/Opus; no HLS
//! playlists), so a station that shows also plays.

use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{MusicError, Result};

/// The name Pitwall gives these services (Audius asks every app for one).
pub const APP_NAME: &str = "pitwall";

/// Codecs a web view plays from a plain `<audio>` element.
const PLAYABLE: &[&str] = &["MP3", "AAC", "AAC+", "OGG", "OPUS"];

/// Where the directories are. The defaults find a live server themselves.
#[derive(Debug, Clone)]
pub struct FreeEndpoints {
    /// Radio Browser's list of servers; `None` uses `radio` as it is.
    pub radio_servers: Option<String>,
    /// The server used when the list cannot be read (or the only one, in tests).
    pub radio: String,
    /// Audius' discovery address: it answers with the API hosts to use.
    pub audius: String,
    /// Use `audius` as the API host itself instead of asking it for hosts.
    pub audius_direct: bool,
}

impl Default for FreeEndpoints {
    fn default() -> Self {
        Self {
            radio_servers: Some("https://all.api.radio-browser.info/json/servers".into()),
            radio: "https://de1.api.radio-browser.info".into(),
            audius: "https://api.audius.co".into(),
            audius_direct: false,
        }
    }
}

/// An internet radio station.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    pub id: String,
    pub name: String,
    /// The stream itself.
    pub url: String,
    pub homepage: Option<String>,
    pub favicon: Option<String>,
    pub tags: Vec<String>,
    pub country: Option<String>,
    pub codec: String,
    pub bitrate: u32,
    /// How often people started it recently (Radio Browser's click count).
    pub listeners: u64,
}

/// A track on Audius.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub art: Option<String>,
    pub duration_s: u32,
    pub genre: Option<String>,
    pub mood: Option<String>,
    pub plays: u64,
    /// The audio (redirects to the file).
    pub stream_url: String,
    /// Its page on audius.co.
    pub page_url: Option<String>,
}

/// What to look for among stations: a name, a tag (`jazz`, `lofi`, `classical`…), or neither for
/// the most played.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationQuery {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// What to look for among tracks: words, or neither for what trends (in a genre, if given).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackQuery {
    #[serde(default)]
    pub query: Option<String>,
    /// An Audius genre: `Lo-Fi`, `Ambient`, `Electronic`, `Jazz`, `Classical`, `Hip-Hop/Rap`…
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

pub struct FreeMusic {
    http: reqwest::Client,
    endpoints: FreeEndpoints,
    radio_host: Mutex<Option<String>>,
    audius_host: Mutex<Option<String>>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_string)
}

fn q(x: &str) -> String {
    url::form_urlencoded::byte_serialize(x.trim().as_bytes()).collect()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A station as Radio Browser lists it, if a web view can play it.
pub fn parse_station(v: &Value) -> Option<Station> {
    let url = s(v, "url_resolved").or_else(|| s(v, "url"))?;
    let codec = s(v, "codec").unwrap_or_default().to_ascii_uppercase();
    let hls = v.get("hls").and_then(Value::as_u64).unwrap_or(0) == 1;
    if !url.starts_with("https://") || hls || !PLAYABLE.contains(&codec.as_str()) {
        return None;
    }
    if v.get("lastcheckok").and_then(Value::as_u64) == Some(0) {
        return None;
    }
    Some(Station {
        id: s(v, "stationuuid")?,
        name: s(v, "name")?,
        url,
        homepage: s(v, "homepage"),
        favicon: s(v, "favicon").filter(|f| f.starts_with("https://")),
        tags: s(v, "tags")
            .map(|t| {
                t.split(',')
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .take(6)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        country: s(v, "country"),
        codec,
        bitrate: v
            .get("bitrate")
            .and_then(Value::as_u64)
            .map_or(0, |b| u32::try_from(b).unwrap_or(0)),
        listeners: v.get("clickcount").and_then(Value::as_u64).unwrap_or(0),
    })
}

/// A track as Audius lists it, if it can be streamed.
pub fn parse_track(v: &Value, host: &str) -> Option<FreeTrack> {
    if v.get("is_streamable").and_then(Value::as_bool) == Some(false)
        || v.get("is_delete").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let id = s(v, "id")?;
    let art = v
        .get("artwork")
        .and_then(|a| s(a, "480x480").or_else(|| s(a, "150x150")));
    Some(FreeTrack {
        stream_url: format!("{host}/v1/tracks/{id}/stream?app_name={APP_NAME}"),
        id,
        title: s(v, "title")?,
        artist: v
            .get("user")
            .and_then(|u| s(u, "name").or_else(|| s(u, "handle")))
            .unwrap_or_else(|| "Unknown artist".into()),
        art,
        duration_s: v
            .get("duration")
            .and_then(Value::as_u64)
            .map_or(0, |d| u32::try_from(d).unwrap_or(0)),
        genre: s(v, "genre"),
        mood: s(v, "mood"),
        plays: v.get("play_count").and_then(Value::as_u64).unwrap_or(0),
        page_url: s(v, "permalink").map(|p| format!("https://audius.co{p}")),
    })
}

impl FreeMusic {
    pub fn new(endpoints: FreeEndpoints) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .user_agent(concat!("Pitwall/", env!("CARGO_PKG_VERSION")))
                .build()
                .unwrap_or_default(),
            endpoints,
            radio_host: Mutex::new(None),
            audius_host: Mutex::new(None),
        }
    }

    async fn json(&self, url: &str) -> Result<Value> {
        let r = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| MusicError::Http(format!("the music directory could not be reached: {e}")))?;
        let status = r.status();
        if !status.is_success() {
            return Err(MusicError::Refused(format!(
                "the music directory answered {status}"
            )));
        }
        r.json()
            .await
            .map_err(|e| MusicError::Http(format!("the music directory sent something unreadable: {e}")))
    }

    /// A Radio Browser server: one from its list (they share the load), else the fallback.
    async fn radio(&self) -> String {
        if let Some(h) = lock(&self.radio_host).clone() {
            return h;
        }
        let mut host = self.endpoints.radio.clone();
        if let Some(list) = &self.endpoints.radio_servers
            && let Ok(v) = self.json(list).await
        {
            let mut names: Vec<String> = v
                .as_array()
                .map(|a| a.iter().filter_map(|x| s(x, "name")).collect())
                .unwrap_or_default();
            names.sort();
            names.dedup();
            if !names.is_empty() {
                let pick = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_nanos() as usize)
                    % names.len();
                host = format!("https://{}", names[pick]);
            }
        }
        *lock(&self.radio_host) = Some(host.clone());
        host
    }

    /// An Audius API host, as its discovery address names them.
    async fn audius(&self) -> Result<String> {
        if self.endpoints.audius_direct {
            return Ok(self.endpoints.audius.trim_end_matches('/').to_string());
        }
        if let Some(h) = lock(&self.audius_host).clone() {
            return Ok(h);
        }
        let v = self.json(&self.endpoints.audius).await?;
        let host = v
            .get("data")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find_map(Value::as_str))
            .map(|h| h.trim_end_matches('/').to_string())
            .ok_or_else(|| MusicError::Http("Audius named no server to use".into()))?;
        *lock(&self.audius_host) = Some(host.clone());
        Ok(host)
    }

    /// Stations by name or tag, else the most played; only ones a web view plays.
    pub async fn stations(&self, query: &StationQuery) -> Result<Vec<Station>> {
        let limit = query.limit.unwrap_or(30).clamp(1, 100);
        let host = self.radio().await;
        // Ask for more than shown: some are dropped as unplayable here.
        let mut url = format!(
            "{host}/json/stations/search?limit={}&hidebroken=true&is_https=true&order=clickcount&reverse=true",
            limit * 3
        );
        if let Some(n) = query.name.as_deref().filter(|n| !n.trim().is_empty()) {
            url.push_str(&format!("&name={}", q(n)));
        }
        if let Some(t) = query.tag.as_deref().filter(|t| !t.trim().is_empty()) {
            url.push_str(&format!("&tag={}", q(&t.to_lowercase())));
        }
        let v = match self.json(&url).await {
            Ok(v) => v,
            Err(e) => {
                // That server may be down: the next search picks again.
                *lock(&self.radio_host) = None;
                return Err(e);
            }
        };
        let mut seen = std::collections::HashSet::new();
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(parse_station)
                    .filter(|st| seen.insert(st.url.clone()) && seen.insert(st.name.to_lowercase()))
                    .take(limit as usize)
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Tells Radio Browser a station was started (it ranks stations by this). Best effort.
    pub async fn station_played(&self, id: &str) {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return;
        }
        let host = self.radio().await;
        let _ = self.json(&format!("{host}/json/url/{id}")).await;
    }

    /// Tracks matching words, else what trends this week (in a genre, if given).
    pub async fn tracks(&self, query: &TrackQuery) -> Result<Vec<FreeTrack>> {
        let limit = query.limit.unwrap_or(30).clamp(1, 100);
        let host = self.audius().await?;
        let words = query.query.as_deref().filter(|x| !x.trim().is_empty());
        let genre = query.genre.as_deref().filter(|g| !g.trim().is_empty());
        let url = match words {
            Some(words) => format!(
                "{host}/v1/tracks/search?query={}&limit={}&app_name={APP_NAME}",
                q(words),
                limit * 2
            ),
            None => {
                let mut u = format!("{host}/v1/tracks/trending?time=week&app_name={APP_NAME}");
                if let Some(g) = genre {
                    u.push_str(&format!("&genre={}", q(g)));
                }
                u
            }
        };
        let v = match self.json(&url).await {
            Ok(v) => v,
            Err(e) => {
                *lock(&self.audius_host) = None;
                return Err(e);
            }
        };
        Ok(v.get("data")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| parse_track(t, &host))
                    // Trending in a genre: Audius filters, and this makes sure.
                    .filter(|t| words.is_some() || genre.is_none() || t.genre.as_deref() == genre)
                    .take(limit as usize)
                    .collect()
            })
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    #[test]
    fn only_stations_a_web_view_plays_are_offered() {
        let ok = json!({"stationuuid": "a-1", "name": " Jazz FM ", "url": "http://x", "url_resolved": "https://s/jazz.mp3",
            "codec": "MP3", "hls": 0, "bitrate": 128, "clickcount": 40, "tags": "jazz, smooth jazz,,", "favicon": "http://insecure/icon.png", "lastcheckok": 1});
        let st = parse_station(&ok).unwrap();
        assert_eq!(
            (st.name.as_str(), st.url.as_str(), st.bitrate),
            ("Jazz FM", "https://s/jazz.mp3", 128)
        );
        assert_eq!(st.tags, vec!["jazz", "smooth jazz"]);
        assert_eq!(st.favicon, None, "insecure icons are dropped");
        let mut hls = ok.clone();
        hls["hls"] = json!(1);
        assert!(parse_station(&hls).is_none());
        let mut plain = ok.clone();
        plain["url_resolved"] = json!("http://s/jazz.mp3");
        assert!(parse_station(&plain).is_none(), "http is not offered");
        let mut odd = ok.clone();
        odd["codec"] = json!("UNKNOWN");
        assert!(parse_station(&odd).is_none());
        let mut down = ok;
        down["lastcheckok"] = json!(0);
        assert!(parse_station(&down).is_none());
    }

    #[test]
    fn audius_tracks_read_with_their_stream() {
        let t = json!({"id": "Ab1", "title": "Night Drive", "duration": 201, "genre": "Lo-Fi", "play_count": 9,
            "permalink": "/dj/night-drive", "user": {"name": "DJ"}, "artwork": {"150x150": "https://a/150.jpg", "480x480": "https://a/480.jpg"}});
        let f = parse_track(&t, "https://api.audius.co").unwrap();
        assert_eq!(
            f.stream_url,
            "https://api.audius.co/v1/tracks/Ab1/stream?app_name=pitwall"
        );
        assert_eq!(
            (f.artist.as_str(), f.duration_s, f.art.as_deref()),
            ("DJ", 201, Some("https://a/480.jpg"))
        );
        assert_eq!(f.page_url.as_deref(), Some("https://audius.co/dj/night-drive"));
        let mut gated = t;
        gated["is_streamable"] = json!(false);
        assert!(parse_track(&gated, "h").is_none());
    }
}
