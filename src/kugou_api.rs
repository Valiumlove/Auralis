//! Native adapters for the public first-party KuGou website responses.
//! No proxy, fabricated catalogue, DRM bypass, or alternate-platform fallback is used.
//! Official response shapes were checked on 2026-12-05. The mobile site exposes
//! JSON catalogues at m.kugou.com and desktop playlists embed strict JSON data.

use crate::am_agent::AgentTrackInput;
use crate::backends::{HomePageData, HomeSection, HomeSectionLayout, PlatformCard, PlatformDetail, ResolvedAudioStream, ShelfMoreTarget};
use crate::lyrics::{self, ParsedLyrics};
use crate::sources::auto_fallback::{NativePlaybackResolution, NativePlaybackStatus};
use once_cell::sync::Lazy;
use reqwest::{header, Client};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};
use url::Url;

mod auth;
pub use auth::{fetch_user_playlists, normalize_cookie, poll_qr_login, start_qr_login, verify_account, KugouAccountInfo, KugouQrLoginSession, KugouQrPollResult};

pub(super) const REFERER: &str = "https://m.kugou.com/";
pub(super) static HTTP: Lazy<Client> = Lazy::new(|| Client::builder()
    .redirect(reqwest::redirect::Policy::none())
    .connect_timeout(Duration::from_secs(5))
    .timeout(Duration::from_secs(15))
    .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
    .build().expect("KuGou first-party HTTP client"));

#[derive(Clone, Default)]
struct SongMetadata { duration_sec: f64, album_id: String }
static SONG_METADATA: Lazy<RwLock<HashMap<String, SongMetadata>>> = Lazy::new(|| RwLock::new(HashMap::new()));
static CONTAINERS: Lazy<RwLock<HashMap<String, PlatformCard>>> = Lazy::new(|| RwLock::new(HashMap::new()));
// Only anonymous public recommendations enter this short-lived cache. Holding
// the async mutex through a refresh also coalesces Home/For You/Browse requests.
static GUEST_HOME: Lazy<tokio::sync::Mutex<Option<(Instant, HomePageData)>>> = Lazy::new(|| tokio::sync::Mutex::new(None));
const GUEST_HOME_TTL: Duration = Duration::from_secs(12);
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const MAX_TRACKS: usize = 1000;

pub(super) async fn get_bytes(url: Url, cookie: Option<&str>) -> Result<Vec<u8>, String> {
    let mut request = HTTP.get(url).header(header::REFERER, REFERER);
    if let Some(raw) = cookie {
        let clean = normalize_cookie(raw);
        if !clean.is_empty() { request = request.header(header::COOKIE, clean); }
    }
    let mut response = request.send().await.map_err(|_| "酷狗服务连接失败，请稍后重试".to_string())?;
    if !response.status().is_success() { return Err(format!("酷狗服务返回 HTTP {}", response.status().as_u16())); }
    if response.content_length().is_some_and(|n| n > MAX_RESPONSE as u64) { return Err("酷狗响应超出限制".to_string()); }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "读取酷狗响应失败".to_string())? {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE { return Err("酷狗响应超出限制".to_string()); }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn get_json(url: Url, cookie: Option<&str>) -> Result<Value, String> {
    let bytes = get_bytes(url, cookie).await?;
    serde_json::from_slice(&bytes).map_err(|_| "酷狗响应格式已变化，请稍后重试".to_string())
}

fn endpoint(raw: &str) -> Result<Url, String> { Url::parse(raw).map_err(|_| "酷狗接口地址无效".to_string()) }

fn text(value: &Value, keys: &[&str]) -> String {
    keys.iter().find_map(|key| value.get(*key).and_then(|v| match v {
        Value::String(s) if !s.is_empty() => Some(s.to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })).unwrap_or_default()
}

fn number(value: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|key| value.get(*key).and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok())))
}

fn array<'a>(value: &'a Value, pointer: &str) -> &'a [Value] {
    value.pointer(pointer).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn asset(raw: &str) -> Option<String> {
    let raw = raw.replace("{size}", "480");
    let mut url = Url::parse(&raw).ok()?;
    let host = url.host_str()?;
    if !matches!(url.scheme(), "http" | "https") || !(host == "kugou.com" || host.ends_with(".kugou.com") || host.ends_with(".kgimg.com"))
        || !url.username().is_empty() || url.password().is_some() { return None; }
    if url.scheme() == "http" { url.set_scheme("https").ok()?; }
    Some(url.to_string())
}

fn normalized_hash(id: &str) -> Result<String, String> {
    let hash = id.trim().strip_prefix("kg:").unwrap_or(id.trim());
    if hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("酷狗歌曲标识无效".to_string()); }
    Ok(hash.to_ascii_uppercase())
}

fn numeric_id(id: &str) -> Result<&str, String> {
    if id.is_empty() || id.len() > 20 || !id.bytes().all(|b| b.is_ascii_digit()) { Err("酷狗歌单或榜单标识无效".to_string()) } else { Ok(id) }
}

