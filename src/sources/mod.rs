//! Untrusted music sources. Script code runs only in a bounded child process.
mod adapter;
pub mod auto_fallback;
mod broker;
mod process;
mod repository;
mod runtime;
mod validator;
mod quality;
#[cfg(debug_assertions)]
pub mod diagnostics;

pub use adapter::SourceAdapter;
pub use auto_fallback::AutoFallbackSettings;
pub use quality::SourceQuality;
pub use process::worker_main;
pub use repository::{SourceManager, SourceRegistry, SourceRepository};
pub use validator::SourceValidator;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_SOURCES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceCapability {
    Search, GetSongDetail, GetSongUrl, GetLyrics, GetAlbum, GetArtist, GetCover,
}
impl SourceCapability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search", Self::GetSongDetail => "get_song_detail",
            Self::GetSongUrl => "get_song_url", Self::GetLyrics => "get_lyrics",
            Self::GetAlbum => "get_album", Self::GetArtist => "get_artist",
            Self::GetCover => "get_cover",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    #[serde(rename = "auralis")] Auralis,
    #[serde(rename = "lx")] LxMusic,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SourcePlatform { pub actions: Vec<String>, pub qualitys: Vec<String> }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceMetadata {
    #[serde(default)] pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)] pub description: String,
    pub kind: SourceKind,
    #[serde(default)] pub capabilities: Vec<SourceCapability>,
    #[serde(default)] pub platforms: BTreeMap<String, SourcePlatform>,
    /// Declared network destinations. Empty means public Internet only, never LAN.
    #[serde(default)] pub domains: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledSource {
    pub id: String, pub metadata: SourceMetadata, pub enabled: bool,
    pub origin: Option<String>, pub last_error: Option<String>,
    pub revision: String, pub installed_at: u64, pub updated_at: u64,
}
