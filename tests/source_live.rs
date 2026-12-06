//! Opt-in live test. Requires a freshly built Auralis.exe with source worker
//! support. Downloads the unchanged, pinned public LX script into a temporary
//! registry, never the user's profile. Third-party endpoints can stop working.
#![cfg(target_os = "windows")]
use am_light_lib::sources::{SourceAdapter, SourceCapability, SourceManager};
use serde_json::json;
use std::path::PathBuf;

static LIVE_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
struct LocalCache(Option<std::ffi::OsString>);
impl Drop for LocalCache {
    fn drop(&mut self) {
        match self.0.take() {
            Some(value) => std::env::set_var("LOCALAPPDATA", value),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }
}

struct TempRegistry(PathBuf);
impl Drop for TempRegistry {
    fn drop(&mut self) {
        let temp = std::env::temp_dir();
        if self.0.starts_with(&temp) && self.0.file_name().and_then(|s|s.to_str()).map(|s|s.starts_with("auralis-source-live-")).unwrap_or(false) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
#[ignore = "Set AURALIS_TEST_LX_FILE to an unchanged real LX script; builds isolated worker/registry without network"]
fn lx_real_file_worker_and_persistence() {
    let input = std::env::var_os("AURALIS_TEST_LX_FILE").expect("provide actual third-party script path");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = TempRegistry(std::env::temp_dir().join(format!("auralis-source-live-{}-{stamp}", std::process::id())));
    let manager = SourceManager::new(root.0.clone()).unwrap();
    let source = manager.install_file(&PathBuf::from(input), true).expect("real script initialization in sandbox worker");
    assert!(!source.metadata.name.is_empty());
    assert!(!source.metadata.capabilities.is_empty());
    manager.set_enabled(&source.id, false).unwrap();
    drop(manager);
    let reopened = SourceManager::new(root.0.clone()).unwrap();
    assert!(!reopened.get(&source.id).unwrap().enabled);
    reopened.remove(&source.id).unwrap();
    assert!(SourceManager::new(root.0.clone()).unwrap().list().unwrap().is_empty());
    println!("real local script worker initialization, disable/restart persistence and removal passed");
}

#[test]
#[ignore = "Uses real public third-party source/network; build Auralis first, then run --test source_live -- --ignored --nocapture"]
fn lx_live_install_search_resolve_and_persist() {
    let _guard = LIVE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = TempRegistry(std::env::temp_dir().join(format!("auralis-source-live-{}-{stamp}", std::process::id())));
    let _cache = LocalCache(std::env::var_os("LOCALAPPDATA"));
    std::env::set_var("LOCALAPPDATA", root.0.join("local-cache"));
    let manager = SourceManager::new(root.0.clone()).unwrap();
    let mut url = url::Url::parse("https://raw.githubusercontent.com/guoyue2010/lxmusic-/4b6ddafad26fed0b6cbe029a3cc8dcd7fd7e8cd7/").unwrap();
    url.path_segments_mut().unwrap().pop_if_empty().push("V260907").push("非常刀 v5.js");
    let source = manager.install_url(url.as_str(), true).expect("pinned real LX source installs");
    assert_eq!(source.metadata.name, "非常刀");
    assert!(source.metadata.capabilities.contains(&SourceCapability::Search));
    let results = manager.call(&source.id, SourceCapability::Search, json!({"platform":"kw","keyword":"欢乐颂 贝多芬","limit":1})).expect("real source search");
    let songs = results.as_array().expect("actual LX search returns song array");
    assert!(!songs.is_empty());
    let song = &songs[0];
    assert!(song.get("name").and_then(|v|v.as_str()).map(|v|!v.is_empty()).unwrap_or(false));
    let resolved = manager.call(&source.id, SourceCapability::GetSongUrl, json!({"platform":"kw","quality":"128k","musicInfo":song})).expect("real source musicUrl");
    let parsed = url::Url::parse(resolved.as_str().expect("LX musicUrl string")).unwrap();
    assert!(matches!(parsed.scheme(), "http"|"https"));
    let tracks = SourceAdapter::tracks_from_result(&source.id, "kw", &results).unwrap();
    let stream = SourceAdapter::stream_from_result(&resolved).unwrap();
    let media = SourceAdapter::cache_audio_with_manager(&manager, &tracks[0], &stream).expect("production broker downloads real audio");
    let bytes = std::fs::read(&media).unwrap();
    assert!(bytes.len() > 1024, "real media has audio bytes");
    assert!(bytes.starts_with(b"ID3") || bytes.starts_with(b"fLaC") || bytes.get(4..8)==Some(b"ftyp") || bytes.starts_with(&[0xff]), "audio signature");
    // This integration-test executable has its own native-player globals and
    // queue. It never replaces the queue in a running desktop application.
    use am_light_lib::native_player;
    let _ = am_light_lib::am_agent::init_process_com_security();
    native_player::set_saved_volume(0.05);
    struct PlaybackStop;
    impl Drop for PlaybackStop { fn drop(&mut self) { native_player::stop_and_clear(); } }
    let _playback = PlaybackStop;
    native_player::start_playback_file("plugin", Some((tracks.clone(), 0)), None, stream, media).expect("native MF/WASAPI starts real plugin song");
    std::thread::sleep(std::time::Duration::from_secs(2));
    let state = native_player::get_playback_state();
    assert!(native_player::last_error().is_none(), "native decoder reports no error: {:?}", native_player::last_error());
    assert!(state.active && state.position_sec > 0.1, "native playhead advances: status={}, pos={}", state.status, state.position_sec);
    assert_eq!(native_player::get_queue_tracks()[0].id, tracks[0].id);
    println!("native Media Foundation/WASAPI playback passed; position_sec={:.2}", state.position_sec);
    native_player::stop_and_clear();
    // Deliberately print no expiring media URL, cookies or API payload.
    println!("real source search, URL resolution and production media download passed; result_count={}, audio_bytes={}", songs.len(), bytes.len());
    manager.set_enabled(&source.id, false).unwrap();
    drop(manager);
    let reopened = SourceManager::new(root.0.clone()).unwrap();
    assert!(!reopened.get(&source.id).unwrap().enabled);
    assert!(reopened.call(&source.id, SourceCapability::Search, json!({})).is_err());
    reopened.set_enabled(&source.id, true).unwrap();
    reopened.set_active(Some(&source.id)).unwrap();
    assert_eq!(reopened.active().unwrap().as_deref(), Some(source.id.as_str()));
    reopened.remove(&source.id).unwrap();
    assert!(SourceManager::new(root.0.clone()).unwrap().list().unwrap().is_empty());
}

#[test]
#[ignore = "Real LX source and public cover network; isolated registry/cache"]
fn lx_live_search_and_cover() {
    let _guard = LIVE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = TempRegistry(std::env::temp_dir().join(format!("auralis-source-live-{}-{stamp}", std::process::id())));
    let _cache = LocalCache(std::env::var_os("LOCALAPPDATA"));
    std::env::set_var("LOCALAPPDATA", root.0.join("local-cache"));
    let manager = SourceManager::new(root.0.clone()).unwrap();
    let mut url = url::Url::parse("https://raw.githubusercontent.com/guoyue2010/lxmusic-/4b6ddafad26fed0b6cbe029a3cc8dcd7fd7e8cd7/").unwrap();
    url.path_segments_mut().unwrap().pop_if_empty().push("V260907").push("非常刀 v5.js");
    let source = manager.install_url(url.as_str(), true).expect("pinned real source installs");
    let results = manager.call(&source.id, SourceCapability::Search, json!({"platform":"qs","keyword":"晴天","page":1,"limit":1})).expect("real QS search");
    let tracks = SourceAdapter::tracks_from_result(&source.id, "qs", &results).unwrap();
    let artwork = tracks.first().and_then(|track| track.artwork_url.as_deref()).expect("real search has cover metadata");
    let bytes = SourceAdapter::fetch_cover_bytes_with_manager(&manager, artwork).expect("production broker fetches real cover");
    assert!(bytes.len() > 1024);
    assert!(bytes.starts_with(&[255,216,255]) || bytes.starts_with(&[137,80,78,71]), "real JPEG/PNG signature");
    println!("real source search and production cover download passed; cover_bytes={}", bytes.len());
}

/// Observe the integration-test process's actual Windows render sessions, not
/// the system-wide endpoint peak (which unrelated apps can make non-zero).
/// This helper reads meter/volume state only; it never unmutes or changes an
/// endpoint. A non-zero meter proves render output, not physical audibility.
unsafe fn playback_session_output() -> windows::core::Result<(f32, bool, usize)> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{
        eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let endpoints = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
    let mut peak = 0.0_f32;
    let mut audible_route = false;
    let mut matches = 0usize;
    for device_index in 0..endpoints.GetCount()? {
        let device = endpoints.Item(device_index)?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for session_index in 0..sessions.GetCount()? {
            let session = sessions.GetSession(session_index)?;
            let control: IAudioSessionControl2 = session.cast()?;
            if control.GetProcessId()? != std::process::id() { continue; }
            matches += 1;
            let meter: IAudioMeterInformation = session.cast()?;
            let session_peak = meter.GetPeakValue()?;
            peak = peak.max(session_peak);
            let volume: ISimpleAudioVolume = session.cast()?;
            let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            audible_route |= session_peak > 1e-7 && !volume.GetMute()?.as_bool() && volume.GetMasterVolume()? > 0.0
                && !endpoint.GetMute()?.as_bool() && endpoint.GetMasterVolumeLevelScalar()? > 0.0;
        }
    }
    Ok((peak, audible_route, matches))
}

fn local_playback_error_excerpt(error: &str) -> String {
    // Keep the native error/HRESULT verbatim except network addresses. Raw
    // expiring URLs must not leak through test stdout or the shareable report.
    let urls = regex::Regex::new(r#"https?://[^\s"'<>]+"#).expect("fixed URL redaction regex");
    urls.replace_all(error, "[redacted-url]").chars().take(4096).collect()
}

#[test]
#[ignore = "Explicit real playback: set AURALIS_TEST_LX_FILE; isolated registry/cache, real public catalog and per-process WASAPI meter"]
fn lx_repaired_source_real_native_output() {
    use am_light_lib::{native_player, sources::{SourceValidator, SourceQuality}};
    use std::time::{Duration, Instant};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    let _guard = LIVE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let input = PathBuf::from(std::env::var_os("AURALIS_TEST_LX_FILE").expect("provide actual unchanged LX source path"));
    let platform = std::env::var("AURALIS_TEST_PLATFORM").unwrap_or_else(|_| "wy".into());
    assert!(matches!(platform.as_str(), "wy" | "kg"), "acceptance supports existing wy/kg catalog adapters");
    let query = std::env::var("AURALIS_TEST_QUERY").unwrap_or_else(|_| "欢乐颂 贝多芬".into());
    let quality = std::env::var("AURALIS_TEST_QUALITY").ok()
        .map(|q| SourceQuality::from_lx(&q).expect("AURALIS_TEST_QUALITY must be 128k/320k/flac/flac24bit"))
        .unwrap_or(SourceQuality::K128);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = if let Some(profile) = std::env::var_os("AURALIS_ACCEPTANCE_PROFILE") {
        let requested = PathBuf::from(profile);
        let allowed = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").canonicalize().expect("existing target directory");
        assert!(requested.is_absolute() && !requested.components().any(|c|matches!(c, std::path::Component::ParentDir)),
            "acceptance profile must be an absolute path without parent traversal");
        let parent = requested.parent().expect("acceptance profile needs a parent").canonicalize().expect("acceptance profile parent must exist");
        assert!(parent.starts_with(&allowed), "acceptance profile parent must be inside this checkout's target");
        if requested.exists() { assert!(requested.canonicalize().expect("resolve existing profile").starts_with(&allowed),
            "acceptance profile must not escape target through a junction"); }
        std::fs::create_dir_all(&requested).expect("create isolated acceptance profile");
        let resolved = requested.canonicalize().expect("resolve acceptance profile");
        assert!(resolved.starts_with(allowed), "acceptance profile must not escape target through a junction");
        // Canonical form is for the boundary check only; MF receives the same
        // ordinary drive-letter path shape that the normal app uses.
        TempRegistry(requested)
    } else {
        TempRegistry(std::env::temp_dir().join(format!("auralis-source-live-{}-{stamp}", std::process::id())))
    };
    std::fs::create_dir_all(&root.0).expect("create isolated live-test directory");
    let _cache = LocalCache(std::env::var_os("LOCALAPPDATA"));
    std::env::set_var("LOCALAPPDATA", root.0.join("local"));
    let report_name = if std::env::var_os("AURALIS_TEST_QUALITY").is_some() {
        format!("playback-quality-{}-acceptance.json", quality.as_str())
    } else { "playback-acceptance.json".to_owned() };
    let report_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/source-diagnostics").join(report_name);
    let mut report = json!({
        "test":"lx_repaired_source_real_native_output","isolated_user_profile":true,
        "platform":platform,"query":query,"requested_quality":quality.as_str(),"human_listening_confirmed":false,
        "scope":"Real original source -> production adapter/broker -> Media Foundation -> WASAPI; per-process session meter and unmuted nonzero output route. Does not prove physical speaker audibility.",
        "stages":[],"passed":false
    });
    let mut stage = "source_read";
    let result = (|| -> Result<(), ()> {
        macro_rules! checked {
            ($result:expr) => { match $result {
                Ok(value) => Ok(value),
                Err(error) => {
                    report["error_excerpt"] = json!(local_playback_error_excerpt(&error.to_string()));
                    Err(())
                }
            } };
        }
        let source_bytes = checked!(std::fs::read(&input))?;
        let digest = SourceValidator::digest(&source_bytes);
        report["source_sha256"] = json!(digest);
        let expected_name = checked!(std::str::from_utf8(&source_bytes))?.lines().take(80)
            .find_map(|line|line.trim().trim_start_matches('*').trim().strip_prefix("@name ").map(|v|v.trim().to_owned()));
        let expected_name = checked!(expected_name.ok_or("original source lacks @name header"))?;
        stage = "source_install";
        let registry_root = root.0.join("roaming/AMLight/sources");
        let manager = checked!(SourceManager::new(registry_root.clone()))?;
        let existing = checked!(manager.list())?.into_iter()
            .find(|source|source.revision == digest && source.metadata.name == expected_name);
        let source = if let Some(source) = existing {
            let stored = checked!(std::fs::read(registry_root.join("revisions").join(format!("{digest}.js"))))?;
            if SourceValidator::digest(&stored) != digest {
                report["error_excerpt"] = json!("installed revision bytes do not match original source digest; not overwritten");
                return Err(());
            }
            report["reused_identical_installed_source"] = json!(true);
            source
        } else {
            report["reused_identical_installed_source"] = json!(false);
            checked!(manager.install_file(&input, true))?
        };
        checked!(manager.set_enabled(&source.id, true))?;
        checked!(manager.set_active(Some(&source.id)))?;
        report["source_name"] = json!(source.metadata.name);
        report["source_version"] = json!(source.metadata.version);
        report["platform_declared_qualitys"] = json!(source.metadata.platforms.get(&platform).map(|p| &p.qualitys));
        report["selected_request_quality"] = json!(source.metadata.platforms.get(&platform)
            .map(|p| p.select_quality(quality)).unwrap_or(quality).as_str());
        stage = "real_unauthenticated_catalog_search";
        let rt = checked!(tokio::runtime::Builder::new_current_thread().enable_all().build())?;
        let songs = checked!(rt.block_on(async {
            match platform.as_str() {
                "wy" => am_light_lib::netease_api::search_catalog(&query, None).await.map(|(_, _, _, songs)| songs),
                "kg" => am_light_lib::kugou_api::search_catalog(&query, None).await.map(|(_, _, _, songs)| songs),
                _ => unreachable!(),
            }
        }))?;
        let original = checked!(songs.first().ok_or("real public catalog returned no songs"))?;
        stage = "production_track_adapter";
        let track = checked!(SourceAdapter::wrap_native_track(&source.id, &platform, original))?;
        report["track"] = json!({"name":track.name,"artist":track.artist_name});
        stage = "real_source_music_url";
        let stream = checked!(SourceAdapter::resolve_track_with_manager_and_quality(&manager, &track, quality))?;
        report["stream_format"] = json!({"extension":stream.file_ext,"quality":stream.quality_label});
        stage = "production_audio_download";
        let media = checked!(SourceAdapter::cache_audio_with_manager_and_quality(&manager, &track, &stream, quality))?;
        let audio_bytes = checked!(std::fs::metadata(&media))?.len();
        if audio_bytes <= 1024 { report["error_excerpt"] = json!("downloaded media is <=1024 bytes"); return Err(()); }
        report["audio_bytes"] = json!(audio_bytes);
        report["media_path_has_windows_extended_prefix"] = json!(media.to_string_lossy().starts_with(r"\\?\"));
        stage = "native_mf_wasapi_start";
        unsafe { checked!(CoInitializeEx(None, COINIT_MULTITHREADED).ok())?; }
        struct ComGuard;
        impl Drop for ComGuard { fn drop(&mut self) { unsafe { CoUninitialize(); } } }
        let _com = ComGuard;
        let _ = am_light_lib::am_agent::init_process_com_security();
        native_player::set_saved_volume(0.05);
        struct Stop;
        impl Drop for Stop { fn drop(&mut self) { native_player::stop_and_clear(); } }
        let _stop = Stop;
        if let Err(error) = native_player::start_playback_file("plugin", Some((vec![track.clone()], 0)), None, stream, media) {
            report["native_start_error_excerpt"] = json!(local_playback_error_excerpt(&error));
            return Err(());
        }
        stage = "observe_native_output";
        let duration = std::env::var("AURALIS_TEST_PLAY_SECONDS").ok().and_then(|v|v.parse::<u64>().ok()).unwrap_or(12).clamp(5, 45);
        let started = Instant::now();
        let mut max_position = 0.0_f64;
        let mut max_peak = 0.0_f32;
        let mut nonzero_samples = 0usize;
        let mut session_samples = 0usize;
        let mut nonzero_unmuted_samples = 0usize;
        let mut samples = Vec::new();
        let mut decoder_error = None;
        let mut meter_error_count = 0usize;
        while started.elapsed() < Duration::from_secs(duration) {
            std::thread::sleep(Duration::from_millis(100));
            let state = native_player::get_playback_state();
            max_position = max_position.max(state.position_sec);
            decoder_error = native_player::last_error().map(|error|local_playback_error_excerpt(&error));
            let mut sample = json!({"elapsed_sec":started.elapsed().as_secs_f64(),
                "active":state.active,"status":state.status,"position_sec":state.position_sec,
                "duration_sec":state.duration_sec,"decoder_error_excerpt":decoder_error});
            match unsafe { playback_session_output() } {
                Ok((peak, unmuted_route, sessions)) => {
                    if sessions > 0 { session_samples += 1; }
                    max_peak = max_peak.max(peak);
                    if peak > 1e-7 {
                        nonzero_samples += 1;
                        if unmuted_route { nonzero_unmuted_samples += 1; }
                    }
                    sample["own_session_count"] = json!(sessions);
                    sample["own_session_peak"] = json!(peak);
                    sample["nonzero_unmuted_route"] = json!(unmuted_route);
                },
                Err(error) => {
                    meter_error_count += 1;
                    sample["meter_error_hresult"] = json!(format!("0x{:08X}", error.code().0 as u32));
                    sample["meter_error_excerpt"] = json!(local_playback_error_excerpt(&error.to_string()));
                },
            }
            samples.push(sample);
            if decoder_error.is_some() { break; }
        }
        report["native_output"] = json!({
            "observed_seconds":started.elapsed().as_secs_f64(),
            "max_position_sec":max_position,"max_process_session_peak":max_peak,
            "samples_with_own_session":session_samples,"samples_nonzero_peak":nonzero_samples,
            "samples_nonzero_peak_unmuted_route":nonzero_unmuted_samples,
            "decoder_error":decoder_error.is_some(),"decoder_error_excerpt":decoder_error,
            "meter_error_count":meter_error_count,"samples":samples,
            "queue_identity_matches":native_player::get_queue_tracks().first().is_some_and(|v|v.id == track.id)
        });
        if decoder_error.is_some() || max_position <= 1.0 || nonzero_unmuted_samples < 3
            || !native_player::get_queue_tracks().first().is_some_and(|v|v.id == track.id) { return Err(()); }
        stage = "completed";
        Ok(())
    })();
    report["final_stage"] = json!(stage);
    report["passed"] = json!(result.is_ok());
    std::fs::create_dir_all(report_path.parent().unwrap()).expect("create ignored acceptance report directory");
    std::fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap()).expect("write sanitized local acceptance report");
    assert!(result.is_ok(), "real playback acceptance failed at {stage}; see sanitized local playback-acceptance.json");
    println!("real source playback acceptance passed: production MF/WASAPI playhead advances and own process render meter is nonzero on an unmuted nonzero-volume output route; no human-listening claim");
}
