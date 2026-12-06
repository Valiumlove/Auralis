//! Process-boundary tests use temporary source stores, never account settings.
#![cfg(target_os = "windows")]
use am_light_lib::sources::{SourceAdapter,SourceCapability,SourceManager,SourceQuality,SourceValidator};
use serde_json::json;
use std::path::PathBuf;

struct Store(PathBuf);
impl Drop for Store{fn drop(&mut self){
    if self.0.starts_with(std::env::temp_dir())&&self.0.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.starts_with("auralis-source-test-")){let _=std::fs::remove_dir_all(&self.0);}
}}
fn source(name:&str,version:&str)->String{format!(r#"auralis.register({{
 id:'test-stable',name:{name:?},version:{version:?},domains:['example.com'],
 search(p){{return [{{id:'song-42',name:p.keyword,singer:'Artist',duration_sec:3}}]}},
 get_song_url(p){{return {{url:'https://example.com/audio.mp3',id:p.id}}}},
 get_lyrics(){{return {{lyric:'[00:01.00]<00:01.00>one <00:01.50>two<00:02.00>\n[00:03.00]end'}}}},
 get_song_detail(p){{return {{id:p.id,name:'Song',config:p.config,os:typeof process,fs:typeof require}}}}
}});"#)}
#[test]
fn obfuscated_lx_metadata_reaches_worker_and_requires_real_initialization(){
    let nonce=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let store=Store(std::env::temp_dir().join(format!("auralis-source-test-obfuscated-{}-{nonce}",std::process::id())));
    std::fs::create_dir_all(&store.0).unwrap();
    let file=store.0.join("obfuscated.js");
    // No literal lx, EVENT_NAMES or inited: names are computed by the script.
    let script=r#"/*!
 * @name Computed names
 * @version 8
 */
const host=globalThis[String.fromCharCode(108,120)];
host.on('request',()=>Promise.resolve('https://example.com/audio.mp3'));
host.send(String.fromCharCode(105,110,105,116,101,100),{sources:{tx:{actions:['musicUrl'],qualitys:['128k']}}});
"#;
    assert!(!script.contains("lx") && !script.contains("inited") && !script.contains("EVENT_NAMES"));
    std::fs::write(&file,script).unwrap();
    let manager=SourceManager::new(store.0.join("registry")).unwrap();
    let installed=manager.install_file(&file,true).unwrap();
    assert_eq!(installed.metadata.name,"Computed names");
    assert!(installed.metadata.capabilities.contains(&SourceCapability::GetSongUrl));
    // A header alone cannot commit a non-plugin installation.
    std::fs::write(&file,"/*!\n * @name Not a plugin\n * @version 8\n */\nthrow Error('No plugin initialization');").unwrap();
    assert!(manager.install_file(&file,true).unwrap_err().contains("No plugin initialization"));
    assert_eq!(manager.list().unwrap().len(),1);
}
#[test]
fn process_registry_persistence_permissions_update_rollback_and_independence(){
    let nonce=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let store=Store(std::env::temp_dir().join(format!("auralis-source-test-{}-{nonce}",std::process::id())));
    std::fs::create_dir_all(&store.0).unwrap();
    let a=store.0.join("a.js");let b=store.0.join("b.js");
    std::fs::write(&a,source("One","1.0")).unwrap();std::fs::write(&b,source("Two","1.0")).unwrap();
    let manager=SourceManager::new(store.0.join("registry")).unwrap();
    assert!(manager.install_file(&a,false).is_err());
    assert!(manager.list().unwrap().is_empty());
    let one=manager.install_file(&a,true).unwrap();let two=manager.install_file(&b,true).unwrap();
    assert_eq!(manager.list().unwrap().len(),2);
    assert!(manager.install_file(&a,true).is_err());
    manager.set_config(&one.id,json!({"quality":"lossless"})).unwrap();
    let result=manager.call(&one.id,SourceCapability::Search,json!({"keyword":"测试"})).unwrap();
    assert_eq!(result[0]["name"],"测试");
    let detail=manager.call(&one.id,SourceCapability::GetSongDetail,json!({"id":"42"})).unwrap();
    assert_eq!(detail["os"],"undefined");assert_eq!(detail["fs"],"undefined");
    assert_eq!(detail["config"]["quality"],"lossless");assert_eq!(manager.config(&two.id).unwrap(),json!({}));
    manager.set_active(Some(&one.id)).unwrap();manager.set_enabled(&two.id,false).unwrap();drop(manager);
    let manager=SourceManager::new(store.0.join("registry")).unwrap();
    assert_eq!(manager.active().unwrap().as_deref(),Some(one.id.as_str()));
    assert!(!manager.get(&two.id).unwrap().enabled);
    assert!(manager.call(&two.id,SourceCapability::Search,json!({})).is_err());
    assert!(manager.call(&one.id,SourceCapability::GetAlbum,json!({})).is_err());
    // An invalid replacement cannot replace the last known-good version.
    std::fs::write(&a,"auralis.register({name:'broken'}); throw new Error('bad update');").unwrap();
    assert!(manager.replace_file(&one.id,&a,true).is_err());assert_eq!(manager.get(&one.id).unwrap().revision,one.revision);
    assert_eq!(manager.call(&one.id,SourceCapability::Search,json!({"keyword":"still-good"})).unwrap()[0]["name"],"still-good");
    std::fs::write(&a,source("One","2.0")).unwrap();manager.replace_file(&one.id,&a,true).unwrap();
    assert_eq!(manager.get(&one.id).unwrap().metadata.version,"2.0");
    assert_eq!(manager.config(&one.id).unwrap()["quality"],"lossless");
    // Failure to atomically save configuration leaves both memory and disk unchanged.
    let tmp=store.0.join("registry").join(format!("registry.{}.tmp",std::process::id()));std::fs::create_dir(&tmp).unwrap();
    assert!(manager.set_enabled(&one.id,false).is_err());assert!(manager.get(&one.id).unwrap().enabled);
    std::fs::remove_dir(tmp).unwrap();
    // A source's HTTP host bridge refuses localhost instead of giving it OS networking.
    let bad=store.0.join("network.js");std::fs::write(&bad,r#"auralis.register({name:'Denied',version:'1',search:async()=>{return await auralis.http('http://127.0.0.1/secret')}});"#).unwrap();
    let denied=manager.install_file(&bad,true).unwrap();assert!(manager.call(&denied.id,SourceCapability::Search,json!({})).is_err());
    // Tampered executable content is never silently accepted.
    let rev=store.0.join("registry/revisions").join(format!("{}.js",two.revision));
    std::fs::write(&rev,"tampered").unwrap();manager.set_enabled(&two.id,true).unwrap();
    assert!(manager.call(&two.id,SourceCapability::Search,json!({})).unwrap_err().contains("完整性"));
    manager.remove(&one.id).unwrap();assert_eq!(manager.active().unwrap(),None);
    assert!(manager.get(&two.id).is_ok());assert!(manager.config(&one.id).is_err());
    assert!(SourceValidator::script("not a plugin").is_err());assert!(SourceValidator::id("../escape").is_err());
}

fn lx_quality_source(version: &str, declarations: serde_json::Value) -> String {
    r#"/*!
 * @name Quality contract fixture
 * @version __VERSION__
 */
const declared = __DECLARATIONS__;
lx.on(lx.EVENT_NAMES.request, ({ source, action, info }) => {
  if (action === 'lyric') return info.quality;
  if (action !== 'musicUrl') throw new Error('Unexpected test action');
  if (info.type !== info.quality) throw new Error('musicUrl type/quality disagree');
  if (info.musicInfo.id !== 'real-worker-contract') throw new Error('Track identity lost');
  const supported = declared[source].qualitys.filter(q => ['128k','320k','flac','flac24bit'].includes(q));
  if (supported.length && !supported.includes(info.type)) throw new Error('Undeclared quality dispatched');
  return 'https://example.com/' + source + '/' + info.type + '.mp3';
});
lx.send(lx.EVENT_NAMES.inited, { sources: declared });
"#.replace("__VERSION__", version).replace("__DECLARATIONS__", &declarations.to_string())
}

#[test]
fn lx_quality_declarations_persist_and_music_url_dispatch_uses_each_platform_highest_fallback() {
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let store = Store(std::env::temp_dir().join(format!("auralis-source-test-quality-{}-{nonce}", std::process::id())));
    std::fs::create_dir_all(&store.0).unwrap();
    let file = store.0.join("quality.js");
    let declarations = json!({
        "wy": {"actions":["musicUrl","lyric"], "qualitys":["320k","flac24bit","128k","flac"]},
        "kg": {"actions":["musicUrl"], "qualitys":["320k","128k","flac"]},
        "tx": {"actions":["musicUrl"], "qualitys":["320k","flac"]},
        "kw": {"actions":["musicUrl"], "qualitys":[]},
        "mg": {"actions":["musicUrl"], "qualitys":["future-quality"]}
    });
    std::fs::write(&file, lx_quality_source("1", declarations.clone())).unwrap();
    let manager = SourceManager::new(store.0.join("registry")).unwrap();
    let installed = manager.install_file(&file, true).unwrap();
    let id = installed.id.clone();
    drop(manager);

    // Restart from disk, not the in-memory installation return value. Preserve
    // every platform's declaration verbatim, including order and unknown values.
    let manager = SourceManager::new(store.0.join("registry")).unwrap();
    let persisted = manager.get(&id).unwrap();
    for (platform, value) in declarations.as_object().unwrap() {
        assert_eq!(json!(persisted.metadata.platforms[platform].qualitys), value["qualitys"]);
    }
    let track_for = |platform: &str| {
        SourceAdapter::tracks_from_result(&id, platform, &json!([{
            "id":"real-worker-contract", "name":"Quality contract", "source":platform
        }])).unwrap().remove(0)
    };
    // All four requested tiers survive Rust -> real worker -> LX musicUrl
    // info.type. No network is used; the worker validates the request itself.
    for (requested, expected) in [
        (SourceQuality::K128, "128k"), (SourceQuality::K320, "320k"),
        (SourceQuality::Flac, "flac"), (SourceQuality::Flac24bit, "flac24bit")
    ] {
        let stream = SourceAdapter::resolve_track_with_manager_and_quality(&manager, &track_for("wy"), requested).unwrap();
        assert_eq!(stream.url, format!("https://example.com/wy/{expected}.mp3"));
    }
    // Do not use the first declaration, another platform's maximum, or require
    // 128k to be present. An unsupported choice uses this platform's maximum.
    for (platform, requested, expected) in [
        ("kg", SourceQuality::Flac24bit, "flac"),
        ("tx", SourceQuality::K128, "flac"),
        ("kw", SourceQuality::Flac24bit, "flac24bit"),
        ("mg", SourceQuality::K320, "320k")
    ] {
        let stream = SourceAdapter::resolve_track_with_manager_and_quality(&manager, &track_for(platform), requested).unwrap();
        assert_eq!(stream.url, format!("https://example.com/{platform}/{expected}.mp3"));
    }
    // Direct manager callers use the same declaration-based policy; unrelated
    // actions must not have their quality parameter rewritten.
    assert_eq!(manager.call(&id, SourceCapability::GetSongUrl, json!({
        "platform":"kg", "musicInfo":{"id":"real-worker-contract"}, "quality":"flac24bit"
    })).unwrap(), json!("https://example.com/kg/flac.mp3"));
    assert_eq!(manager.call(&id, SourceCapability::GetLyrics, json!({
        "platform":"wy", "musicInfo":{"id":"real-worker-contract"}, "quality":"future-quality"
    })).unwrap(), json!("future-quality"));

    // Updating the same source replaces its saved declaration. Existing queue
    // identities must follow the new maximum rather than a cached old tier.
    let mut updated = declarations;
    updated["wy"]["qualitys"] = json!(["128k","320k"]);
    std::fs::write(&file, lx_quality_source("2", updated)).unwrap();
    manager.replace_file(&id, &file, true).unwrap();
    drop(manager);
    let manager = SourceManager::new(store.0.join("registry")).unwrap();
    assert_eq!(manager.get(&id).unwrap().metadata.platforms["wy"].qualitys, vec!["128k", "320k"]);
    let stream = SourceAdapter::resolve_track_with_manager_and_quality(&manager, &track_for("wy"), SourceQuality::Flac24bit).unwrap();
    assert_eq!(stream.url, "https://example.com/wy/320k.mp3");
}
