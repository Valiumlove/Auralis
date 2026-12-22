use super::*;
use super::super::broker::script_http_response;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

// Exercise the production response decoder and bootstrap callback contract
// together, with no sockets or external source scripts involved.
fn run_lx_callback(response: Value, callback: &str) -> (Value, Vec<Value>) {
    let runtime = Runtime::new().unwrap();
    runtime.set_memory_limit(16 * 1024 * 1024);
    runtime.set_max_stack_size(512 * 1024);
    let context = Context::full(&runtime).unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let captured_requests = requests.clone();
    let reply = response.to_string();
    context.with(|ctx| {
        let host = Function::new(ctx.clone(), move |message: String| -> String {
            captured_requests.borrow_mut().push(serde_json::from_str::<Value>(&message).unwrap());
            reply.clone()
        }).unwrap();
        ctx.globals().set("__hostRequest", host).unwrap();
        ctx.eval::<(), _>(include_str!("bootstrap.js")).unwrap();
        ctx.eval::<(), _>("__auralis.setup('lx', {}, 'controlled HTTP callback fixture');").unwrap();
        ctx.eval::<(), _>(format!(r#"
            lx.on('request', () => new Promise((resolve, reject) => {{
                lx.request('https://example.invalid/acceptance-fixture', {{
                    method: 'GET', headers: {{Range: 'bytes=0-1023'}}
                }}, (error, response, body) => {{ {callback} }});
            }}));
            lx.send('inited', {{sources: {{wy: {{actions: ['musicUrl']}}}}}});
            __auralis.start('get_song_url', {{platform: 'wy', musicInfo: {{id: 'fixture'}}}});
        "#)).unwrap();
    });

    let mut state = Value::Null;
    for _ in 0..16 {
        state = context.with(|ctx| {
            ctx.drain_jobs().unwrap();
            let raw: String = ctx.eval("__auralis.tick(); JSON.stringify(__auralis.state());").unwrap();
            serde_json::from_str(&raw).unwrap()
        });
        if matches!(state["status"].as_str(), Some("done" | "error")) {
            break;
        }
    }
    assert!(matches!(state["status"].as_str(), Some("done" | "error")), "callback did not settle: {state}");
    let captured = requests.borrow().clone();
    assert_eq!(captured.len(), 1, "fixture must make exactly one mocked host request");
    assert_eq!(captured[0]["url"], "https://example.invalid/acceptance-fixture");
    assert_eq!(captured[0]["options"]["method"], "GET");
    assert_eq!(captured[0]["options"]["headers"]["Range"], "bytes=0-1023");
    (state, captured)
}

const AUDIO_PROBE_CALLBACK: &str = r#"
    if (error) return reject(new Error('transport: ' + error.message));
    const playable = response.statusCode === 206 ||
        (response.statusCode === 200 && /^audio\//i.test(response.headers['content-type'] || ''));
    if (!playable) return reject(new Error('CDN HTTP ' + response.statusCode));
    resolve({statusCode: response.statusCode, contentType: response.headers['content-type'],
        bodyCodes: Array.from(body, ch => ch.charCodeAt(0)), sameBody: body === response.body});
"#;

#[test]
fn binary_audio_responses_reach_lx_probe_with_real_status() {
    for status in [206, 200] {
        let response = script_http_response(status, BTreeMap::from([
            ("content-type".into(), "audio/mpeg".into()),
            ("content-range".into(), "bytes 0-4/5000".into()),
        ]), &[0xff, 0xfb, 0x90, 0, b'A']);
        let (state, _) = run_lx_callback(response, AUDIO_PROBE_CALLBACK);
        assert_eq!(state["status"], "done", "{state}");
        assert_eq!(state["value"], json!({
            "statusCode": status, "contentType": "audio/mpeg",
            "bodyCodes": [65533, 65533, 65533, 0, 65], "sameBody": true,
        }));
    }
}

#[test]
fn http_410_reaches_lx_probe_as_http_failure() {
    let response = script_http_response(410, BTreeMap::from([
        ("content-type".into(), "text/plain".into()),
    ]), b"Gone");
    let (state, _) = run_lx_callback(response, AUDIO_PROBE_CALLBACK);
    assert_eq!(state["status"], "error");
    assert_eq!(state["error"], "CDN HTTP 410");
}

#[test]
fn json_and_plain_text_keep_lx_callback_body_contract() {
    let fixtures: [(&[u8], &str, Value); 2] = [
        (br#"{"ok":true,"items":[1,"two"]}"#, "application/json", json!({"ok": true, "items": [1, "two"]})),
        ("plain text 你好".as_bytes(), "text/plain", json!("plain text 你好")),
    ];
    for (bytes, content_type, expected) in fixtures {
        let response = script_http_response(200, BTreeMap::from([
            ("content-type".into(), content_type.into()),
        ]), bytes);
        let (state, _) = run_lx_callback(response, r#"
            if (error) return reject(error);
            resolve({statusCode: response.statusCode, contentType: response.headers['content-type'],
                body, sameBody: body === response.body});
        "#);
        assert_eq!(state["status"], "done", "{state}");
        assert_eq!(state["value"], json!({
            "statusCode": 200, "contentType": content_type, "body": expected, "sameBody": true,
        }));
    }
}
