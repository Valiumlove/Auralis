//! Translation boundary between untrusted source responses and existing player DTOs.
//! Only this module understands plugin identities; plugins never receive player objects.
use super::{SourceCapability, SourceKind, SourceManager, SourceQuality};
use crate::am_agent::AgentTrackInput;
use crate::backends::{PlatformDetail, ResolvedAudioStream};
use crate::lyrics::{self, ParsedLyrics};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const MAX_ID_BYTES: usize = 24 * 1024;
const MAX_RESULTS: usize = 100;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct TrackIdentity {
    platform: String,
    music_info: Value,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct ArtworkIdentity { source_id: String, url: String }

pub struct SourceAdapter;

impl SourceAdapter {
    /// Blocking boundary: call from a worker, never the window/message thread.
    pub fn search(source_id: &str, keyword: &str) -> Result<Vec<AgentTrackInput>, String> {
        let manager = SourceManager::global()?;
        Self::search_with_manager(&manager, source_id, keyword)
    }

    /// Explicit manager makes integration tests independent of user configuration.
    pub fn search_with_manager(manager: &SourceManager, source_id: &str, keyword: &str) -> Result<Vec<AgentTrackInput>, String> {
        if keyword.trim().is_empty() || keyword.len() > 2048 {
            return Err("音源搜索关键词为空或过长".into());
        }
        let installed = manager.get(source_id)?;
        if !installed.enabled { return Err("音源已禁用".into()); }
        if installed.metadata.kind == SourceKind::LxMusic {
            let searchable: Vec<String> = installed.metadata.platforms.iter()
                .filter(|(_, p)| p.actions.iter().any(|a| a == "search" || a == "musicSearch"))
                .map(|(id, _)| id.clone()).collect();
            if searchable.is_empty() {
                // Standard LX sources usually resolve URLs only. Use the existing official
                // catalog adapters, without passing account cookies to third-party code.
                let platforms: Vec<String> = ["wy", "tx", "kg"].into_iter()
                    .filter(|id| installed.metadata.platforms.contains_key(*id))
                    .map(str::to_owned).collect();
                if platforms.is_empty() {
                    return Err("此 LX 音源仅提供地址解析，其平台暂无现成搜索适配；不支持直接搜索".into());
                }
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()
                    .map_err(|e| e.to_string())?;
                let mut tracks = Vec::new();
                let mut errors = Vec::new();
                for platform in platforms {
                    let result = rt.block_on(async {
                        match platform.as_str() {
                            "wy" => crate::netease_api::search_catalog(keyword, None).await.map(|(_, _, _, songs)| songs),
                            "tx" => crate::qq_api::search_catalog(keyword, None).await.map(|(_, _, _, songs)| songs),
                            "kg" => crate::kugou_api::search_catalog(keyword, None).await.map(|(_, _, _, songs)| songs),
                            _ => unreachable!(),
                        }
                    });
                    match result {
                        Ok(songs) => for track in songs {
                            tracks.push(Self::wrap_native_track(source_id, &platform, &track)?);
                            if tracks.len() >= MAX_RESULTS { return Ok(tracks); }
                        },
                        Err(error) => errors.push(format!("{platform}: {error}")),
                    }
                }
                return if tracks.is_empty() && !errors.is_empty() {
                    Err(format!("原平台目录搜索失败（LX 插件仅解析地址）：{}", errors.join("；")))
                } else { Ok(tracks) };
            }
            let mut songs = Vec::new();
            let mut errors = Vec::new();
            for platform in searchable {
                match manager.call(source_id, SourceCapability::Search, json!({
                    "platform": platform, "keyword": keyword, "query": keyword, "page": 1, "limit": 50
                })) {
                    Ok(result) => songs.extend(Self::tracks_from_result(source_id, &platform, &result)?),
                    Err(error) => errors.push(error),
                }
            }
            songs.truncate(MAX_RESULTS);
            return if songs.is_empty() && !errors.is_empty() { Err(errors.join("；")) } else { Ok(songs) };
        }
        let result = manager.call(source_id, SourceCapability::Search, json!({
            "keyword": keyword, "query": keyword, "page": 1, "limit": 50
        }))?;
        Self::tracks_from_result(source_id, "native", &result)
    }

    pub fn wrap_native_track(source_id: &str, platform: &str, track: &AgentTrackInput) -> Result<AgentTrackInput, String> {
        let raw_id = track.id.split_once(':').map(|(_, id)| id).unwrap_or(&track.id);
        let mut info = json!({
            "id": raw_id, "songId": raw_id, "songmid": raw_id, "hash": raw_id,
            "name": track.name, "singer": track.artist_name, "albumName": track.album_name,
            "interval": track.duration_sec, "source": platform,
            "mediaId": track.catalog_id
        });
        let meta_key = if platform == "tx" { "qq" } else { platform };
        info["meta"] = json!({ meta_key: {
            "id": raw_id, "mid": raw_id, "songmid": raw_id, "hash": raw_id,
            "url_id": raw_id, "lyric_id": raw_id, "mediaId": track.catalog_id
        }});
        let mut result = track.clone();
        result.id = encode_identity(source_id, platform, &info)?;
        result.catalog_id = None;
        result.kind = Some("plugin-song".into());
        result.artwork_url = result.artwork_url.as_deref().and_then(|url| encode_artwork(source_id, url));
        Ok(result)
    }

    pub fn tracks_from_result(source_id: &str, platform: &str, result: &Value) -> Result<Vec<AgentTrackInput>, String> {
        let list = result.as_array().or_else(|| ["/songs", "/list", "/data", "/data/list", "/data/songs", "/result/songs", "/music"]
            .iter().find_map(|path| result.pointer(path).and_then(Value::as_array)))
            .ok_or_else(|| "音源搜索结果缺少歌曲数组（songs/list）".to_string())?;
        let mut tracks = Vec::new();
        for raw in list.iter().take(MAX_RESULTS) {
            if !raw.is_object() { continue; }
            let info = raw.get("musicInfo").filter(|v| v.is_object()).unwrap_or(raw);
            let platform = string_field(info, &["source", "platform"]).filter(|p| !p.is_empty()).unwrap_or_else(|| platform.into());
            let name = string_field(info, &["name", "title", "songname"]).unwrap_or_default();
            if name.is_empty() { continue; }
            if string_field(info, &["id", "songId", "songmid", "hash", "rid"]).is_none() { continue; }
            let artwork_url = string_field(info, &["artwork_url", "artworkUrl", "pic", "picUrl", "cover", "coverUrl"])
                .or_else(|| info.pointer("/meta/picture").and_then(Value::as_str).map(str::to_owned))
                .or_else(|| info.pointer("/album/picUrl").and_then(Value::as_str).map(str::to_owned))
                .and_then(|url| encode_artwork(source_id, &url));
            let duration = info.get("duration_sec").or_else(|| info.get("durationSec"))
                .or_else(|| info.get("interval")).or_else(|| info.get("duration"))
                .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(parse_duration)))
                .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 86400.0).unwrap_or(0.0);
            let id = encode_identity(source_id, &platform, info)?;
            // Resolve optional pic capability only for visible covers, not once per
            // result on the search worker; an absent capability simply yields no art.
            let artwork_url = artwork_url.or_else(|| Some(format!("plugin-cover://{}", URL_SAFE_NO_PAD.encode(&id))));
            tracks.push(AgentTrackInput {
                id, catalog_id: None, kind: Some("plugin-song".into()),
                name, artist_name: string_field(info, &["artist_name", "artistName", "singer", "artist"])
                    .or_else(|| display_artists(info.get("artists").or_else(|| info.get("artist")).or_else(|| info.get("singer"))))
                    .unwrap_or_default(),
                album_name: string_field(info, &["album_name", "albumName", "album"])
                    .or_else(|| info.pointer("/album/name").and_then(Value::as_str).map(str::to_owned)).unwrap_or_default(),
                duration_sec: duration, artwork_url, audio_traits: Vec::new(),
            });
        }
        Ok(tracks)
    }

    pub fn resolve_track(track: &AgentTrackInput) -> Result<ResolvedAudioStream, String> {
        Self::resolve_track_with_quality(track, SourceQuality::K128)
    }

    pub fn resolve_track_with_quality(track: &AgentTrackInput, quality: SourceQuality) -> Result<ResolvedAudioStream, String> {
        let manager = SourceManager::global()?;
        Self::resolve_track_with_manager_and_quality(&manager, track, quality)
    }

    pub fn resolve_track_with_manager(manager: &SourceManager, track: &AgentTrackInput) -> Result<ResolvedAudioStream, String> {
        Self::resolve_track_with_manager_and_quality(manager, track, SourceQuality::K128)
    }

    pub fn resolve_track_with_manager_and_quality(manager: &SourceManager, track: &AgentTrackInput, quality: SourceQuality) -> Result<ResolvedAudioStream, String> {
        let (source_id, identity) = decode_identity(&track.id)?;
        let mut params = call_params(&identity);
        params["quality"] = json!(quality.as_str());
        let result = manager.call(&source_id, SourceCapability::GetSongUrl, params)?;
        Self::stream_from_result(&result)
    }

    pub fn cache_audio(track: &AgentTrackInput, stream: &ResolvedAudioStream) -> Result<std::path::PathBuf, String> {
        Self::cache_audio_with_quality(track, stream, SourceQuality::K128)
    }

    pub fn cache_audio_with_quality(track: &AgentTrackInput, stream: &ResolvedAudioStream, quality: SourceQuality) -> Result<std::path::PathBuf, String> {
        let manager = SourceManager::global()?;
        Self::cache_audio_with_manager_and_quality(&manager, track, stream, quality)
    }

    pub fn cache_audio_with_manager(manager: &SourceManager, track: &AgentTrackInput, stream: &ResolvedAudioStream) -> Result<std::path::PathBuf, String> {
        Self::cache_audio_with_manager_and_quality(manager, track, stream, SourceQuality::K128)
    }

    pub fn cache_audio_with_manager_and_quality(manager: &SourceManager, track: &AgentTrackInput, stream: &ResolvedAudioStream, quality: SourceQuality) -> Result<std::path::PathBuf, String> {
        // Media requests are also untrusted: use the DNS-pinned broker rather than
        // the built-in authenticated platform clients or their redirect policies.
        let (source_id, identity) = decode_identity(&track.id)?;
        let before = manager.get(&source_id)?;
        if !before.enabled { return Err("音源已禁用，不能播放".into()); }
        let selected = before.metadata.platforms.get(&identity.platform)
            .map(|p| p.select_quality(quality)).unwrap_or(quality);
        let key = audio_cache_key(&before.revision, &track.id, selected);
        let path = super::broker::download_media(stream, &key)?;
        let after = manager.get(&source_id)?;
        if !after.enabled || after.revision != before.revision {
            return Err("音源在媒体下载期间已禁用或更新，请重试".into());
        }
        Ok(path)
    }

    pub fn cache_fallback_stream_with_manager(manager:&SourceManager,source_id:&str,platform:&str,song_id:&str,stream:&ResolvedAudioStream,quality:&str)->Result<std::path::PathBuf,String>{
        Self::cache_fallback_stream_with_manager_and_cancel(manager,source_id,platform,song_id,stream,quality,std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)))
    }

    pub fn cache_fallback_stream_with_manager_and_cancel(manager:&SourceManager,source_id:&str,platform:&str,song_id:&str,stream:&ResolvedAudioStream,quality:&str,cancelled:std::sync::Arc<std::sync::atomic::AtomicBool>)->Result<std::path::PathBuf,String>{
        let before=manager.get(source_id)?;
        if !before.enabled{return Err("音源已禁用，不能播放".into());}
        if cancelled.load(std::sync::atomic::Ordering::Relaxed){return Err("自动换源请求已取消".into());}
        let key=fallback_audio_cache_key(platform,song_id,source_id,&before.revision,quality);
        let path=super::broker::download_media_with_cancel(stream,&key,cancelled.clone())?;
        if cancelled.load(std::sync::atomic::Ordering::Relaxed){return Err("自动换源请求已取消".into());}
        let after=manager.get(source_id)?;
        if !after.enabled||after.revision!=before.revision{return Err("音源在媒体下载期间已禁用或更新，请重试".into());}
        Ok(path)
    }

    pub fn probe_fallback_stream(manager:&SourceManager,source_id:&str,track:&super::auto_fallback::FallbackTrack,stream:&ResolvedAudioStream,_quality:&str,timeout:std::time::Duration,cancelled:std::sync::Arc<std::sync::atomic::AtomicBool>)->Result<(),String>{
        let deadline=std::time::Instant::now()+timeout;
        let before=manager.get(source_id)?;
        if !before.enabled{return Err("音源已禁用".into());}
        let remaining=fallback_validation_remaining(deadline)?;
        if let Some(actual_duration)=super::broker::probe_media(stream,remaining,cancelled.clone())? {
            if track.duration_sec>0.0&&(actual_duration-track.duration_sec).abs()>3.0 {
                return Err("实际音频时长不匹配，可能为试听片段".into());
            }
        }
        if cancelled.load(std::sync::atomic::Ordering::Relaxed){return Err("自动换源请求已取消".into());}
        let after=manager.get(source_id)?;
        if !after.enabled||after.revision!=before.revision{return Err("音源在媒体探测期间已禁用或更新".into());}
        Ok(())
    }

    pub fn validate_cached_fallback_path(path:&std::path::Path,expected_duration_sec:f64,cancelled:std::sync::Arc<std::sync::atomic::AtomicBool>)->Result<(),String>{
        validate_cached_fallback_audio(path,expected_duration_sec,std::time::Instant::now()+std::time::Duration::from_secs(90),cancelled)
    }

    pub fn fetch_cover_bytes(artwork_key: &str) -> Result<Vec<u8>, String> {
        let manager = SourceManager::global()?;
        Self::fetch_cover_bytes_with_manager(&manager, artwork_key)
    }

    pub fn fetch_cover_bytes_with_manager(manager: &SourceManager, artwork_key: &str) -> Result<Vec<u8>, String> {
        if let Some(encoded) = artwork_key.strip_prefix("plugin-cover://") {
            if encoded.len() > 36 * 1024 { return Err("音源封面歌曲标识过长".into()); }
            let id = String::from_utf8(URL_SAFE_NO_PAD.decode(encoded).map_err(|_| "封面歌曲标识损坏")?)
                .map_err(|_| "封面歌曲标识损坏")?;
            decode_identity(&id)?;
            let track = AgentTrackInput { id, ..Default::default() };
            let cover = Self::get_cover_with_manager(manager, &track)?.ok_or("此音源未提供封面")?;
            if !cover.starts_with("plugin-art://") { return Err("音源未返回有效直接封面".into()); }
            return Self::fetch_cover_bytes_with_manager(manager, &cover);
        }
        let encoded = artwork_key.strip_prefix("plugin-art://").ok_or("无效音源封面标识")?;
        if encoded.len() > 24 * 1024 { return Err("音源封面地址过长".into()); }
        let raw = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| "封面地址编码损坏")?;
        let artwork: ArtworkIdentity = serde_json::from_slice(&raw).map_err(|_| "封面地址编码损坏")?;
        let installed = manager.get(&artwork.source_id)?;
        if !installed.enabled { return Err("音源已禁用，不再发起封面请求".into()); }
        validate_public_media_url(&artwork.url)?;
        let stream = ResolvedAudioStream { url: artwork.url, file_ext: "img".into(), quality_label: "plugin-cover".into(), ..Default::default() };
        let path = super::broker::download_media(&stream, artwork_key)?;
        super::repository::read_limited(&path, 8 * 1024 * 1024)
    }

    pub fn get_song_detail(track: &AgentTrackInput) -> Result<AgentTrackInput, String> {
        let (source_id, identity) = decode_identity(&track.id)?;
        let manager = SourceManager::global()?;
        let record = manager.get(&source_id)?;
        if !record.metadata.capabilities.contains(&SourceCapability::GetSongDetail) { return Ok(track.clone()); }
        let result = manager.call(&source_id, SourceCapability::GetSongDetail, call_params(&identity))?;
        let data = result.get("data").filter(|v| v.is_object()).unwrap_or(&result);
        let mut raw = identity.music_info.clone();
        if let (Some(original), Some(fields)) = (raw.as_object_mut(), data.as_object()) {
            for (key, value) in fields { original.insert(key.clone(), value.clone()); }
        }
        let mut updated = Self::tracks_from_result(&source_id, &identity.platform, &json!([raw]))?
            .into_iter().next().unwrap_or_else(|| track.clone());
        // Existing queue identity is stable even if detail metadata is richer.
        updated.id = track.id.clone();
        if updated.artwork_url.is_none() { updated.artwork_url = track.artwork_url.clone(); }
        Ok(updated)
    }

    pub fn get_cover(track: &AgentTrackInput) -> Result<Option<String>, String> {
        let manager = SourceManager::global()?;
        Self::get_cover_with_manager(&manager, track)
    }

    pub fn get_cover_with_manager(manager: &SourceManager, track: &AgentTrackInput) -> Result<Option<String>, String> {
        let (source_id, identity) = decode_identity(&track.id)?;
        if !manager.get(&source_id)?.metadata.capabilities.contains(&SourceCapability::GetCover) { return Ok(track.artwork_url.clone()); }
        let result = manager.call(&source_id, SourceCapability::GetCover, call_params(&identity))?;
        let data = result.get("data").unwrap_or(&result);
        let url = data.as_str().map(str::to_owned).or_else(|| string_field(data, &["url", "pic", "cover", "artworkUrl"]));
        Ok(url.and_then(|url| encode_artwork(&source_id, &url)).or_else(|| track.artwork_url.clone()))
    }

    pub fn get_album(source_id: &str, platform: &str, id: &str) -> Result<Option<PlatformDetail>, String> {
        Self::get_container(source_id, platform, id, SourceCapability::GetAlbum, "plugin-album")
    }

    pub fn get_artist(source_id: &str, platform: &str, id: &str) -> Result<Option<PlatformDetail>, String> {
        Self::get_container(source_id, platform, id, SourceCapability::GetArtist, "plugin-artist")
    }

    fn get_container(source_id: &str, platform: &str, id: &str, capability: SourceCapability, kind: &str) -> Result<Option<PlatformDetail>, String> {
        if id.is_empty() || id.len() > 2048 || id.contains("://") { return Err("专辑或艺人缺少稳定标识".into()); }
        let manager = SourceManager::global()?;
        if !manager.get(source_id)?.metadata.capabilities.contains(&capability) { return Ok(None); }
        let result = manager.call(source_id, capability, json!({"platform": platform, "id": id}))?;
        Self::detail_from_result(source_id, platform, id, kind, &result).map(Some)
    }

    pub fn detail_from_result(source_id: &str, platform: &str, id: &str, kind: &str, result: &Value) -> Result<PlatformDetail, String> {
        let data = result.get("data").filter(|v| v.is_object()).unwrap_or(result);
        if !data.is_object() { return Err("音源专辑/艺人详情不是对象".into()); }
        let tracks = if data.get("songs").is_some() || data.get("list").is_some() {
            Self::tracks_from_result(source_id, platform, data)?
        } else { Vec::new() };
        let artwork_url = string_field(data, &["artwork_url", "artworkUrl", "cover", "pic", "picUrl"]).and_then(|s| encode_artwork(source_id, &s));
        Ok(PlatformDetail { id: format!("{kind}:{source_id}:{}", URL_SAFE_NO_PAD.encode(id)),
            kind: kind.into(), title: string_field(data, &["title", "name"]).unwrap_or_default(),
            subtitle: string_field(data, &["subtitle", "artist", "singer"]).unwrap_or_default(),
            description: string_field(data, &["description", "intro"]).unwrap_or_default(),
            total_track_count: Some(tracks.len()), tracks, artwork_url, ..Default::default() })
    }

    pub fn stream_from_result(result: &Value) -> Result<ResolvedAudioStream, String> {
        let data = result.get("data").filter(|v| v.is_object() || v.is_string()).unwrap_or(result);
        let url = data.as_str().map(str::to_owned).or_else(|| string_field(data, &["url", "musicUrl"]))
            .ok_or_else(|| "音源未返回有效播放地址".to_string())?;
        validate_public_media_url(&url)?;
        let extension = string_field(data, &["file_ext", "fileExt", "ext"])
            .map(|s| s.trim_start_matches('.').to_ascii_lowercase())
            .or_else(|| url::Url::parse(&url).ok().and_then(|u| u.path().rsplit('.').next().map(str::to_lowercase)))
            .filter(|ext| matches!(ext.as_str(), "mp3" | "flac" | "m4a" | "aac" | "ogg" | "wav" | "opus"))
            .unwrap_or_else(|| "mp3".into());
        let mut headers = Vec::new();
        if let Some(map) = data.get("headers").and_then(Value::as_object) {
            if map.len() > 24 { return Err("音源返回过多播放请求头".into()); }
            for (name, value) in map {
                let value = value.as_str().ok_or_else(|| "音源播放请求头必须为字符串".to_string())?;
                if name.eq_ignore_ascii_case("host") || name.eq_ignore_ascii_case("content-length")
                    || name.eq_ignore_ascii_case("connection") || name.eq_ignore_ascii_case("transfer-encoding") {
                    return Err("音源包含不允许的播放请求头".into());
                }
                if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err()
                    || reqwest::header::HeaderValue::from_str(value).is_err() || value.len() > 8192 {
                    return Err("音源包含无效播放请求头".into());
                }
                headers.push((name.clone(), value.to_string()));
            }
        }
        let quality_label = string_field(data, &["quality_label", "qualityLabel", "quality"])
            .filter(|s| s.len() <= 128 && s != "plugin-cover").unwrap_or_else(|| "第三方音源".into());
        Ok(ResolvedAudioStream { url, file_ext: extension, quality_label,
            extra_headers: headers, ..Default::default() })
    }

    pub fn fallback_candidate_from_result(result:&Value) -> Result<super::auto_fallback::FallbackCandidate,String> {
        let data=result.get("data").filter(|v|v.is_object()||v.is_string()).unwrap_or(result);
        let mut stream=Self::stream_from_result(result)?;
        let is_trial=[data,result,data.get("info").unwrap_or(&Value::Null)].into_iter().any(|value|
            ["is_trial","isTrial","trial","freeTrial"].into_iter().any(|key|value.get(key).is_some_and(truthy_flag)));
        stream.is_trial=is_trial;
        let duration_sec=[data,data.get("info").unwrap_or(&Value::Null),data.get("song").unwrap_or(&Value::Null),result]
            .into_iter().find_map(duration_from_object);
        Ok(super::auto_fallback::FallbackCandidate {stream,duration_sec,is_trial})
    }

    pub fn lyrics_for_track(track: &AgentTrackInput) -> Result<Option<ParsedLyrics>, String> {
        let (source_id, identity) = decode_identity(&track.id)?;
        let manager = SourceManager::global()?;
        let installed = manager.get(&source_id)?;
        let supports = installed.metadata.capabilities.contains(&SourceCapability::GetLyrics)
            || installed.metadata.platforms.get(&identity.platform)
                .is_some_and(|p| p.actions.iter().any(|a| a == "lyric"));
        if !supports { return Ok(None); }
        let result = manager.call(&source_id, SourceCapability::GetLyrics, call_params(&identity))?;
        Ok(Self::lyrics_from_result(&result))
    }

    pub fn lyrics_from_result(result: &Value) -> Option<ParsedLyrics> {
        let data = result.get("data").filter(|v| v.is_object() || v.is_string()).unwrap_or(result);
        let translation = data.get("tlyric").or_else(|| data.get("translation")).and_then(Value::as_str);
        if let Some(ttml) = data.get("ttml").and_then(Value::as_str) {
            if let Some(parsed) = lyrics::parse_ttml_lyrics(ttml, "第三方音源 TTML") { return Some(parsed); }
        }
        if let Some(yrc) = data.get("yrc").and_then(Value::as_str) {
            if let Some(parsed) = lyrics::parse_yrc_lyrics(yrc, translation) { return Some(parsed); }
        }
        for text in [data.as_str(), data.get("lxlyric").and_then(Value::as_str),
            data.get("lyric").and_then(Value::as_str), data.get("lrc").and_then(Value::as_str)]
            .into_iter().flatten().filter(|text| text.len() <= 2 * 1024 * 1024) {
            if text.contains("<tt") {
                if let Some(parsed) = lyrics::parse_ttml_lyrics(text, "第三方音源 TTML") { return Some(parsed); }
            }
            if let Some(parsed) = lyrics::parse_yrc_lyrics(text, translation) { return Some(parsed); }
            if let Some(parsed) = lyrics::parse_lrc_lyrics(text, translation, "第三方音源") { return Some(parsed); }
        }
        None
    }
}

