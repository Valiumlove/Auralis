//! Local, opt-in catalog fixtures and deterministic debug-worker diagnostics.
//! No test in this file opens a user source registry or starts playback.
#![cfg(all(target_os = "windows", debug_assertions))]

use am_light_lib::sources::{diagnostics, SourceAdapter, SourceCapability, SourceManager};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::{json, Value};
use std::path::PathBuf;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct IsolatedRegistry(PathBuf);
impl IsolatedRegistry {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("auralis-diagnostic-test-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&root).expect("create isolated diagnostic test directory");
        Self(root)
    }

    fn normal_call(&self, script: &str, params: Value) -> Result<Value, String> {
        let path = self.0.join("probe.js");
        std::fs::write(&path, script).expect("write synthetic local probe");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let manager = SourceManager::new(self.0.join(format!("registry-{stamp}")))
            .expect("isolated source manager");
        let source = manager.install_file(&path, true).expect("synthetic source initializes without diagnostics");
        manager.call(&source.id, SourceCapability::GetSongUrl, params)
    }
}
impl Drop for IsolatedRegistry {
    fn drop(&mut self) {
        if self.0.starts_with(std::env::temp_dir())
            && self.0.file_name().and_then(|s| s.to_str())
                .is_some_and(|name| name.starts_with("auralis-diagnostic-test-"))
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn events(report: &Value) -> &[Value] {
    report.get("events").and_then(Value::as_array).expect("diagnostic events array")
}

fn has_event(report: &Value, kind: &str, path: &str) -> bool {
    events(report).iter().any(|event| event["type"] == kind && event["data"]["path"] == path)
}

fn assert_no_network(report: &Value) {
    assert!(!events(report).iter().any(|event| event["type"] == "host.http"),
        "synthetic diagnostic regression must not perform network requests");
}

#[test]
fn debug_worker_records_missing_api_and_preserves_normal_error() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let script = r#"
      /*!
       * @name Diagnostic missing API probe
       * @version 1
       */
      lx.on(lx.EVENT_NAMES.request, () => lx.utils.crypto.__diagnosticMissing('diagnostic'));
      lx.send(lx.EVENT_NAMES.inited, {sources:{wy:{actions:['musicUrl'],qualitys:['128k']}}});
    "#;
    let params = json!({"platform":"wy","quality":"128k","musicInfo":{"id":"diagnostic-song"}});
    let report = diagnostics::diagnose(script, "get_song_url", params.clone());
    assert_eq!(report["outcome"], "error");
    assert_eq!(report["detail"]["message"], "Unsupported LX API: utils.crypto.__diagnosticMissing");
    assert!(has_event(&report, "api.call", "lx.utils.crypto.__diagnosticMissing"));
    assert!(has_event(&report, "api.throw", "lx.utils.crypto.__diagnosticMissing"));
    assert_no_network(&report);
    let root = IsolatedRegistry::new();
    let normal_error = root.normal_call(script, params).expect_err("normal call must fail at the same missing API");
    assert_eq!(report["detail"]["message"], normal_error);
}

#[test]
fn debug_worker_records_environment_values_and_inited_manifest() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let script = r#"
      const observedEnv = lx.env;
      const observedVersion = lx.version;
      if (observedEnv !== 'desktop' || observedVersion !== '2.0.0') throw Error('synthetic environment mismatch');
      lx.on(lx.EVENT_NAMES.request, () => 17);
      lx.send(lx.EVENT_NAMES.inited, {sources:{wy:{actions:['musicUrl'],qualitys:['128k']}}});
    "#;
    let report = diagnostics::diagnose(script, "inspect", json!({}));
    assert_eq!(report["outcome"], "returned");
    for (path, value) in [("lx.env", "desktop"), ("lx.version", "2.0.0")] {
        assert!(events(&report).iter().any(|event| event["type"] == "api.get"
            && event["data"]["path"] == path && event["data"]["value"] == value));
    }
    assert!(events(&report).iter().any(|event| event["type"] == "lx.inited"
        && event["data"]["sources"]["wy"]["actions"] == json!(["musicUrl"])));
    assert_eq!(report["detail"]["capabilities"], json!(["get_song_url"]));
    assert_no_network(&report);
}

#[test]
fn debug_worker_records_missing_fields_without_inventing_globals() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let script = r#"
      if ('navigator' in globalThis || globalThis.navigator !== undefined) throw Error('diagnostics invented navigator');
      lx.on(lx.EVENT_NAMES.request, () => lx.nonexistent.field());
      lx.send(lx.EVENT_NAMES.inited, {sources:{wy:{actions:['musicUrl'],qualitys:['128k']}}});
    "#;
    let report = diagnostics::diagnose(script, "get_song_url", json!({"platform":"wy","musicInfo":{"id":"probe"}}));
    assert_eq!(report["outcome"], "error");
    assert_eq!(report["detail"], report["baseline"]["detail"]);
    assert!(has_event(&report, "api.missing", "lx.nonexistent"));
    assert!(has_event(&report, "global.missing", "navigator"));
    assert!(events(&report).iter().any(|e|e["type"]=="global.has" && e["data"]["path"]=="navigator" && e["data"]["exists"]==false));
    assert_no_network(&report);
}