fn html_text(raw: &str) -> String {
    raw.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">")
}

fn explicit_catalogue_flag(value: &Value, fields: &[&str]) -> bool {
    fields.iter().any(|field| match value.get(*field) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_i64() == Some(1),
        Some(Value::String(flag)) => matches!(flag.trim(), "1" | "true"),
        _ => false,
    })
}

fn parse_song(value: &Value, fallback_art: Option<&str>) -> Option<AgentTrackInput> {
    let hash = normalized_hash(&text(value, &["hash", "Hash", "HASH", "hash_128"])).ok()?;
    let file = text(value, &["filename", "FileName", "fileName"]);
    let (file_artist, file_name) = file.split_once(" - ").unwrap_or(("", &file));
    let mut name = text(value, &["song_name", "songname", "songName", "audio_name", "SongName"]);
    if name.is_empty() { name = file_name.to_owned(); }
    if name.is_empty() { return None; }
    let mut artist = text(value, &["singer_name", "singername", "singerName", "author_name", "SingerName"]);
    if artist.is_empty() {
        artist = array(value, "/authors").iter().map(|a| text(a, &["author_name"])).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" / ");
    }
    if artist.is_empty() { artist = file_artist.to_owned(); }
    // Mobile catalogue duration is seconds; desktop timelength and timeLen are milliseconds.
    let duration = number(value, &["duration", "timeLength", "timeLen", "timelength", "timelength_128"]).unwrap_or(0.0);
    let duration_sec = if duration > 10_000.0 { duration / 1000.0 } else { duration };
    let cover = text(value, &["album_sizable_cover", "imgurl", "imgUrl", "album_img"]);
    let cover = asset(&cover).or_else(|| asset(&text(&value["trans_param"], &["union_cover"]))).or_else(|| fallback_art.and_then(asset));
    if let Ok(mut cache) = SONG_METADATA.write() {
        if cache.len() >= 4096 { cache.clear(); }
        cache.insert(hash.clone(), SongMetadata { duration_sec, album_id: text(value, &["album_id", "albumid", "albumId"]) });
    }
    // Preserve only unambiguous catalogue flags. Numeric privilege/pay_type
    // values are not mapped without verified response samples.
    let mut audio_traits = Vec::new();
    if explicit_catalogue_flag(value, &["is_vip", "isVip", "is_pay"]) { audio_traits.push("vip".to_string()); }
    if explicit_catalogue_flag(value, &["is_trial", "isTrial"]) { audio_traits.push("kg:trial".to_string()); }
    Some(AgentTrackInput { id: format!("kg:{hash}"), catalog_id: None, kind: Some("kg-song".to_string()),
        name: html_text(&name), artist_name: html_text(&artist), album_name: html_text(&text(value, &["album_name", "albumName"])),
        duration_sec, artwork_url: cover, audio_traits })
}

fn song_card(track: &AgentTrackInput) -> PlatformCard {
    PlatformCard { id: track.id.clone(), kind: "kg-song".to_string(), title: track.name.clone(), subtitle: track.artist_name.clone(),
        artwork_url: track.artwork_url.clone(), track_input: Some(track.clone()), ..Default::default() }
}

fn playlist_card(value: &Value) -> Option<PlatformCard> {
    let id = text(value, &["specialid", "id"]); numeric_id(&id).ok()?;
    let title = text(value, &["specialname", "name"]); if title.is_empty() { return None; }
    Some(PlatformCard { id, kind: "kg-playlist".to_string(), title: html_text(&title),
        subtitle: html_text(&text(value, &["username", "nickname"])), description: html_text(&text(value, &["intro"])),
        artwork_url: asset(&text(value, &["imgurl", "image"])), play_count: number(value, &["playcount"]).map(|n| n as u64),
        item_count: number(value, &["songcount"]).map(|n| n as u32), ..Default::default() })
}

fn chart_card(value: &Value) -> Option<PlatformCard> {
    let id = text(value, &["rankid"]); numeric_id(&id).ok()?;
    let title = text(value, &["rankname"]); if title.is_empty() { return None; }
    Some(PlatformCard { id, kind: "kg-toplist".to_string(), title: html_text(&title), subtitle: text(value, &["update_frequency"]),
        description: text(value, &["intro"]), artwork_url: asset(&text(value, &["imgurl", "img_cover", "banner7url"])),
        play_count: number(value, &["play_times"]).map(|n| n as u64), ..Default::default() })
}

fn remember_cards(cards: &[PlatformCard]) {
    if let Ok(mut cache) = CONTAINERS.write() {
        if cache.len() >= 1024 { cache.clear(); }
        for card in cards { cache.insert(format!("{}:{}", card.kind, card.id), card.clone()); }
    }
}