fn audio_cache_key(revision: &str, track_id: &str, quality: SourceQuality) -> String {
    // Never reuse a lower-quality download after the user changes the tier.
    format!("{revision}:{track_id}:{}", quality.as_str())
}

fn fallback_audio_cache_key(platform:&str,song_id:&str,source_id:&str,revision:&str,quality:&str)->String{
    format!("auto-fallback:{platform}:{song_id}:{source_id}:{revision}:{quality}")
}

fn fallback_validation_remaining(deadline:std::time::Instant)->Result<std::time::Duration,String>{
    deadline.checked_duration_since(std::time::Instant::now()).filter(|remaining|!remaining.is_zero())
        .ok_or_else(||"自动换源音频校验预算已用尽".into())
}

fn validate_cached_fallback_audio(path:&std::path::Path,expected_duration_sec:f64,deadline:std::time::Instant,cancelled:std::sync::Arc<std::sync::atomic::AtomicBool>)->Result<(),String>{
    use std::sync::atomic::Ordering;
    if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
    fallback_validation_remaining(deadline)?;
    let path=path.to_path_buf();
    let (sender,receiver)=std::sync::mpsc::sync_channel(1);
    // Reuse the existing parser on an independent worker so slow local I/O
    // cannot extend the fallback deadline or delay track-change cancellation.
    std::thread::Builder::new().name("fallback-audio-metadata".into()).spawn(move||{
        let _=sender.send(crate::local_media::read_local_audio_metadata(&path).duration_sec);
    }).map_err(|_|"无法启动换源音频时长校验")?;
    let actual=loop{
        if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
        let remaining=fallback_validation_remaining(deadline)?;
        match receiver.recv_timeout(remaining.min(std::time::Duration::from_millis(20))){
            Ok(duration)=>break duration,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)=>return Err("无法读取实际音频时长".into()),
        }
    };
    fallback_validation_remaining(deadline)?;
    if !actual.is_finite()||actual<=0.0{return Err("无法读取实际音频时长".into());}
    if expected_duration_sec>0.0&&(actual-expected_duration_sec).abs()>3.0{return Err("实际音频时长不匹配，可能为试听片段".into());}
    Ok(())
}

