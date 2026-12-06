#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Radio stations and Audius tracks against a stand-in for both directories.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use pw_music::free::{FreeEndpoints, FreeMusic, StationQuery, TrackQuery};
use serde_json::{Value, json};

type S = Arc<Mutex<Vec<String>>>;

fn station(id: &str, name: &str, url: &str, codec: &str, hls: u8) -> Value {
    json!({"stationuuid": id, "name": name, "url_resolved": url, "codec": codec, "hls": hls,
           "bitrate": 128, "clickcount": 10, "tags": "lofi,chill", "lastcheckok": 1})
}

async fn stations(State(s): State<S>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    s.lock().unwrap().push(format!(
        "stations name={} tag={} https={}",
        q.get("name").map_or("", String::as_str),
        q.get("tag").map_or("", String::as_str),
        q.get("is_https").map_or("", String::as_str)
    ));
    Json(json!([
        station("a", "Lofi One", "https://s/1.mp3", "MP3", 0),
        station("b", "Lofi One", "https://s/1b.mp3", "MP3", 0),
        station("c", "Playlist", "https://s/2.m3u8", "AAC", 1),
        station("d", "Insecure", "http://s/3.mp3", "MP3", 0),
        station("e", "Chill Two", "https://s/4.aac", "AAC+", 0),
    ]))
}

async fn clicked(State(s): State<S>, Path(id): Path<String>) -> Json<Value> {
    s.lock().unwrap().push(format!("clicked {id}"));
    Json(json!({"ok": true}))
}

fn track(id: &str, genre: &str, streamable: bool) -> Value {
    json!({"id": id, "title": format!("Track {id}"), "duration": 120, "genre": genre, "is_streamable": streamable,
           "play_count": 5, "user": {"name": "Artist"}, "permalink": format!("/artist/{id}")})
}

async fn search(State(s): State<S>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    s.lock()
        .unwrap()
        .push(format!("search {} app={}", q["query"], q["app_name"]));
    Json(
        json!({"data": [track("t1", "Lo-Fi", true), track("t2", "Jazz", false), track("t3", "Ambient", true)]}),
    )
}

async fn trending(State(s): State<S>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    s.lock().unwrap().push(format!(
        "trending genre={}",
        q.get("genre").map_or("", String::as_str)
    ));
    Json(json!({"data": [track("t4", "Lo-Fi", true), track("t5", "Rock", true)]}))
}

#[tokio::test]
async fn stations_and_tracks_come_back_playable() {
    let calls: S = Arc::default();
    let app = Router::new()
        .route("/json/stations/search", get(stations))
        .route("/json/url/{id}", get(clicked))
        .route("/v1/tracks/search", get(search))
        .route("/v1/tracks/trending", get(trending))
        .with_state(calls.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let music = FreeMusic::new(FreeEndpoints {
        radio_servers: None,
        radio: base.clone(),
        audius: base.clone(),
        audius_direct: true,
    });

    let found = music
        .stations(&StationQuery {
            tag: Some("LoFi".into()),
            ..StationQuery::default()
        })
        .await
        .unwrap();
    // HLS, plain http and a second station of the same name are left out.
    let names: Vec<_> = found.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Lofi One", "Chill Two"]);
    music.station_played("a").await;
    music.station_played("../etc").await;

    let words = music
        .tracks(&TrackQuery {
            query: Some("night drive".into()),
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(
        words.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        ["t1", "t3"]
    );
    assert_eq!(
        words[0].stream_url,
        format!("{base}/v1/tracks/t1/stream?app_name=pitwall")
    );
    let trending = music
        .tracks(&TrackQuery {
            genre: Some("Lo-Fi".into()),
            ..TrackQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(trending.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t4"]);

    let calls = calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        [
            "stations name= tag=lofi https=true",
            "clicked a",
            "search night drive app=pitwall",
            "trending genre=Lo-Fi",
        ]
    );
}