fn section(id: &str, title: &str, layout: HomeSectionLayout, items: Vec<PlatformCard>, tracks: Vec<AgentTrackInput>) -> HomeSection {
    HomeSection { id: id.to_owned(), title: title.to_owned(), layout, items, tracks, more: ShelfMoreTarget::ExpandInline, ..Default::default() }
}

/// Public first-party recommendations; no claim of personalized recommendations is made.
pub async fn fetch_home_page_data(cookie: Option<&str>) -> Result<HomePageData, String> {
    if cookie.is_some() { return fetch_home_page_data_uncached(cookie).await; }
    let mut cache = GUEST_HOME.lock().await;
    if let Some((fetched_at, home)) = cache.as_ref() {
        if fetched_at.elapsed() < GUEST_HOME_TTL { return Ok(home.clone()); }
    }
    let home = fetch_home_page_data_uncached(None).await?;
    *cache = Some((Instant::now(), home.clone()));
    Ok(home)
}

async fn fetch_home_page_data_uncached(cookie: Option<&str>) -> Result<HomePageData, String> {
    let (home, discover) = tokio::join!(
        get_json(endpoint("https://m.kugou.com/?json=true")?, cookie),
        get_json(endpoint("https://m.kugou.com/plist/index&json=true")?, cookie));
    let home = home?;
    let songs: Vec<_> = array(&home, "/data").iter().filter_map(|v| parse_song(v, None)).collect();
    let recommended: Vec<_> = array(&home, "/special/list/info").iter().filter_map(playlist_card).collect();
    let charts: Vec<_> = array(&home, "/rank/list").iter().filter_map(chart_card).collect();
    let discovery: Vec<_> = discover.as_ref().ok().map(|v| array(v, "/plist/list/info").iter().filter_map(playlist_card).collect()).unwrap_or_else(|| recommended.clone());
    if songs.is_empty() && recommended.is_empty() && charts.is_empty() { return Err("酷狗官方推荐暂时没有可用内容".to_string()); }
    let mut all = recommended.clone();
    let mut seen: HashSet<_> = all.iter().map(|c| c.id.clone()).collect();
    all.extend(discovery.iter().filter(|c| seen.insert(c.id.clone())).cloned());
    remember_cards(&all); remember_cards(&charts);
    let mut home_sections = Vec::new();
    if !recommended.is_empty() { home_sections.push(section("kg-home-recommended", "酷狗 · 精选歌单", HomeSectionLayout::HomeTopPicks, recommended, Vec::new())); }
    if !songs.is_empty() { home_sections.push(section("kg-home-new", "新歌速递", HomeSectionLayout::TrackGrid, songs.iter().map(song_card).collect(), songs.clone())); }
    if !charts.is_empty() { home_sections.push(section("kg-home-charts", "酷狗排行榜", HomeSectionLayout::SquareShelf, charts.iter().take(12).cloned().collect(), Vec::new())); }
    let mut browse_sections = Vec::new();
    if !discovery.is_empty() { browse_sections.push(section("kg-discover-playlists", "歌单广场", HomeSectionLayout::SquareShelf, discovery, Vec::new())); }
    if !charts.is_empty() { browse_sections.push(section("kg-discover-charts", "全部排行榜", HomeSectionLayout::SquareShelf, charts, Vec::new())); }
    Ok(HomePageData { home_sections, browse_sections, playlists: all, songs, ..Default::default() })
}

/// Same order as the inherited catalogues: artists, albums, playlists, songs.
/// The verified mobile search endpoint currently provides songs only.
pub async fn search_catalog(query: &str, cookie: Option<&str>) -> Result<(Vec<PlatformCard>, Vec<PlatformCard>, Vec<PlatformCard>, Vec<AgentTrackInput>), String> {
    let query = query.trim();
    if query.is_empty() { return Ok((Vec::new(), Vec::new(), Vec::new(), Vec::new())); }
    if query.len() > 512 { return Err("酷狗搜索词过长".to_string()); }
    let mut url = endpoint("https://mobiles.kugou.com/api/v3/search/song")?;
    url.query_pairs_mut().extend_pairs([("format", "json"), ("keyword", query), ("page", "1"), ("pagesize", "50"), ("showtype", "1")]);
    let value = get_json(url, cookie).await?;
    if value["status"].as_i64() != Some(1) { return Err("酷狗搜索暂不可用，请稍后重试".to_string()); }
    let songs = array(&value, "/data/info").iter().filter_map(|v| parse_song(v, None)).collect();
    Ok((Vec::new(), Vec::new(), Vec::new(), songs))
}