fn string_field(value: &Value, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| value.get(*name).and_then(|v| match v {
        Value::String(s) if s.len() <= 8192 && !s.trim().is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()), _ => None,
    }))
}

fn display_artists(value: Option<&Value>) -> Option<String> {
    let artists = value?.as_array()?;
    let names: Vec<String> = artists.iter().take(16).filter_map(|item|
        item.as_str().filter(|v| v.len() <= 512).map(str::to_owned).or_else(|| string_field(item, &["name", "title"]))).collect();
    (!names.is_empty()).then(|| names.join(" / "))
}

fn encode_artwork(source_id: &str, url: &str) -> Option<String> {
    validate_public_media_url(url).ok()?;
    let identity = ArtworkIdentity { source_id: source_id.into(), url: url.into() };
    Some(format!("plugin-art://{}", URL_SAFE_NO_PAD.encode(serde_json::to_vec(&identity).ok()?)))
}

fn parse_duration(value: &str) -> Option<f64> {
    if let Ok(seconds) = value.parse::<f64>() { return Some(seconds); }
    let parts: Vec<&str> = value.split(':').collect();
    if !(2..=3).contains(&parts.len()) { return None; }
    parts.into_iter().try_fold(0.0, |total, part| {
        part.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
            .map(|value| total * 60.0 + value)
    })
}

