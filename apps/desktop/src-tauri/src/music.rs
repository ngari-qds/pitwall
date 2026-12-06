//! Music while you work (see `pw_music`): radio stations and Audius tracks found here and played
//! by the window itself, and Spotify as a remote for the Spotify app you run. None of it needs a
//! BRAIN sign-in; Spotify's refresh token stays in the OS keychain and never reaches the web view.

use std::time::Duration;

use pw_music::free::{FreeTrack, Station, StationQuery, TrackQuery};
use pw_music::{Control, Device, MusicError, Player, Playlist, SearchResults, Status};

use crate::core::{CmdResult, CommandError, Core};

/// How long the sign-in waits for you in the browser.
const SIGN_IN_WAIT: Duration = Duration::from_secs(180);

pub(crate) fn music_error(e: MusicError) -> CommandError {
    let kind = match &e {
        MusicError::NoClientId => "music.clientId",
        MusicError::BadClientId => "invalid",
        MusicError::NotConnected => "music.notConnected",
        MusicError::Premium => "music.premium",
        MusicError::NoDevice => "music.noDevice",
        MusicError::RateLimited(_) => "music.rateLimited",
        MusicError::Timeout => "music.timeout",
        MusicError::PortInUse(_) => "music.port",
        MusicError::Keychain(_) => "internal",
        MusicError::Refused(_) | MusicError::Http(_) => "music.error",
    };
    CommandError::new(kind, e.to_string())
}

impl Core {
    pub fn music_status(&self) -> Status {
        self.music().status()
    }

    pub fn music_set_client_id(&self, client_id: Option<String>) -> CmdResult<Status> {
        self.music()
            .set_client_id(client_id.as_deref())
            .map_err(music_error)?;
        Ok(self.music().status())
    }

    /// Signs in to Spotify: `open` shows its consent page in the browser.
    pub async fn music_connect(&self, open: impl FnOnce(&str) -> Result<(), String>) -> CmdResult<Status> {
        self.music()
            .connect(open, SIGN_IN_WAIT)
            .await
            .map_err(music_error)?;
        Ok(self.music().status())
    }

    pub fn music_disconnect(&self) -> CmdResult<Status> {
        self.music().disconnect().map_err(music_error)?;
        Ok(self.music().status())
    }

    pub async fn music_player(&self) -> CmdResult<Option<Player>> {
        self.music().player().await.map_err(music_error)
    }

    pub async fn music_devices(&self) -> CmdResult<Vec<Device>> {
        self.music().devices().await.map_err(music_error)
    }

    pub async fn music_playlists(&self) -> CmdResult<Vec<Playlist>> {
        self.music().playlists().await.map_err(music_error)
    }

    pub async fn music_search(&self, query: &str) -> CmdResult<SearchResults> {
        self.music().search(query).await.map_err(music_error)
    }

    /// Radio stations the window can play.
    pub async fn music_stations(&self, query: StationQuery) -> CmdResult<Vec<Station>> {
        self.free_music().stations(&query).await.map_err(music_error)
    }

    /// Tells the radio directory a station was started (it ranks stations by this).
    pub async fn music_station_played(&self, id: &str) {
        self.free_music().station_played(id).await;
    }

    /// Audius tracks the window can play.
    pub async fn music_tracks(&self, query: TrackQuery) -> CmdResult<Vec<FreeTrack>> {
        self.free_music().tracks(&query).await.map_err(music_error)
    }

    pub async fn music_control(&self, control: Control) -> CmdResult<Option<Player>> {
        self.music().control(&control).await.map_err(music_error)?;
        // Spotify takes a moment to apply a command: read the state just after.
        tokio::time::sleep(Duration::from_millis(250)).await;
        self.music().player().await.map_err(music_error)
    }
}