/// Strict JSON extraction, without executing scripts or accepting JSONP/JavaScript expressions.
fn embedded_json(html: &str, marker: &str) -> Result<Value, String> {
    let start = html.find(marker).ok_or_else(|| "酷狗网页数据结构已变化".to_string())? + marker.len();
    let tail = html[start..].trim_start();
    let mut stream = serde_json::Deserializer::from_str(tail).into_iter::<Value>();
    let value = stream.next().ok_or_else(|| "酷狗网页未返回歌单数据".to_string())?.map_err(|_| "酷狗网页歌单数据格式无效".to_string())?;
    let boundary = tail[stream.byte_offset()..].trim_start();
    // The live playlist declares var data=[...], specialData = {...};.
    // Accept that specific following declarator without evaluating its script.
    let next_declarator = marker == "var data=" && boundary.strip_prefix(',').map(str::trim_start)
        .and_then(|s| s.strip_prefix("specialData")).map(str::trim_start)
        .and_then(|s| s.strip_prefix('=')).map(str::trim_start).is_some_and(|s| s.starts_with('{'));
    if !boundary.starts_with(';') && !next_declarator { return Err("酷狗网页歌单数据边界无效".to_string()); }
    Ok(value)
}

pub async fn fetch_container_detail(kind: &str, id: &str, cookie: Option<&str>) -> Result<PlatformDetail, String> {
    if kind == "kg-song" {
        let hash = normalized_hash(id)?;
        let info = song_info(&hash, cookie).await?;
        let track = parse_song(&info, None).ok_or_else(|| "酷狗未返回完整歌曲信息".to_string())?;
        return Ok(PlatformDetail { id: track.id.clone(), kind: kind.to_owned(), title: track.name.clone(),
            subtitle: track.artist_name.clone(), artwork_url: track.artwork_url.clone(),
            tracks: vec![track], total_track_count: Some(1), ..Default::default() });
    }
    let id = numeric_id(id)?;
    match kind {
        "kg-toplist" => {
            let mut all = Vec::new(); let mut info = Value::Null; let mut total = 0;
            for page in 1..=34 {
                let mut url = endpoint(&format!("https://m.kugou.com/rank/info/{id}"))?;
                url.query_pairs_mut().append_pair("json", "true").append_pair("page", &page.to_string());
                let response = get_json(url, cookie).await?;
                if page == 1 { info = response["info"].clone(); total = number(&response["songs"], &["total"]).unwrap_or(0.0) as usize; }
                let previous = all.len();
                let mut seen: HashSet<_> = all.iter().map(|t: &AgentTrackInput| t.id.clone()).collect();
                for value in array(&response, "/songs/list") {
                    if let Some(track) = parse_song(value, None) { if seen.insert(track.id.clone()) { all.push(track); } }
                    if all.len() >= MAX_TRACKS { break; }
                }
                if all.len() >= total || all.len() >= MAX_TRACKS || previous == all.len() { break; }
            }
            if all.is_empty() { return Err("酷狗榜单暂无可用歌曲".to_string()); }
            Ok(PlatformDetail { id: id.to_owned(), kind: kind.to_owned(), title: text(&info, &["rankname"]),
                subtitle: text(&info, &["update_frequency"]), description: text(&info, &["intro"]),
                artwork_url: asset(&text(&info, &["imgurl", "banner7url"])), tracks: all,
                total_track_count: Some(total), ..Default::default() })
        }
        "kg-playlist" => {
            let bytes = get_bytes(endpoint(&format!("https://www.kugou.com/yy/special/single/{id}.html"))?, cookie).await?;
            let html = String::from_utf8_lossy(&bytes);
            let rows = embedded_json(&html, "var data=")?;
            let info = embedded_json(&html, "var specialInfo =")?;
            let art = asset(&text(&info, &["image"]));
            let tracks: Vec<_> = rows.as_array().map(|a| a.iter().filter_map(|v| parse_song(v, art.as_deref())).collect()).unwrap_or_default();
            if tracks.is_empty() { return Err("酷狗官方网页未提供该歌单的可用歌曲".to_string()); }
            let known_total = CONTAINERS.read().ok().and_then(|c| c.get(&format!("kg-playlist:{id}")).and_then(|c| c.item_count)).map(|n| n as usize);
            let mut description = html_text(&text(&info, &["intro"]));
            // The current official desktop response intentionally exposes 30 rows.
            // Keep its genuine preview and state the boundary instead of fabricating more tracks.
            if tracks.len() >= 30 { description.push_str("\n当前展示酷狗官方网页提供的曲目；更多曲目可能需要酷狗客户端。"); }
            Ok(PlatformDetail { id: id.to_owned(), kind: kind.to_owned(), title: html_text(&text(&info, &["name", "class_name"])),
                subtitle: text(&info, &["nickname"]), creator_name: Some(text(&info, &["nickname"])), description,
                artwork_url: art, total_track_count: known_total, tracks, ..Default::default() })
        }
        _ => Err("当前酷狗官方网页适配尚不支持此类详情".to_string()),
    }
}

async fn song_info(hash: &str, cookie: Option<&str>) -> Result<Value, String> {
    let value = song_info_raw(hash, cookie).await?;
    validate_song_info(&value, hash)?;
    Ok(value)
}