fn truthy_flag(value:&Value)->bool{
    value.as_bool()==Some(true)||value.as_i64().is_some_and(|n|n==1)
        ||value.as_str().is_some_and(|s|matches!(s.trim().to_ascii_lowercase().as_str(),"true"|"1"|"yes"))
}

fn duration_from_object(value:&Value)->Option<f64>{
    let object=value.as_object()?;
    for key in ["duration_sec","durationSec","duration","interval","time","length","song_duration","songDuration","duration_ms","durationMs"] {
        let Some(raw)=object.get(key) else {continue;};
        let seconds=if matches!(key,"duration_ms"|"durationMs") {
            raw.as_f64().or_else(||raw.as_str()?.parse::<f64>().ok()).map(|ms|ms/1000.0)
        } else {
            raw.as_f64().or_else(||raw.as_str().and_then(parse_duration))
        };
        if let Some(seconds)=seconds.filter(|seconds|seconds.is_finite()&&*seconds>0.0&&*seconds<=24.0*60.0*60.0){return Some(seconds);}
    }
    None
}

// Only stable track metadata is persisted in queue IDs. Never persist credentials,
// request headers, arbitrary plugin configuration or expiring media/cover URLs.
fn clean_music_info(info: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for key in ["id", "songId", "songmid", "hash", "rid", "name", "title", "singer", "artist",
        "artistName", "artist_name", "albumName", "album_name", "albumId", "albumid",
        "source", "platform", "interval", "duration", "duration_sec", "durationSec",
        "hash128", "hash320", "hashflac", "mediaId", "url_id", "lyric_id"] {
        if let Some(value) = info.get(key) {
            if (value.is_string() || value.is_number()) && value.to_string().len() <= 2048
                && !value.as_str().is_some_and(|s| s.contains("://")) {
                out.insert(key.into(), value.clone());
            }
        }
    }
    if let Some(meta) = info.get("meta").and_then(Value::as_object) {
        let mut platforms = serde_json::Map::new();
        for key in ["wy", "qq", "tx", "kw", "kg", "mg"] {
            if let Some(data) = meta.get(key) {
                let mut fields = serde_json::Map::new();
                for field in ["id", "mid", "songid", "songId", "songmid", "rid", "hash", "hash128",
                    "hash320", "hashflac", "url_id", "lyric_id", "albumId", "albumid", "mediaId"] {
                    if let Some(value) = data.get(field) {
                        if (value.is_string() || value.is_number()) && value.to_string().len() <= 512
                            && !value.as_str().is_some_and(|s| s.contains("://")) { fields.insert(field.into(), value.clone()); }
                    }
                }
                platforms.insert(key.into(), Value::Object(fields));
            }
        }
        out.insert("meta".into(), Value::Object(platforms));
    }
    // LX passes per-quality hashes in `_types` and the displayed list in `types`.
    // Keep these stable hashes without copying headers, URLs or arbitrary fields.
    for key in ["types", "_types"] {
        if let Some(value) = info.get(key) {
            fn quality_fields(value: &Value) -> Value {
                let mut fields = serde_json::Map::new();
                for key in ["type", "hash", "size", "ext", "bitrate"] {
                    if let Some(v) = value.get(key) {
                        if (v.is_string() || v.is_number()) && v.to_string().len() <= 256
                            && !v.as_str().is_some_and(|s| s.contains("://")) {
                            fields.insert(key.into(), v.clone());
                        }
                    }
                }
                Value::Object(fields)
            }
            if let Some(values) = value.as_array() {
                out.insert(key.into(), Value::Array(values.iter().take(16).map(quality_fields).collect()));
            } else if let Some(values) = value.as_object() {
                let qualities = values.iter().take(16).filter(|(quality, _)| quality.len() <= 32)
                    .map(|(quality, fields)| (quality.clone(), quality_fields(fields))).collect();
                out.insert(key.into(), Value::Object(qualities));
            }
        }
    }
    Value::Object(out)
}

