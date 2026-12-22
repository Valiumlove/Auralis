//! Shared policy and cache for opt-in automatic audio-source fallback.
use crate::backends::ResolvedAudioStream;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) fn redact_log_urls(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    if ["cookie", "authorization", "token", "music_u", "qm_keyst", "p_skey", "sessionid"]
        .iter().any(|key| lower.contains(key)) {
        return "<sensitive diagnostic omitted>".into();
    }
    static URL_RE: OnceLock<regex::Regex> = OnceLock::new();
    let regex = URL_RE.get_or_init(|| regex::Regex::new(r"https?://\S+").expect("static URL regex"));
    regex.replace_all(value, "<url>").into_owned()
}

pub const PER_SOURCE_BUDGET: Duration = Duration::from_secs(6);
pub const CHAIN_BUDGET: Duration = Duration::from_secs(15);
const POSITIVE_TTL: Duration = Duration::from_secs(20 * 60);
const NEGATIVE_TTL: Duration = Duration::from_secs(3 * 60);
const MAX_DURATION_DELTA_SEC: f64 = 3.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativePlaybackStatus { Complete, Restricted(String), Uncertain(String), OtherError(String) }

#[derive(Clone, Debug)]
pub struct NativePlaybackResolution { pub stream: Option<ResolvedAudioStream>, pub status: NativePlaybackStatus }
impl NativePlaybackResolution {
    pub fn complete(stream: ResolvedAudioStream) -> Self { Self { stream: Some(stream), status: NativePlaybackStatus::Complete } }
    pub fn restricted(reason: impl Into<String>, stream: Option<ResolvedAudioStream>) -> Self { Self { stream, status: NativePlaybackStatus::Restricted(reason.into()) } }
    pub fn uncertain(reason: impl Into<String>) -> Self { Self { stream: None, status: NativePlaybackStatus::Uncertain(reason.into()) } }
    pub fn other_error(reason: impl Into<String>) -> Self { Self { stream: None, status: NativePlaybackStatus::OtherError(reason.into()) } }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AutoFallbackSettings {
    pub enabled: bool,
    pub enabled_backends: Vec<String>,
    pub include_kugou_uncertain: bool,
    pub source_priority: Vec<String>,
    pub preferred_quality: String,
}
impl Default for AutoFallbackSettings {
    fn default() -> Self { Self { enabled: false, enabled_backends: Vec::new(), include_kugou_uncertain: false, source_priority: Vec::new(), preferred_quality: "320k".into() } }
}
impl AutoFallbackSettings {
    pub fn allows_backend(&self, platform: &str) -> bool { self.enabled && matches!(platform, "netease" | "qqmusic" | "kugou") && self.enabled_backends.iter().any(|b| b == platform) }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FallbackTrack { pub platform: String, pub title: String, pub artist: String, pub album: String, pub duration_sec: f64, pub song_id: String }
impl FallbackTrack {
    pub fn request_json(&self, quality: &str) -> serde_json::Value {
        let id = match self.song_id.split_once(':') {
            Some(("ne" | "qq" | "kg", id)) => id, _ => &self.song_id,
        };
        // Aliases carry the same six allowed metadata values for LX compatibility.
        let metadata = serde_json::json!({"name": self.title, "artist": self.artist, "singer": self.artist,
            "album": self.album, "albumName": self.album, "interval": self.duration_sec,
            "id": id, "songId": id, "songmid": id, "hash": id});
        serde_json::json!({"platform": self.platform, "musicInfo": metadata, "song": metadata, "id": id, "quality": quality})
    }
}

#[derive(Clone, Debug)]
pub struct FallbackCandidate { pub stream: ResolvedAudioStream, pub duration_sec: Option<f64>, pub is_trial: bool }
#[derive(Clone, Debug)]
pub struct FallbackResult { pub stream: ResolvedAudioStream, pub source_id: String }
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct CacheKey { platform: String, song_id: String, source_id: Option<String>, quality: String }
#[derive(Clone, Debug)]
struct CacheValue { result: Option<FallbackResult>, expires: Instant }
#[derive(Default)]
struct FallbackCache(Mutex<HashMap<CacheKey, CacheValue>>);
impl FallbackCache {
    fn get(&self, key: &CacheKey) -> Option<Option<FallbackResult>> {
        let mut guard = self.0.lock().ok()?; let value = guard.get(key)?.clone();
        if value.expires <= Instant::now() { guard.remove(key); None } else { Some(value.result) }
    }
    fn put(&self, key: CacheKey, result: Option<FallbackResult>) {
        if let Ok(mut guard) = self.0.lock() {
            let now = Instant::now();
            guard.retain(|_, value| value.expires > now);
            if let Some(oldest) = guard.iter().filter(|_| guard.len() >= 512).min_by_key(|(_, value)| value.expires).map(|(key, _)| key.clone()) { guard.remove(&oldest); }
            let ttl = if result.is_some() { POSITIVE_TTL } else { NEGATIVE_TTL }; guard.insert(key, CacheValue { result, expires: now + ttl });
        }
    }
}
static CACHE: OnceLock<FallbackCache> = OnceLock::new();
fn cache() -> &'static FallbackCache { CACHE.get_or_init(FallbackCache::default) }

pub fn should_attempt(settings: &AutoFallbackSettings, platform: &str, status: &NativePlaybackStatus) -> bool {
    if !settings.allows_backend(platform) { return false; }
    match status {
        NativePlaybackStatus::Restricted(_) => true,
        NativePlaybackStatus::Uncertain(_) => platform == "kugou" && settings.include_kugou_uncertain,
        NativePlaybackStatus::Complete | NativePlaybackStatus::OtherError(_) => false,
    }
}

#[derive(Clone, Debug)]
struct FallbackSource { id: String, name: String, platform: Option<String>, revision: String }

fn declared_platform(metadata: &super::SourceMetadata, backend: &str) -> Option<String> {
    if !metadata.capabilities.contains(&super::SourceCapability::GetSongUrl) { return None; }
    let aliases: &[&str] = match backend {
        "netease" => &["netease", "wy"], "qqmusic" => &["qqmusic", "tx", "qq"],
        "kugou" => &["kugou", "kg"], _ => return None,
    };
    aliases.iter().find_map(|platform| metadata.platforms.get(*platform).and_then(|declaration| {
        let action = match metadata.kind { super::SourceKind::LxMusic => "musicUrl", super::SourceKind::Auralis => "get_song_url" };
        declaration.actions.iter().any(|value| value == action).then(|| (*platform).to_string())
    }))
}

#[cfg(test)]
fn resolve_candidates<C, P>(track: &FallbackTrack, settings: &AutoFallbackSettings, sources: &[FallbackSource], cache: &FallbackCache,
    call: C, probe: P, cancelled: &AtomicBool) -> Result<FallbackResult, String>
where C: FnMut(&str, serde_json::Value, Duration, &AtomicBool) -> Result<FallbackCandidate, String>,
      P: FnMut(&str, &ResolvedAudioStream, Duration, &AtomicBool) -> Result<(), String> {
    resolve_candidates_with_budget(track, settings, sources, cache, call, probe, (cancelled, CHAIN_BUDGET))
}

fn bounded_chain_budget(requested: Duration) -> Duration { requested.min(CHAIN_BUDGET) }

fn is_definitive_source_rejection(error: &str) -> bool {
    // Keep transient worker/network failures and unknown script errors retryable.
    // Only fixed adapter results with explicit absence or duration evidence are
    // safe to retain as a failure of every candidate for this track.
    matches!(error, "音源未返回有效播放地址" | "实际音频时长不匹配，可能为试听片段")
}

fn resolve_candidates_with_budget<C, P>(track: &FallbackTrack, settings: &AutoFallbackSettings, sources: &[FallbackSource], cache: &FallbackCache,
    mut call: C, mut probe: P, control: (&AtomicBool, Duration)) -> Result<FallbackResult, String>
where C: FnMut(&str, serde_json::Value, Duration, &AtomicBool) -> Result<FallbackCandidate, String>,
      P: FnMut(&str, &ResolvedAudioStream, Duration, &AtomicBool) -> Result<(), String> {
    let (cancelled, budget) = control;
    if !settings.allows_backend(&track.platform) { return Err("自动换源未对当前平台启用".into()); }
    if cancelled.load(Ordering::Acquire) { return Err("自动换源请求已取消".into()); }
    for source in sources.iter().filter(|source| source.platform.is_none()) {
        crate::logger::info("auto-fallback", &format!(
            "skip platform={} song_id={} source={} reason=platform-not-declared-or-unsupported",
            track.platform, track.song_id, source.name,
        ));
    }
    let source_fingerprint = sources.iter().filter(|source| source.platform.is_some())
        .map(|source| format!("{}:{}", source.id, source.revision)).collect::<Vec<_>>().join(",");
    let negative_key = CacheKey { platform: track.platform.clone(), song_id: track.song_id.clone(), source_id: None, quality: format!("{}:{source_fingerprint}", settings.preferred_quality) };
    if let Some(cached) = cache.get(&negative_key) {
        crate::logger::info("auto-fallback", &format!(
            "cache platform={} song_id={} kind={}", track.platform, track.song_id,
            if cached.is_some() { "positive-hit" } else { "negative-hit" },
        ));
        return cached.ok_or_else(|| "备用音源近期均解析失败，请稍后重试".into());
    }
    let deadline = Instant::now() + bounded_chain_budget(budget);
    let mut errors = Vec::new();
    let candidate_count = sources.iter().filter(|source| source.platform.is_some()).count();
    let mut definitive_rejections = 0;
    for source in sources.iter().filter(|source| source.platform.is_some()) {
        if cancelled.load(Ordering::Acquire) { return Err("自动换源请求已取消".into()); }
        let remaining = deadline.saturating_duration_since(Instant::now()); if remaining.is_zero() { errors.push("总解析预算已用尽".into()); break; }
        let source_deadline = Instant::now() + PER_SOURCE_BUDGET.min(remaining);
        let key = CacheKey { platform: track.platform.clone(), song_id: track.song_id.clone(), source_id: Some(format!("{}:{}", source.id, source.revision)), quality: settings.preferred_quality.clone() };
        if let Some(cached) = cache.get(&key) {
            match cached {
                Some(result) => return Ok(result),
                None => {
                    crate::logger::info("auto-fallback", &format!("skip platform={} song_id={} source={} reason=cached-source-rejection", track.platform, track.song_id, source.name));
                    errors.push(format!("{}: 近期音频校验失败，已跳过", source.name));
                    continue;
                }
            }
        }
        let timeout = source_deadline.saturating_duration_since(Instant::now());
        let mut request = track.request_json(&settings.preferred_quality);
        request["platform"] = serde_json::json!(source.platform);
        crate::logger::info("auto-fallback", &format!(
            "try platform={} song_id={} source={} budget_ms={}",
            track.platform, track.song_id, source.name, timeout.as_millis(),
        ));
        let candidate = match call(&source.id, request, timeout, cancelled) {
            Ok(candidate) => candidate, Err(error) => {
                if is_definitive_source_rejection(&error) { definitive_rejections += 1; }
                let reason = redact_log_urls(&error);
                crate::logger::warn("auto-fallback", &format!(
                    "reject platform={} song_id={} source={} reason={reason}",
                    track.platform, track.song_id, source.name,
                ));
                errors.push(format!("{}: {reason}", source.name)); continue;
            }
        };
        if cancelled.load(Ordering::Acquire) { return Err("自动换源请求已取消".into()); }
        if candidate.is_trial || candidate.stream.is_trial {
            definitive_rejections += 1;
            crate::logger::warn("auto-fallback", &format!("reject platform={} song_id={} source={} reason=trial", track.platform, track.song_id, source.name));
            errors.push(format!("{}: 返回试听片段", source.name)); continue;
        }
        if track.duration_sec > 0.0 && candidate.duration_sec.is_some_and(|duration| !duration.is_finite() || duration <= 0.0 || (duration - track.duration_sec).abs() > MAX_DURATION_DELTA_SEC) {
            definitive_rejections += 1;
            crate::logger::warn("auto-fallback", &format!("reject platform={} song_id={} source={} reason=duration-mismatch", track.platform, track.song_id, source.name));
            errors.push(format!("{}: 音频时长不匹配", source.name)); continue;
        }
        let remaining = deadline.saturating_duration_since(Instant::now()); if remaining.is_zero() { errors.push("总解析预算已用尽".into()); break; }
        let probe_budget = source_deadline.saturating_duration_since(Instant::now()).min(remaining);
        if probe_budget.is_zero() { errors.push(format!("{}: 单个音源六秒预算已用尽", source.name)); continue; }
        if let Err(error) = probe(&source.id, &candidate.stream, probe_budget, cancelled) {
            if is_definitive_source_rejection(&error) { definitive_rejections += 1; }
            let reason = redact_log_urls(&error);
            crate::logger::warn("auto-fallback", &format!("reject platform={} song_id={} source={} reason={reason}", track.platform, track.song_id, source.name));
            errors.push(format!("{}: {reason}", source.name)); continue;
        }
        if cancelled.load(Ordering::Acquire) { return Err("自动换源请求已取消".into()); }
        if Instant::now() >= source_deadline || Instant::now() >= deadline { errors.push(format!("{}: 单个音源六秒预算已用尽", source.name)); continue; }
        let result = FallbackResult { stream: candidate.stream, source_id: source.id.clone() };
        cache.put(key, Some(result.clone()));
        crate::logger::info("auto-fallback", &format!("selected platform={} song_id={} source={}", track.platform, track.song_id, source.name));
        return Ok(result);
    }
    if cancelled.load(Ordering::Acquire) { return Err("自动换源请求已取消".into()); }
    // Budget exhaustion may leave later sources untried. A timeout, busy worker
    // or unknown failure also says nothing about the next immediate attempt.
    if candidate_count > 0 && definitive_rejections == candidate_count {
        cache.put(negative_key, None);
    }
    crate::logger::warn("auto-fallback", &format!("failed platform={} song_id={} attempted_sources={}", track.platform, track.song_id, errors.len()));
    Err(if errors.is_empty() { "没有已启用且声明支持当前平台的自定义音源".into() } else { format!("自动换源失败：{}", errors.join("；")) })
}

pub fn resolve_with_manager(track: &FallbackTrack, settings: &AutoFallbackSettings, manager: &super::SourceManager, cancelled: Arc<AtomicBool>) -> Result<FallbackResult, String> {
    resolve_with_manager_budget(track, settings, manager, cancelled, CHAIN_BUDGET)
}

pub fn reject_cached_source(track: &FallbackTrack, source_id: &str, manager: &super::SourceManager, quality: &str) -> Result<(), String> {
    let source = manager.get(source_id)?;
    let key = CacheKey { platform: track.platform.clone(), song_id: track.song_id.clone(),
        source_id: Some(format!("{}:{}", source.id, source.revision)), quality: quality.to_string() };
    cache().put(key, None);
    Ok(())
}

pub fn resolve_with_manager_budget(track: &FallbackTrack, settings: &AutoFallbackSettings, manager: &super::SourceManager, cancelled: Arc<AtomicBool>, budget: Duration) -> Result<FallbackResult, String> {
    let started = Instant::now();
    let sources = manager.list().map_err(|_| "读取自定义音源失败".to_string())?;
    let mut ordered = Vec::new();
    for id in &settings.source_priority { if let Some(source) = sources.iter().find(|s| s.id == *id && s.enabled && !ordered.iter().any(|entry: &super::InstalledSource| entry.id == s.id)) { ordered.push(source.clone()); } }
    for source in sources.iter().filter(|s| s.enabled) { if !ordered.iter().any(|entry| entry.id == source.id) { ordered.push(source.clone()); } }
    let sources = ordered.into_iter().map(|source| FallbackSource { id: source.id.clone(), name: source.metadata.name.clone(), platform: declared_platform(&source.metadata, &track.platform), revision: source.revision.clone() }).collect::<Vec<_>>();
    resolve_candidates_with_budget(track, settings, &sources, cache(),
        |id, params, timeout, _| {
            let value = manager.call_with_timeout_and_cancel(id, super::SourceCapability::GetSongUrl, params, timeout, Arc::clone(&cancelled))?;
            super::SourceAdapter::fallback_candidate_from_result(&value)
        },
        |id, stream, timeout, _| super::SourceAdapter::probe_fallback_stream(manager, id, track, stream, &settings.preferred_quality, timeout, Arc::clone(&cancelled)),
        (&cancelled, bounded_chain_budget(budget).saturating_sub(started.elapsed())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_logs_redact_signed_urls_and_credentials() {
        assert_eq!(redact_log_urls("rejected https://audio.example/a?key=secret"), "rejected <url>");
        for error in ["Cookie: secret", "Authorization: Bearer secret", "token=secret", "MUSIC_U=secret"] {
            assert_eq!(redact_log_urls(error), "<sensitive diagnostic omitted>");
        }
    }
    fn settings() -> AutoFallbackSettings { AutoFallbackSettings { enabled: true, enabled_backends: vec!["netease".into(), "qqmusic".into(), "kugou".into()], ..Default::default() } }
    fn track(platform: &str, id: &str) -> FallbackTrack { FallbackTrack { platform: platform.into(), title: "Song".into(), artist: "Artist".into(), album: "Album".into(), duration_sec: 180.0, song_id: id.into() } }
    fn source(id: &str, platform: bool) -> FallbackSource { FallbackSource { id: id.into(), name: id.into(), platform: platform.then(|| "netease".into()), revision: "test".into() } }
    fn candidate(duration_sec: Option<f64>, is_trial: bool) -> FallbackCandidate {
        FallbackCandidate { stream: ResolvedAudioStream { url: "https://audio.example/song.mp3".into(), file_ext: "mp3".into(), quality_label: "320k".into(), ..Default::default() }, duration_sec, is_trial }
    }
    #[test]
    fn restricted_only_and_kugou_uncertain_opt_in() {
        let mut settings = AutoFallbackSettings { enabled: true, enabled_backends: vec!["netease".into(), "qqmusic".into(), "kugou".into()], ..Default::default() };
        assert!(should_attempt(&settings, "netease", &NativePlaybackStatus::Restricted("trial".into())));
        assert!(!should_attempt(&settings, "netease", &NativePlaybackStatus::Uncertain("unknown".into())));
        assert!(!should_attempt(&settings, "kugou", &NativePlaybackStatus::Uncertain("unknown".into())));
        settings.include_kugou_uncertain = true;
        assert!(should_attempt(&settings, "kugou", &NativePlaybackStatus::Uncertain("unknown".into())));
        assert!(!should_attempt(&settings, "bilibili", &NativePlaybackStatus::Uncertain("403".into())));
        assert!(!should_attempt(&settings, "qqmusic", &NativePlaybackStatus::OtherError("network".into())));
    }
    #[test]
    fn native_complete_network_timeout_login_and_unclassified_qq_errors_never_trigger_sources() {
        let settings = settings();
        let statuses = [NativePlaybackStatus::Complete,
            NativePlaybackStatus::OtherError("network error".into()),
            NativePlaybackStatus::OtherError("timeout".into()),
            NativePlaybackStatus::OtherError("login expired".into()),
            NativePlaybackStatus::OtherError("QQ parsing swallowed an error".into())];
        let mut calls = 0;
        for status in &statuses {
            if should_attempt(&settings, "qqmusic", status) { calls += 1; }
        }
        assert_eq!(calls, 0);
    }
    #[test]
    fn request_whitelist_excludes_credentials() {
        let track = FallbackTrack { platform: "qqmusic".into(), title: "title".into(), artist: "artist".into(), album: "album".into(), duration_sec: 100.0, song_id: "42".into() };
        let value = track.request_json("320k");
        assert_eq!(value.as_object().map(|o| o.len()), Some(5)); assert!(value.get("cookie").is_none()); assert!(value.get("token").is_none());
        let info = value["musicInfo"].as_object().unwrap();
        assert!(info.keys().all(|key| ["name", "artist", "singer", "album", "albumName", "interval", "id", "songId", "songmid", "hash"].contains(&key.as_str())));
    }

    #[test]
    fn restricted_audio_resolves_through_first_usable_declared_source() {
        let cache = FallbackCache::default(); let settings = settings(); let track = track("netease", "native-1");
        let sources = vec![source("unsupported", false), source("first", true)]; let mut calls = Vec::new();
        let result = resolve_candidates(&track, &settings, &sources, &cache,
            |id, request, timeout, _| { calls.push(id.to_owned()); assert!(timeout <= PER_SOURCE_BUDGET); assert_eq!(request["platform"], "netease"); assert!(request.get("cookie").is_none()); assert!(request.get("token").is_none()); Ok(candidate(Some(181.0), false)) },
            |id, _, timeout, _| { assert_eq!(id, "first"); assert!(timeout <= PER_SOURCE_BUDGET); Ok(()) }, &AtomicBool::new(false)).unwrap();
        assert_eq!(calls, ["first"]); assert_eq!(result.source_id, "first");
    }

    #[test]
    fn trial_or_duration_mismatch_is_rejected_before_next_source() {
        let cache = FallbackCache::default(); let settings = settings(); let track = track("qqmusic", "native-2");
        let sources = vec![source("trial", true), source("short", true), source("usable", true)]; let mut calls = Vec::new();
        let result = resolve_candidates(&track, &settings, &sources, &cache,
            |id, _, _, _| { calls.push(id.to_owned()); Ok(match id { "trial" => candidate(Some(180.0), true), "short" => candidate(Some(176.0), false), _ => candidate(Some(180.0), false) }) },
            |id, _, _, _| { assert_eq!(id, "usable"); Ok(()) }, &AtomicBool::new(false)).unwrap();
        assert_eq!(calls, ["trial", "short", "usable"]); assert_eq!(result.source_id, "usable");
    }

    #[test]
    fn transient_and_unknown_failures_continue_and_allow_immediate_recovery() {
        // A timeout used to cache the whole chain for three minutes. Neither
        // call nor probe failures may suppress a source that has recovered.
        for probe_failure in [false, true] {
            for reason in ["timeout", "音源进程超时或意外退出（已隔离）",
                "音源繁忙，请稍后重试", "音源网络请求失败或超时", "未知音源错误"] {
                let cache = FallbackCache::default(); let settings = settings();
                let track = track("kugou", "transient-recovery");
                let sources = [source("first", true), source("second", true)];
                let mut calls = 0;
                let first = resolve_candidates(&track, &settings, &sources, &cache,
                    |_, _, timeout, _| {
                        assert!(timeout <= PER_SOURCE_BUDGET); calls += 1;
                        if probe_failure { Ok(candidate(Some(180.0), false)) } else { Err(reason.into()) }
                    },
                    |_, _, _, _| Err(reason.into()), &AtomicBool::new(false));
                assert!(first.unwrap_err().contains(reason)); assert_eq!(calls, 2);
                let mut recovered_calls = 0;
                let recovered = resolve_candidates(&track, &settings, &sources, &cache,
                    |_, _, _, _| { recovered_calls += 1; Ok(candidate(Some(180.0), false)) },
                    |_, _, _, _| Ok(()), &AtomicBool::new(false)).unwrap();
                assert_eq!(recovered_calls, 1); assert_eq!(recovered.source_id, "first");
            }
        }
    }

    #[test]
    fn a_chain_with_untried_candidates_is_not_negative_cached() {
        let cache = FallbackCache::default(); let settings = settings();
        let track = track("netease", "unfinished-chain");
        let sources = [source("trial", true), source("recovered", true)];
        let mut first_calls = Vec::new();
        let first = resolve_candidates_with_budget(&track, &settings, &sources, &cache,
            |id, _, timeout, _| {
                first_calls.push(id.to_owned()); std::thread::sleep(timeout);
                Ok(candidate(Some(180.0), true))
            },
            |_, _, _, _| panic!("trial results must not be probed"),
            (&AtomicBool::new(false), Duration::from_millis(40)));
        assert!(first.unwrap_err().contains("总解析预算已用尽"));
        assert_eq!(first_calls, ["trial"]);
        let mut retry_calls = Vec::new();
        let recovered = resolve_candidates(&track, &settings, &sources, &cache,
            |id, _, _, _| { retry_calls.push(id.to_owned()); Ok(candidate(Some(180.0), id == "trial")) },
            |_, _, _, _| Ok(()), &AtomicBool::new(false)).unwrap();
        assert_eq!(retry_calls, ["trial", "recovered"]);
        assert_eq!(recovered.source_id, "recovered");
    }

    #[test]
    fn all_definitive_rejections_are_still_negative_cached() {
        let cache = FallbackCache::default(); let settings = settings();
        let track = track("qqmusic", "definitive-rejections");
        let sources = [source("empty", true), source("trial", true),
            source("metadata-short", true), source("actual-short", true)];
        let mut calls = Vec::new(); let mut probes = Vec::new();
        let first = resolve_candidates(&track, &settings, &sources, &cache,
            |id, _, _, _| {
                calls.push(id.to_owned());
                match id {
                    "empty" => Err("音源未返回有效播放地址".into()),
                    "trial" => Ok(candidate(Some(180.0), true)),
                    "metadata-short" => Ok(candidate(Some(30.0), false)),
                    _ => Ok(candidate(None, false)),
                }
            },
            |id, _, _, _| { probes.push(id.to_owned()); Err("实际音频时长不匹配，可能为试听片段".into()) },
            &AtomicBool::new(false));
        assert!(first.unwrap_err().contains("自动换源失败"));
        assert_eq!(calls, ["empty", "trial", "metadata-short", "actual-short"]);
        assert_eq!(probes, ["actual-short"]);
        let second = resolve_candidates(&track, &settings, &sources, &cache,
            |_, _, _, _| panic!("definitive rejection cache should avoid another call"),
            |_, _, _, _| panic!("definitive rejection cache should avoid another probe"),
            &AtomicBool::new(false));
        assert!(second.unwrap_err().contains("近期均解析失败"));
    }

    #[test]
    fn successful_result_is_cached_per_platform_song_and_source() {
        let cache = FallbackCache::default(); let settings = settings();
        for (platform, id, source_id) in [("netease", "same-id", "ne-source"), ("qqmusic", "same-id", "qq-source")] {
            let sources = vec![source(source_id, true)]; let current = track(platform, id);
            let result = resolve_candidates(&current, &settings, &sources, &cache,
                |_, _, _, _| Ok(candidate(Some(180.0), false)), |_, _, _, _| Ok(()), &AtomicBool::new(false)).unwrap();
            assert_eq!(result.source_id, source_id);
        }
        let same = track("netease", "same-id"); let mut called = false;
        let cached = resolve_candidates(&same, &settings, &[source("ne-source", true)], &cache,
            |_, _, _, _| { called = true; Err("should hit cache".into()) }, |_, _, _, _| Ok(()), &AtomicBool::new(false)).unwrap();
        assert!(!called); assert_eq!(cached.source_id, "ne-source");
    }

    #[test]
    fn negative_cache_for_one_platform_does_not_suppress_another() {
        let cache = FallbackCache::default(); let settings = settings(); let same_id = "cross-platform-id";
        let ne_failed = resolve_candidates(&track("netease", same_id), &settings, &[source("ne", true)], &cache,
            |_, _, _, _| Err("音源未返回有效播放地址".into()), |_, _, _, _| Ok(()), &AtomicBool::new(false));
        assert!(ne_failed.is_err());
        let mut qq_called = false;
        let qq_result = resolve_candidates(&track("qqmusic", same_id), &settings, &[source("qq", true)], &cache,
            |_, _, _, _| { qq_called = true; Ok(candidate(Some(180.0), false)) },
            |_, _, _, _| Ok(()), &AtomicBool::new(false)).unwrap();
        assert!(qq_called); assert_eq!(qq_result.source_id, "qq");
    }

    #[test]
    fn canceled_fallback_does_not_start_an_source_call() {
        let cache = FallbackCache::default(); let settings = settings(); let sources = vec![source("one", true)];
        let cancelled = AtomicBool::new(true); let mut calls = 0;
        let result = resolve_candidates(&track("netease", "cancel"), &settings, &sources, &cache,
            |_, _, _, _| { calls += 1; Ok(candidate(Some(180.0), false)) },
            |_, _, _, _| Ok(()), &cancelled);
        assert!(result.unwrap_err().contains("已取消")); assert_eq!(calls, 0);
    }

    #[test]
    fn source_call_and_probe_share_one_six_second_budget() {
        let cache = FallbackCache::default(); let settings = settings(); let sources = vec![source("bounded", true)];
        let mut parse_timeout = Duration::ZERO; let mut probe_timeout = Duration::ZERO;
        let _ = resolve_candidates(&track("netease", "budget"), &settings, &sources, &cache,
            |_, _, timeout, _| { parse_timeout = timeout; Ok(candidate(Some(180.0), false)) },
            |_, _, timeout, _| { probe_timeout = timeout; Ok(()) }, &AtomicBool::new(false)).unwrap();
        assert!(parse_timeout <= PER_SOURCE_BUDGET && probe_timeout <= PER_SOURCE_BUDGET);
    }

    #[test]
    fn rejected_source_cache_skips_failed_audio_and_uses_next_source() {
        let cache = FallbackCache::default(); let settings = settings();
        let track = track("netease", "rejected-audio");
        let sources = [source("invalid", true), source("full", true)];
        let key = CacheKey { platform: track.platform.clone(), song_id: track.song_id.clone(),
            source_id: Some("invalid:test".into()), quality: settings.preferred_quality.clone() };
        cache.put(key.clone(), Some(FallbackResult { stream: candidate(None, false).stream, source_id: "invalid".into() }));
        cache.put(key, None);
        let mut called = Vec::new(); let mut probed = Vec::new();
        let result = resolve_candidates(&track, &settings, &sources, &cache,
            |id, _, _, _| { called.push(id.to_string()); Ok(candidate(Some(180.0), false)) },
            |id, _, _, _| { probed.push(id.to_string()); Ok(()) }, &AtomicBool::new(false)).unwrap();
        assert_eq!(result.source_id, "full");
        assert_eq!(called, ["full"]);
        assert_eq!(probed, ["full"]);
    }

    #[test]
    fn explicit_chain_budget_is_capped_and_exhaustion_stops_the_next_source() {
        assert_eq!(bounded_chain_budget(Duration::from_secs(90)), CHAIN_BUDGET);
        assert_eq!(bounded_chain_budget(Duration::from_secs(2)), Duration::from_secs(2));
        assert_eq!(bounded_chain_budget(Duration::ZERO), Duration::ZERO);
        let cache = FallbackCache::default(); let settings = settings();
        let sources = [source("one", true), source("two", true)];
        let budget = Duration::from_millis(40); let mut calls = 0;
        let started = Instant::now();
        let result = resolve_candidates_with_budget(&track("netease", "short-chain-budget"), &settings, &sources, &cache,
            |_, _, timeout, _| {
                calls += 1; assert!(timeout <= budget);
                std::thread::sleep(timeout); Err("mock timeout".into())
            },
            |_, _, _, _| panic!("timed out sources must not be probed"), (&AtomicBool::new(false), budget));
        assert!(result.unwrap_err().contains("总解析预算已用尽"));
        assert_eq!(calls, 1);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn total_chain_budget_stops_before_a_fourth_timed_out_source() {
        let cache = FallbackCache::default(); let settings = settings();
        let sources = [source("one", true), source("two", true), source("three", true), source("four", true)];
        let started = Instant::now(); let mut calls = 0; let mut last_budget = Duration::ZERO;
        let result = resolve_candidates(&track("netease", "chain-budget"), &settings, &sources, &cache,
            |_, _, timeout, _| { calls += 1; last_budget = timeout; std::thread::sleep(timeout); Err("mock timeout".into()) },
            |_, _, _, _| panic!("timed-out sources must not be probed"), &AtomicBool::new(false));
        assert!(result.unwrap_err().contains("总解析预算已用尽"));
        assert_eq!(calls, 3);
        assert!(last_budget <= Duration::from_secs(3));
        assert!(started.elapsed() < CHAIN_BUDGET + Duration::from_secs(1));
    }

    #[test]
    fn declarations_map_native_backends_and_exclude_undeclared_auralis() {
        let lx: super::super::SourceMetadata = serde_json::from_value(serde_json::json!({
            "name": "LX", "version": "1", "kind": "lx", "capabilities": ["get_song_url"],
            "platforms": {"wy": {"actions": ["musicUrl"]}, "tx": {"actions": ["musicUrl"]}, "kg": {"actions": ["musicUrl"]}}
        })).unwrap();
        for (backend, source_platform) in [("netease", "wy"), ("qqmusic", "tx"), ("kugou", "kg")] {
            assert_eq!(declared_platform(&lx, backend).as_deref(), Some(source_platform));
        }
        assert_eq!(declared_platform(&lx, "bilibili"), None);
        let mut native = lx; native.kind = super::super::SourceKind::Auralis;
        assert_eq!(declared_platform(&native, "netease"), None);
        native.platforms.get_mut("wy").unwrap().actions = vec!["get_song_url".into()];
        assert_eq!(declared_platform(&native, "netease").as_deref(), Some("wy"));
        native.platforms.clear();
        assert_eq!(declared_platform(&native, "netease"), None);
    }

    #[test]
    fn raw_source_ids_and_url_only_results_reach_media_duration_validation() {
        let cache = FallbackCache::default(); let settings = settings(); let track = track("qqmusic", "qq:raw-mid");
        let mut source = source("lx", true); source.platform = Some("tx".into());
        let mut probed = false;
        resolve_candidates(&track, &settings, &[source], &cache,
            |_, request, _, _| { assert_eq!(request["platform"], "tx"); assert_eq!(request["musicInfo"]["songmid"], "raw-mid"); Ok(candidate(None, false)) },
            |_, _, _, _| { probed = true; Ok(()) }, &AtomicBool::new(false)).unwrap();
        assert!(probed);
    }

    #[test]
    fn media_probe_failure_tries_next_source_and_cancel_never_populates_negative_cache() {
        let cache = FallbackCache::default(); let settings = settings(); let track = track("netease", "probe");
        let sources = [source("short-media", true), source("full", true)];
        let result = resolve_candidates(&track, &settings, &sources, &cache,
            |_, _, _, _| Ok(candidate(None, false)),
            |id, _, _, _| if id == "short-media" { Err("试听时长被拒绝".into()) } else { Ok(()) }, &AtomicBool::new(false)).unwrap();
        assert_eq!(result.source_id, "full");
        let cancelled = AtomicBool::new(false); let cancelled_track = track.clone();
        let result = resolve_candidates(&cancelled_track, &settings, &[source("cancel", true)], &cache,
            |_, _, _, flag| { flag.store(true, Ordering::Release); Err("cancelled".into()) },
            |_, _, _, _| Ok(()), &cancelled);
        assert!(result.unwrap_err().contains("已取消"));
        cancelled.store(false, Ordering::Release);
        assert!(resolve_candidates(&cancelled_track, &settings, &[source("cancel", true)], &cache,
            |_, _, _, _| Ok(candidate(Some(180.0), false)), |_, _, _, _| Ok(()), &cancelled).is_ok());
    }

    #[test]
    fn cache_expires_and_source_revision_changes_invalidate_failure() {
        let cache = FallbackCache::default(); let settings = settings(); let track = track("netease", "revision");
        let mut source = source("one", true);
        assert!(resolve_candidates(&track, &settings, &[source.clone()], &cache,
            |_, _, _, _| Err("音源未返回有效播放地址".into()), |_, _, _, _| Ok(()), &AtomicBool::new(false)).is_err());
        source.revision = "updated".into();
        assert!(resolve_candidates(&track, &settings, &[source], &cache,
            |_, _, _, _| Ok(candidate(Some(180.0), false)), |_, _, _, _| Ok(()), &AtomicBool::new(false)).is_ok());
        let key = CacheKey { platform: "netease".into(), song_id: "expired".into(), source_id: None, quality: "320k".into() };
        cache.0.lock().unwrap().insert(key.clone(), CacheValue { result: None, expires: Instant::now() - Duration::from_secs(1) });
        assert!(cache.get(&key).is_none());
    }
}