async fn song_info_raw(hash: &str, cookie: Option<&str>) -> Result<Value, String> {
    let mut url = endpoint("https://m.kugou.com/app/i/getSongInfo.php")?;
    url.query_pairs_mut().append_pair("cmd", "playInfo").append_pair("hash", hash);
    let album_id = SONG_METADATA.read().ok().and_then(|c| c.get(hash).map(|m| m.album_id.clone())).unwrap_or_default();
    if !album_id.is_empty() && album_id.bytes().all(|b| b.is_ascii_digit()) { url.query_pairs_mut().append_pair("album_id", &album_id); }
    let value = get_json(url, cookie).await?;
    Ok(value)
}

fn validate_song_info(value: &Value, hash: &str) -> Result<(), String> {
    if value["status"].as_i64() != Some(1) { return Err("酷狗未授权该歌曲播放，可能需要登录、会员或客户端".to_string()); }
    // These ctype values are rejected by the official mobile site's player.
    let ctype = value["ctype"].as_i64().or_else(|| value["ctype"].as_str()?.parse().ok());
    if matches!(ctype, Some(1000..=1004)) { return Err("酷狗未授权该歌曲播放，可能需要登录、会员或客户端".to_string()); }
    if normalized_hash(&text(value, &["hash"])).ok().as_deref() != Some(hash) { return Err("酷狗返回的歌曲标识不匹配，请稍后重试".to_string()); }
    Ok(())
}

pub async fn resolve_song_stream(id: &str, cookie: Option<&str>) -> Result<ResolvedAudioStream, String> {
    let resolution = resolve_song_stream_classified(id, cookie).await;
    match (resolution.status, resolution.stream) {
        (NativePlaybackStatus::Complete, Some(stream))
        | (NativePlaybackStatus::Restricted(_), Some(stream)) => Ok(stream),
        (NativePlaybackStatus::Restricted(reason) | NativePlaybackStatus::Uncertain(reason)
        | NativePlaybackStatus::OtherError(reason), _) => Err(reason),
        (NativePlaybackStatus::Complete, None) => Err("酷狗未返回可播放音频".to_string()),
    }
}

pub async fn resolve_song_stream_classified(
    id: &str,
    cookie: Option<&str>,
) -> NativePlaybackResolution {
    let hash = match normalized_hash(id) {
        Ok(hash) => hash,
        Err(reason) => return NativePlaybackResolution::other_error(reason),
    };
    let expected = SONG_METADATA.read().ok().and_then(|c| c.get(&hash).map(|m| m.duration_sec)).unwrap_or(0.0);
    resolve_song_stream_classified_with_duration(id, cookie, expected).await
}

pub async fn resolve_song_stream_classified_with_duration(
    id: &str,
    cookie: Option<&str>,
    expected_duration_sec: f64,
) -> NativePlaybackResolution {
    let hash = match normalized_hash(id) {
        Ok(hash) => hash,
        Err(reason) => return NativePlaybackResolution::other_error(reason),
    };
    let value = match song_info_raw(&hash, cookie).await {
        Ok(value) => value,
        Err(reason) => return NativePlaybackResolution::other_error(reason),
    };
    classify_kugou_song_info(&value, &hash, expected_duration_sec.max(0.0))
}

fn classify_kugou_song_info(value: &Value, hash: &str, expected: f64) -> NativePlaybackResolution {
    let Some(status) = value["status"].as_i64() else {
        return NativePlaybackResolution::other_error("酷狗播放响应缺少有效状态码，未判定为受限");
    };
    if status != 1 {
        return NativePlaybackResolution::uncertain(
            "酷狗播放状态未确认 (status != 1)，默认不触发自动换源",
        );
    }
    if let Err(reason) = validate_song_info(value, hash) {
        return NativePlaybackResolution::other_error(reason);
    }
    classify_kugou_response(value, expected)
}

fn classify_kugou_response(value: &Value, expected: f64) -> NativePlaybackResolution {
    let duration_restriction = {
        let actual = number(value, &["timeLength"]).unwrap_or(0.0);
        let expected = expected.max(number(&value["extra"], &["128timelength"]).unwrap_or(0.0) / 1000.0);
        expected > 0.0 && actual > 0.0 && actual + 2.0 < expected
    };
    let explicit_trial = value["is_trial"].as_bool().unwrap_or(false);
    let restricted = explicit_trial || duration_restriction;
    match parse_stream_response(value, expected) {
        Ok(stream) if stream.is_trial => NativePlaybackResolution::restricted(
            "酷狗仅返回试听或不完整音频",
            Some(stream),
        ),
        Ok(stream) => NativePlaybackResolution::complete(stream),
        Err(reason) if restricted => NativePlaybackResolution::restricted(reason, None),
        Err(reason) => NativePlaybackResolution::other_error(reason),
    }
}