fn encode_identity(source_id: &str, platform: &str, info: &Value) -> Result<String, String> {
    if source_id.is_empty() || source_id.len() > 128 || !source_id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        || platform.is_empty() || platform.len() > 32 { return Err("无效音源或平台标识".into()); }
    let music_info = clean_music_info(info);
    if string_field(&music_info, &["id", "songId", "songmid", "hash", "rid"]).is_none() {
        return Err("歌曲缺少稳定标识；拒绝将播放 URL 作为歌曲 ID".into());
    }
    let encoded = serde_json::to_vec(&TrackIdentity { platform: platform.into(), music_info }).map_err(|e| e.to_string())?;
    let id = format!("plugin:{source_id}:{}", URL_SAFE_NO_PAD.encode(encoded));
    if id.len() > MAX_ID_BYTES { return Err("音源歌曲元数据过长".into()); }
    Ok(id)
}

fn decode_identity(id: &str) -> Result<(String, TrackIdentity), String> {
    if id.len() > MAX_ID_BYTES { return Err("音源歌曲标识过长".into()); }
    let (source, data) = id.strip_prefix("plugin:").and_then(|s| s.split_once(':'))
        .ok_or_else(|| "无效音源歌曲标识".to_string())?;
    let bytes = URL_SAFE_NO_PAD.decode(data).map_err(|_| "音源歌曲标识编码损坏".to_string())?;
    let identity: TrackIdentity = serde_json::from_slice(&bytes).map_err(|_| "音源歌曲元数据损坏".to_string())?;
    // Apply the same validation when loading playlists written by external programs.
    encode_identity(source, &identity.platform, &identity.music_info)?;
    Ok((source.into(), identity))
}