#[test]
fn debug_worker_records_handler_throw_and_matches_non_diagnostic_return() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let script = r#"
      lx.on(lx.EVENT_NAMES.request, ({info}) => {
        if (info.musicInfo.fail) throw Error('synthetic handler failure');
        return 713;
      });
      lx.send(lx.EVENT_NAMES.inited, {sources:{wy:{actions:['musicUrl'],qualitys:['128k']}}});
    "#;
    let failure_params = json!({"platform":"wy","musicInfo":{"id":"diagnostic-song","fail":true}});
    let failed = diagnostics::diagnose(script, "get_song_url", failure_params.clone());
    assert_eq!(failed["outcome"], "error");
    assert_eq!(failed["detail"]["message"], "synthetic handler failure");
    assert!(has_event(&failed, "handler.throw", "lx.requestHandler"));
    assert_no_network(&failed);
    let root = IsolatedRegistry::new();
    assert_eq!(root.normal_call(script, failure_params).unwrap_err(), "synthetic handler failure");

    // A primitive is deliberately used because diagnose summarizes strings and
    // objects rather than exposing full script results or temporary media URLs.
    let params = json!({"platform":"wy","musicInfo":{"id":"diagnostic-song","fail":false}});
    let returned = diagnostics::diagnose(script, "get_song_url", params.clone());
    assert_eq!(returned["outcome"], "returned");
    assert!(has_event(&returned, "handler.return", "lx.requestHandler"));
    assert_no_network(&returned);
    let normal = root.normal_call(script, params).expect("non-diagnostic synthetic result");
    assert_eq!(normal, json!(713));
    assert_eq!(returned["detail"], normal);
}

/// Writes only real, public catalog metadata after the production adapter's
/// conversion. This does not infer or invent additional LX-native metadata.
#[test]
#[ignore = "Real unauthenticated catalog network; writes local diagnostic fixtures, never plays audio"]
fn prepare_source_diagnostic_fixtures() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let query = "我记得";
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()
        .expect("create catalog-only runtime");
    let mut fixtures = Vec::new();
    let mut failures = Vec::new();
    for platform in ["wy", "tx", "kg"] {
        println!("catalog fixture: platform={platform}; phase=unauthenticated_search");
        let result = runtime.block_on(async {
            match platform {
                "wy" => am_light_lib::netease_api::search_catalog(query, None).await.map(|(_, _, _, songs)| songs),
                "tx" => am_light_lib::qq_api::search_catalog(query, None).await.map(|(_, _, _, songs)| songs),
                "kg" => am_light_lib::kugou_api::search_catalog(query, None).await.map(|(_, _, _, songs)| songs),
                _ => unreachable!(),
            }
        });
        let tracks = match result {
            Ok(tracks) => tracks,
            Err(_) => {
                println!("catalog fixture: platform={platform}; phase=search; outcome=request_failed_details_redacted");
                failures.push(json!({"platform":platform,"stage":"search","category":"request_failed_details_redacted"}));
                continue;
            }
        };
        let Some(track) = tracks.first() else {
            println!("catalog fixture: platform={platform}; phase=search; outcome=no_results");
            failures.push(json!({"platform":platform,"stage":"search","category":"no_results"}));
            continue;
        };
        let wrapped = match SourceAdapter::wrap_native_track("diagnostic", platform, track) {
            Ok(track) => track,
            Err(_) => {
                println!("catalog fixture: platform={platform}; phase=adapter; outcome=conversion_failed");
                failures.push(json!({"platform":platform,"stage":"adapter","category":"conversion_failed"}));
                continue;
            }
        };
        let (_, encoded) = wrapped.id.strip_prefix("plugin:").and_then(|id| id.split_once(':'))
            .expect("production adapter emits plugin identity");
        let bytes = URL_SAFE_NO_PAD.decode(encoded).expect("production identity is base64url");
        let identity: Value = serde_json::from_slice(&bytes).expect("production identity is JSON");
        assert_eq!(identity["platform"], platform);
        let music_info = identity.get("music_info").filter(|value| value.is_object())
            .expect("production identity contains music_info").clone();
        fixtures.push(json!({
            "platform":platform,"name":track.name,"artist":track.artist_name,
            "fixture_source":"unauthenticated official catalog -> SourceAdapter::wrap_native_track -> decoded production plugin identity.music_info",
            "request":{"operation":"get_song_url","params":{"platform":platform,"quality":"128k","musicInfo":music_info}}
        }));
        println!("catalog fixture: platform={platform}; phase=adapter; outcome=saved_real_metadata");
    }
    let report = json!({
        "query":query,"authenticated":false,"playback_performed":false,
        "fixture_origin":"Real public catalog data transformed by the unchanged production SourceAdapter.",
        "limitations":["These production adapter fields are not guaranteed equivalent to every LX-native required musicInfo.meta field.",
            "Catalog success does not prove source URL resolution, audio availability, account entitlement or playback."],
        "fixtures":fixtures,"failures":failures
    });
    let output = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/source-diagnostics/catalog-fixtures.json");
    std::fs::create_dir_all(output.parent().unwrap()).expect("create local ignored diagnostics directory");
    std::fs::write(&output, serde_json::to_vec_pretty(&report).unwrap()).expect("write local catalog fixtures");
    println!("catalog fixtures written; successful_platforms={}; failed_platforms={}",
        report["fixtures"].as_array().unwrap().len(), report["failures"].as_array().unwrap().len());
    assert!(!report["fixtures"].as_array().unwrap().is_empty(), "all unauthenticated catalog requests failed; see stage categories");
}