fn parse_stream_response(value: &Value, expected: f64) -> Result<ResolvedAudioStream, String> {
    let raw = text(&value, &["url"]);
    let url = Url::parse(&raw).map_err(|_| "酷狗未返回可播放地址，可能需要账号权限".to_string())?;
    let host = url.host_str().unwrap_or("");
    if !matches!(url.scheme(), "http" | "https") || !(host.ends_with(".kugou.com") || host.ends_with(".kgimg.com") || host.ends_with(".kugoucdn.com"))
        || !url.username().is_empty() || url.password().is_some() { return Err("酷狗返回了不支持的播放地址".to_string()); }
    let actual = number(&value, &["timeLength"]).unwrap_or(0.0);
    let expected = expected.max(number(&value["extra"], &["128timelength"]).unwrap_or(0.0) / 1000.0);
    let is_trial = value["is_trial"].as_bool().unwrap_or(false) || (expected > 0.0 && actual > 0.0 && actual + 2.0 < expected);
    let bitrate = number(&value, &["bitRate"]).unwrap_or(128.0).max(0.0) as u32;
    let file_ext = match text(&value, &["extName"]).to_ascii_lowercase().as_str() { "flac" => "flac", "aac" | "m4a" => "m4a", _ => "mp3" }.to_string();
    Ok(ResolvedAudioStream { url: url.to_string(), referer: REFERER.to_owned(), cookie: None,
        file_ext: file_ext.clone(), codec: file_ext, quality_label: if is_trial { "酷狗 · 试听".to_string() } else { format!("酷狗 · {bitrate} kbps") },
        nominal_bitrate_kbps: bitrate, is_trial, ..Default::default() })
}