fn call_params(identity: &TrackIdentity) -> Value {
    json!({"platform": identity.platform, "musicInfo": clean_music_info(&identity.music_info),
        "song": clean_music_info(&identity.music_info),
        "id": string_field(&identity.music_info, &["id", "songId", "songmid", "hash", "rid"]), "quality": "128k"})
}

fn validate_public_media_url(raw: &str) -> Result<(), String> {
    if raw.len() > 16384 { return Err("音源媒体地址过长".into()); }
    let parsed = url::Url::parse(raw).map_err(|_| "音源返回无效媒体 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("音源媒体地址必须为 HTTP(S)，且不能包含账号密码".into());
    }
    let host = parsed.host_str().ok_or_else(|| "媒体地址缺少主机".to_string())?;
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") || host.ends_with(".local") {
        return Err("不允许音源访问本地媒体地址".into());
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        let blocked = match ip {
            std::net::IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast(),
            std::net::IpAddr::V6(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80
                || ip.to_ipv4_mapped().is_some_and(|v| v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified()),
        };
        if blocked { return Err("不允许音源访问本地或私有媒体地址".into()); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallback_validates_actual_cached_audio_duration_instead_of_source_claims(){
        let root=std::path::PathBuf::from(crate::test_sandbox::data_env("LOCALAPPDATA").unwrap());
        let path=root.join("fallback-actual-duration.wav");
        let write_wav=|seconds:u32|{
            let size=8000*seconds;let mut bytes=Vec::new();
            bytes.extend_from_slice(b"RIFF");bytes.extend_from_slice(&(36+size).to_le_bytes());bytes.extend_from_slice(b"WAVEfmt ");
            bytes.extend_from_slice(&16u32.to_le_bytes());bytes.extend_from_slice(&1u16.to_le_bytes());bytes.extend_from_slice(&1u16.to_le_bytes());
            bytes.extend_from_slice(&8000u32.to_le_bytes());bytes.extend_from_slice(&8000u32.to_le_bytes());
            bytes.extend_from_slice(&1u16.to_le_bytes());bytes.extend_from_slice(&8u16.to_le_bytes());
            bytes.extend_from_slice(b"data");bytes.extend_from_slice(&size.to_le_bytes());bytes.resize(44+size as usize,128);
            std::fs::write(&path,bytes).unwrap();
        };
        let validate=|expected|validate_cached_fallback_audio(&path,expected,std::time::Instant::now()+std::time::Duration::from_secs(2),std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        write_wav(180);assert!(validate(180.0).is_ok());assert!(validate(183.0).is_ok());
        assert!(validate(183.1).unwrap_err().contains("实际音频时长不匹配"));
        write_wav(30);assert!(validate(180.0).unwrap_err().contains("试听片段"));
        std::fs::write(&path,b"not audio").unwrap();assert!(validate(180.0).unwrap_err().contains("无法读取实际音频时长"));
        let _=std::fs::remove_file(path);
    }
    #[test]
    fn fallback_actual_duration_validation_obeys_expired_budget_and_cancellation(){
        let path=std::path::Path::new("nonexistent.wav");
        let cancelled=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        assert!(validate_cached_fallback_audio(path,180.0,std::time::Instant::now()+std::time::Duration::from_secs(1),cancelled).unwrap_err().contains("已取消"));
        assert!(validate_cached_fallback_audio(path,180.0,std::time::Instant::now(),std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))).unwrap_err().contains("预算已用尽"));
    }
    #[test]
    fn fallback_cache_key_is_shared_by_validation_and_playback_and_scoped_to_source_identity(){
        let key=fallback_audio_cache_key("netease","42","source","rev1","320k");
        for other in [fallback_audio_cache_key("qqmusic","42","source","rev1","320k"),
            fallback_audio_cache_key("netease","42","other-source","rev1","320k"),
            fallback_audio_cache_key("netease","42","source","rev2","320k"),
            fallback_audio_cache_key("netease","42","source","rev1","flac")] {assert_ne!(key,other);}
    }
    #[test]
    fn media_cache_separates_requested_tiers_for_the_same_song_and_source_revision() {
        let keys: std::collections::BTreeSet<_> = [SourceQuality::K128, SourceQuality::K320, SourceQuality::Flac, SourceQuality::Flac24bit]
            .into_iter().map(|q| audio_cache_key("same-revision", "same-song", q)).collect();
        assert_eq!(keys.len(), 4);
        assert_eq!(audio_cache_key("rev", "song", SourceQuality::Flac), audio_cache_key("rev", "song", SourceQuality::Flac));
    }
    #[test]
    fn stable_identity_keeps_metadata_but_removes_secrets_and_urls() {
        let raw = json!({"id": "42", "name": "Song", "singer": "Singer", "cookie": "private",
            "token": "private", "url": "https://cdn.example/expiring", "pic": "https://cdn.example/art"});
        let id = encode_identity("test-source", "wy", &raw).unwrap();
        let (source, identity) = decode_identity(&id).unwrap();
        assert_eq!(source, "test-source");
        assert_eq!(identity.music_info["id"], "42");
        assert!(identity.music_info.get("cookie").is_none());
        assert!(identity.music_info.get("url").is_none());
        assert!(identity.music_info.get("pic").is_none());
        assert!(encode_identity("test", "wy", &json!({"id": "https://cdn.example/song"})).is_err());
    }
    #[test]
    fn search_maps_real_shapes_to_existing_queue_dto() {
        let result = json!({"data": {"list": [{"songmid": "123", "name": "Song", "singer": "Singer", "interval": 180,
            "pic": "https://cdn.example/art.jpg"}]}});
        let tracks = SourceAdapter::tracks_from_result("test", "tx", &result).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].artist_name, "Singer");
        assert_eq!(tracks[0].duration_sec, 180.0);
        assert!(tracks[0].id.starts_with("plugin:test:"));
        let artwork = tracks[0].artwork_url.as_deref().unwrap().strip_prefix("plugin-art://").unwrap();
        let decoded: ArtworkIdentity = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(artwork).unwrap()).unwrap();
        assert_eq!(decoded.url, "https://cdn.example/art.jpg");
        assert_eq!(decoded.source_id, "test");
    }
    #[test]
    fn stream_rejects_files_private_addresses_and_header_injection() {
        for url in ["file:///C:/secret", "http://127.0.0.1/a", "http://[::1]/a", "http://192.168.1.1/a", "http://localhost/a"] {
            assert!(SourceAdapter::stream_from_result(&json!(url)).is_err(), "{url}");
        }
        assert!(SourceAdapter::stream_from_result(&json!({"url": "https://cdn.example/a.mp3", "headers": {"X-Test": "x\r\ny"}})).is_err());
        assert_eq!(SourceAdapter::stream_from_result(&json!("https://cdn.example/a.flac?key=x")).unwrap().file_ext, "flac");
    }
    #[test]
    fn fallback_result_preserves_duration_and_trial_markers_for_validation(){
        let full=SourceAdapter::fallback_candidate_from_result(&json!({"data":{"url":"https://cdn.example/a.mp3","duration":"03:20","isTrial":false}})).unwrap();
        assert_eq!(full.duration_sec,Some(200.0));
        assert!(!full.is_trial&&!full.stream.is_trial);
        let trial=SourceAdapter::fallback_candidate_from_result(&json!({"data":{"url":"https://cdn.example/preview.mp3","duration_ms":30000,"trial":1}})).unwrap();
        assert_eq!(trial.duration_sec,Some(30.0));
        assert!(trial.is_trial&&trial.stream.is_trial);
        let missing=SourceAdapter::fallback_candidate_from_result(&json!({"url":"https://cdn.example/a.mp3"})).unwrap();
        assert_eq!(missing.duration_sec,None);
    }
    #[test]
    fn lyrics_preserve_real_enhanced_lrc_word_timestamps() {
        let parsed = SourceAdapter::lyrics_from_result(&json!({"lyric": "[00:01.00]<00:01.00>Hello <00:01.50>world<00:02.00>\n[00:03.00]Next"})).unwrap();
        assert!(parsed.is_syllable_synced);
        assert!(parsed.lines[0].syllables.len() >= 2);
        assert_eq!(parsed.lines[0].syllables[0].start_sec, 1.0);
        assert_eq!(parsed.lines[0].syllables[1].start_sec, 1.5);
    }
    #[test]
    fn actual_lx_search_shape_keeps_platform_metadata_for_url_request() {
        // Structure observed from unchanged 非常刀 v5.js, including the nested LX IDs.
        let value = json!([{"name": "晴天", "singer": "周杰伦", "albumName": "叶惠美",
            "id": "MUSIC_228908", "source": "kw", "interval": "00:00",
            "meta": {"kw": {"id": "MUSIC_228908"}, "qq": {"mid": "002", "songid": 123},
                "wy": {"id": 45, "url_id": "45", "lyric_id": 45},
                "picture": "https://cdn.example/cover.jpg", "cookie": "private"},
            "_types": {"flac": {"hash": "abcdef", "url": "http://127.0.0.1/secret"}}
        }]);
        let tracks = SourceAdapter::tracks_from_result("test", "kw", &value).unwrap();
        assert_eq!(tracks.len(), 1);
        let (_, identity) = decode_identity(&tracks[0].id).unwrap();
        assert_eq!(identity.music_info["meta"]["kw"]["id"], "MUSIC_228908");
        assert_eq!(identity.music_info["meta"]["qq"]["songid"], 123);
        assert_eq!(identity.music_info["meta"]["wy"]["url_id"], "45");
        assert!(identity.music_info["meta"].get("picture").is_none());
        assert!(identity.music_info["meta"].get("cookie").is_none());
        assert_eq!(identity.music_info["_types"]["flac"]["hash"], "abcdef");
        assert!(identity.music_info["_types"]["flac"].get("url").is_none());
    }
    #[test]
    fn native_metadata_maps_nested_artists_album_and_clock_duration() {
        let value = json!({"songs": [{"id": "track42", "title": "Title", "artists": [{"name": "A"}, {"name": "B"}],
            "album": {"name": "Album", "picUrl": "https://cdn.example/cover.jpg"}, "interval": "03:25"}]});
        let track = SourceAdapter::tracks_from_result("native-test", "native", &value).unwrap().remove(0);
        assert_eq!(track.artist_name, "A / B");
        assert_eq!(track.album_name, "Album");
        assert_eq!(track.duration_sec, 205.0);
        assert!(track.artwork_url.unwrap().starts_with("plugin-art://"));
    }
    #[test]
    fn album_artist_details_reuse_platform_detail_and_safe_covers() {
        let raw = json!({"data": {"name": "Album", "description": "Details",
            "cover": "https://cdn.example/cover.png", "songs": [{"id": "song42", "name": "Song"}]}});
        let detail = SourceAdapter::detail_from_result("native-test", "native", "album42", "plugin-album", &raw).unwrap();
        assert_eq!(detail.title, "Album");
        assert_eq!(detail.total_track_count, Some(1));
        assert!(detail.tracks[0].id.starts_with("plugin:native-test:"));
        assert!(detail.artwork_url.unwrap().starts_with("plugin-art://"));
        assert!(SourceAdapter::detail_from_result("test", "native", "artist", "plugin-artist", &Value::Null).is_err());
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn plugin_queue_routes_to_existing_native_engine_without_changing_platform_ids() {
        use crate::backends::PlaybackBackend;
        let plugin = AgentTrackInput { id: encode_identity("test", "kw", &json!({"id": "42"})).unwrap(), ..Default::default() };
        assert_eq!(crate::app_ui::track_playback_backend(&plugin, PlaybackBackend::QQMusic), PlaybackBackend::Local);
        assert_eq!(crate::app_ui::native_tag_to_backend("plugin"), PlaybackBackend::Local);
        for (id, expected) in [("ne:42", PlaybackBackend::NetEase), ("qq:42", PlaybackBackend::QQMusic),
            ("kg:42", PlaybackBackend::KuGou), ("bili:42", PlaybackBackend::Bilibili), ("sp:42", PlaybackBackend::Spotify)] {
            let track = AgentTrackInput { id: id.into(), ..Default::default() };
            assert_eq!(crate::app_ui::track_playback_backend(&track, PlaybackBackend::Local), expected);
        }
    }
}