pub async fn fetch_lyrics_by_id(id: &str) -> Option<ParsedLyrics> {
    let hash = normalized_hash(id).ok()?;
    let cached = SONG_METADATA.read().ok().and_then(|c| c.get(&hash).map(|m| m.duration_sec)).unwrap_or(0.0);
    let duration = if cached > 0.0 { cached } else { number(&song_info(&hash, None).await.ok()?, &["timeLength"])? };
    let mut url = endpoint("https://m.kugou.com/app/i/krc.php").ok()?;
    url.query_pairs_mut().append_pair("cmd", "100").append_pair("hash", &hash).append_pair("timelength", &((duration * 1000.0) as u64).to_string());
    let bytes = get_bytes(url, None).await.ok()?;
    let lrc = std::str::from_utf8(&bytes).ok()?;
    lyrics::parse_lrc_lyrics(lrc, None, "酷狗音乐")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kugou_song_schemas_keep_original_metadata_and_identifiers() {
        let song = parse_song(&json!({"hash":"0123456789abcdef0123456789abcdef","filename":"Artist - Song","duration":191,"album_id":"123","album_name":"Album","trans_param":{"union_cover":"http://imge.kugou.com/stdmusic/{size}/cover.jpg"}}), None).unwrap();
        assert_eq!(song.id,"kg:0123456789ABCDEF0123456789ABCDEF");
        assert_eq!(song.name,"Song"); assert_eq!(song.artist_name,"Artist"); assert_eq!(song.duration_sec,191.0);
        assert_eq!(song.artwork_url.as_deref(),Some("https://imge.kugou.com/stdmusic/480/cover.jpg"));
        let desktop = parse_song(&json!({"Hash":"0123456789abcdef0123456789abcdef","audio_name":"Desktop","author_name":"Singer","timelength":191000}),None).unwrap();
        assert_eq!(desktop.duration_sec,191.0);
        assert!(parse_song(&json!({"hash":"invalid","filename":"bad"}),None).is_none());
        assert!(normalized_hash("kg:../../secret").is_err()); assert!(numeric_id("1?token=x").is_err());
    }

    #[test]
    fn kugou_catalogue_preserves_only_explicit_vip_and_trial_flags() {
        let free = json!({"hash":"0123456789abcdef0123456789abcdef","filename":"Artist - Song","duration":191});
        assert!(parse_song(&free, None).unwrap().audio_traits.is_empty());
        for (field, flag) in [("is_vip",json!(true)),("isVip",json!(1)),("is_pay",json!("1"))] {
            let mut vip = free.clone(); vip[field] = flag;
            assert_eq!(parse_song(&vip, None).unwrap().audio_traits, vec!["vip"]);
        }
        for field in ["is_trial", "isTrial"] {
            let mut trial = free.clone(); trial[field] = json!(true);
            assert_eq!(parse_song(&trial, None).unwrap().audio_traits, vec!["kg:trial"]);
        }
        let mut unknown = free;
        unknown["privilege"] = json!(8); unknown["pay_type"] = json!(1);
        unknown["is_vip"] = json!(false); unknown["is_pay"] = json!(2);
        assert!(parse_song(&unknown, None).unwrap().audio_traits.is_empty());
    }

    #[test]
    fn kugou_embedded_data_is_json_and_never_executed() {
        assert_eq!(embedded_json("var data=[{\"name\":\"a;b\"}];other();","var data=").unwrap()[0]["name"],"a;b");
        assert!(embedded_json("var data=fetch('secret');","var data=").is_err());
        assert!(embedded_json("var data=[]+arbitrary();","var data=").is_err());
        assert!(embedded_json("var data=[], arbitrary();","var data=").is_err());
        assert!(embedded_json("var data=[], specialData + arbitrary();","var data=").is_err());
        assert!(embedded_json("var data=[], specialDataExtra = {};","var data=").is_err());
        assert!(embedded_json("var data=[], specialData = arbitrary();","var data=").is_err());
        assert!(embedded_json("var data=[] trailing","var data=").is_err());
        assert!(asset("https://attacker.test/cover.jpg").is_none());
        assert!(asset("https://user@imge.kugou.com/cover.jpg").is_none());
    }

    #[test]
    fn kugou_embedded_data_accepts_official_following_declarator() {
        let official_boundary = "var data=[{\"name\":\"official\"}],\n\tspecialData = {\n\tspecialId :\"3823475\"\n};\nvar specialInfo = {\"name\":\"playlist\"};";
        assert_eq!(embedded_json(official_boundary,"var data=").unwrap()[0]["name"],"official");
        assert_eq!(embedded_json(official_boundary,"var specialInfo =").unwrap()["name"],"playlist");
    }

    #[test]
    fn kugou_stream_carries_no_account_credentials_to_cdn() {
        // The media DTO contains only the validated URL and public Referer;
        // neither account cookies nor response-provided headers are inherited.
        let response = json!({"url":"https://sharefs.kugou.com/audio.mp3?media_signature=public_fixture",
            "cookie":"account_cookie_must_not_leave_metadata_request", "headers":{"Cookie":"secret"},
            "timeLength":191,"fileSize":3062589,"bitRate":128,"extName":"mp3",
            "extra":{"128filesize":3062589,"128timelength":191000}});
        let stream = parse_stream_response(&response,191.0).unwrap();
        assert!(stream.cookie.is_none()); assert!(stream.extra_headers.is_empty()); assert!(stream.fallback_urls.is_empty());
        assert_eq!(stream.referer,REFERER); assert!(!stream.is_trial);
        assert_eq!(stream.nominal_bitrate_kbps,128);
        let serialized = serde_json::to_string(&stream).unwrap();
        assert!(!serialized.contains("account_cookie")); assert!(!serialized.contains("secret"));
        for invalid in ["https://attacker.test/song.mp3", "https://kugou.com.attacker.test/song.mp3", "https://user@sharefs.kugou.com/song.mp3", "file:///private/song.mp3"] {
            let mut value=response.clone(); value["url"]=json!(invalid); assert!(parse_stream_response(&value,191.0).is_err());
        }
    }

    #[test]
    fn kugou_stream_retains_trial_limits_and_official_playback_restrictions() {
        let hash="0123456789ABCDEF0123456789ABCDEF";
        let mut response=json!({"status":1,"hash":hash,"ctype":1009,"url":"https://sharefs.kugou.com/song.mp3",
            "timeLength":60,"fileSize":1000000,"extra":{"128filesize":3062589,"128timelength":191000}});
        assert!(validate_song_info(&response,hash).is_ok());
        assert!(parse_stream_response(&response,0.0).unwrap().is_trial);
        response["timeLength"]=json!(191); response["fileSize"]=json!(3062589);
        assert!(!parse_stream_response(&response,191.0).unwrap().is_trial);
        for restricted in 1000..=1004 { response["ctype"]=json!(restricted); assert!(validate_song_info(&response,hash).is_err()); }
        response["ctype"]=json!(1009); response["hash"]=json!("11111111111111111111111111111111");
        assert!(validate_song_info(&response,hash).is_err());
        response["hash"]=json!(hash); response["status"]=json!(0);
        assert!(validate_song_info(&response,hash).is_err());
    }

    #[test]
    fn kugou_auto_fallback_classifies_only_known_restrictions() {
        let hash="0123456789ABCDEF0123456789ABCDEF";
        let valid=json!({"status":1,"hash":hash,"ctype":1009,"url":"https://sharefs.kugou.com/song.mp3",
            "timeLength":191,"fileSize":3062589,"bitRate":128,"extName":"mp3",
            "extra":{"128filesize":3062589,"128timelength":191000}});
        assert!(matches!(classify_kugou_song_info(&valid,hash,191.0).status,NativePlaybackStatus::Complete));

        let mut trial=valid.clone(); trial["is_trial"]=json!(true);
        let restricted=classify_kugou_song_info(&trial,hash,191.0);
        assert!(matches!(restricted.status,NativePlaybackStatus::Restricted(_)));
        assert!(restricted.stream.is_some_and(|stream|stream.is_trial));

        let mut short=valid.clone(); short["timeLength"]=json!(188);
        assert!(matches!(classify_kugou_song_info(&short,hash,191.0).status,NativePlaybackStatus::Restricted(_)));

        let mut unknown=valid.clone(); unknown["status"]=json!(0);
        assert!(matches!(classify_kugou_song_info(&unknown,hash,191.0).status,NativePlaybackStatus::Uncertain(_)));
        assert!(matches!(classify_kugou_song_info(&json!({}),hash,191.0).status,NativePlaybackStatus::OtherError(_)));
        assert!(matches!(classify_kugou_song_info(&json!({"status":"invalid"}),hash,191.0).status,NativePlaybackStatus::OtherError(_)));

        let mut trial_without_url=valid.clone();
        trial_without_url["is_trial"]=json!(true);
        trial_without_url["url"]=json!("");
        let missing_stream=classify_kugou_song_info(&trial_without_url,hash,191.0);
        assert!(matches!(missing_stream.status,NativePlaybackStatus::Restricted(_)));
        assert!(missing_stream.stream.is_none());
    }

    #[test]
    fn kugou_trial_requires_explicit_flag_or_actual_duration_difference() {
        let hash="0123456789ABCDEF0123456789ABCDEF";
        let response=json!({"status":1,"hash":hash,"ctype":1009,"url":"https://sharefs.kugou.com/song.mp3",
            "timeLength":191,"fileSize":1000000,"bitRate":128,"extName":"mp3",
            "extra":{"128filesize":3062589,"128timelength":191000}});
        assert!(!parse_stream_response(&response,191.0).unwrap().is_trial);
        let classified=classify_kugou_song_info(&response,hash,191.0);
        assert!(matches!(classified.status,NativePlaybackStatus::Complete));
        assert!(!classified.stream.unwrap().is_trial);
        let mut exact_two_seconds=response.clone();
        exact_two_seconds["timeLength"]=json!(189);
        assert!(!parse_stream_response(&exact_two_seconds,191.0).unwrap().is_trial);
        assert!(matches!(classify_kugou_song_info(&exact_two_seconds,hash,191.0).status,NativePlaybackStatus::Complete));
        let mut more_than_two_seconds=response.clone();
        more_than_two_seconds["timeLength"]=json!(188.9);
        assert!(parse_stream_response(&more_than_two_seconds,191.0).unwrap().is_trial);
        assert!(matches!(classify_kugou_song_info(&more_than_two_seconds,hash,191.0).status,NativePlaybackStatus::Restricted(_)));
        let mut explicit_trial=response;
        explicit_trial["is_trial"]=json!(true);
        assert!(parse_stream_response(&explicit_trial,191.0).unwrap().is_trial);
        assert!(matches!(classify_kugou_song_info(&explicit_trial,hash,191.0).status,NativePlaybackStatus::Restricted(_)));
    }

    #[tokio::test]
    #[ignore = "live anonymous first-party KuGou catalogue/search/lyrics only; no login or secret output"]
    async fn kugou_anonymous_catalogue_smoke() {
        let home=fetch_home_page_data(None).await.expect("official KuGou home");
        assert!(!home.home_sections.is_empty()); assert!(!home.browse_sections.is_empty()); assert!(!home.playlists.is_empty());
        let (_,_,_,songs)=search_catalog("hello",None).await.expect("official KuGou song search"); assert!(!songs.is_empty());
        let card=&home.playlists[0]; let detail=fetch_container_detail(&card.kind,&card.id,None).await.expect("official KuGou playlist detail"); assert!(!detail.tracks.is_empty());
        let chart=home.home_sections.iter().flat_map(|s|s.items.iter()).find(|c|c.kind=="kg-toplist").expect("official KuGou chart");
        let ranking=fetch_container_detail(&chart.kind,&chart.id,None).await.expect("official KuGou chart tracks"); assert!(!ranking.tracks.is_empty());
        let lyric=fetch_lyrics_by_id("kg:F3F8348E72BA6CFA125AE05686C0343D").await; assert!(lyric.is_some());
        println!("KuGou anonymous: {} home sections, {} browse sections, {} playlists, {} search songs, {} playlist tracks, {} chart tracks, lyrics present",home.home_sections.len(),home.browse_sections.len(),home.playlists.len(),songs.len(),detail.tracks.len(),ranking.tracks.len());
    }

    #[tokio::test]
    #[ignore = "live anonymous first-party KuGou free stream metadata/range only; never prints signed URL"]
    async fn kugou_anonymous_free_stream_smoke() {
        let stream=resolve_song_stream("kg:F3F8348E72BA6CFA125AE05686C0343D",None).await.expect("official KuGou free track stream");
        let mut response=HTTP.get(&stream.url).header(header::REFERER,REFERER).header(header::RANGE,"bytes=0-31").send().await.expect("official KuGou audio range");
        assert!(response.status().is_success());
        let chunk=response.chunk().await.expect("audio range body").expect("audio bytes"); assert!(!chunk.is_empty());
        println!("KuGou free stream: HTTP {}, {} kbps, trial={}; audio bytes received",response.status().as_u16(),stream.nominal_bitrate_kbps,stream.is_trial);
    }
}
