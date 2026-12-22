//! Untrusted JavaScript worker. This entry point is used only in the restricted
//! child process; it never receives application state or player handles.
use rquickjs::{Context, Function, Runtime};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

const MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;
const MAX_MESSAGE_BYTES: u64 = 4 * 1024 * 1024;

/// Execute exactly one command in a fresh JS context. Network IO is delegated
/// to the parent through bounded JSON lines; QuickJS has no OS/module loader.
pub fn execute_worker(request: Value) -> Result<Value, String> {
    // QuickJS uses native stack for this source's nested VM/thunk evaluation.
    // Reserve a known OS stack; keep the JS limit well below that reservation.
    std::thread::Builder::new().name("source-js".into()).stack_size(8 * 1024 * 1024)
        .spawn(move || execute_on_thread(request)).map_err(|_| "无法启动音源执行线程")?
        .join().map_err(|_| "音源执行线程意外退出")?
}

fn execute_on_thread(request: Value) -> Result<Value, String> {
    let script = request.get("script").and_then(Value::as_str).ok_or("Missing script")?;
    if script.len() > MAX_SCRIPT_BYTES { return Err("Script exceeds 2 MiB limit".into()); }
    let kind = request.get("kind").and_then(Value::as_str).unwrap_or("lx");
    if !matches!(kind, "lx" | "auralis") { return Err("Unsupported source format".into()); }
    let operation = request.get("operation").and_then(Value::as_str).unwrap_or("inspect");
    let params = request.get("params").cloned().unwrap_or(json!({}));
    let header = script_header(script);
    let deadline = Instant::now() + Duration::from_secs(12);
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_memory_limit(32 * 1024 * 1024);
    runtime.set_max_stack_size(4 * 1024 * 1024);
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    context.with(|ctx| -> Result<(), String> {
        let host = Function::new(ctx.clone(), |message: String| -> String {
            match network_message(&message) {
                Ok(value) => value.to_string(),
                Err(error) => json!({"ok":false,"error":error}).to_string(),
            }
        }).map_err(|e| e.to_string())?;
        ctx.globals().set("__hostRequest", host).map_err(|e| e.to_string())?;
        // Pure byte hashing only: no OS, process, account or player authority.
        // LX uses Node createHash('md5').update(data).digest('hex').
        let md5 = Function::new(ctx.clone(), |bytes: Vec<u8>| -> rquickjs::Result<String> {
            if bytes.len() > 1024 * 1024 {
                return Err(rquickjs::Error::new_from_js_message("bytes", "MD5 input", "MD5 input exceeds 1 MiB"));
            }
            Ok(crate::listen_together::md5_hex(&bytes))
        }).map_err(|e| e.to_string())?;
        ctx.globals().set("__hostMd5", md5).map_err(|e| e.to_string())?;
        let aes_ecb = Function::new(ctx.clone(), |bytes: Vec<u8>, key: Vec<u8>| -> rquickjs::Result<Vec<u8>> {
            if bytes.len() > 1024 * 1024 || key.len()!=16 {
                return Err(rquickjs::Error::new_from_js_message("bytes", "AES input", "AES requires at most 1 MiB data and a 16-byte key"));
            }
            let key: [u8;16]=key.try_into().map_err(|_|rquickjs::Error::new_from_js_message("bytes", "AES key", "AES key must be 16 bytes"))?;
            Ok(crate::listen_together::aes128_ecb_encrypt_pkcs7(&key,&bytes))
        }).map_err(|e| e.to_string())?;
        ctx.globals().set("__hostAes128Ecb", aes_ecb).map_err(|e| e.to_string())?;
        let buffer_to_string = Function::new(ctx.clone(), |bytes: Vec<u8>, encoding: String| -> rquickjs::Result<String> {
            use base64::Engine;
            if bytes.len()>1024*1024 {return Err(rquickjs::Error::new_from_js_message("bytes", "Buffer input", "Buffer input exceeds 1 MiB"));}
            match encoding.as_str() {
                "utf8"|"utf-8"=>Ok(String::from_utf8_lossy(&bytes).into_owned()),
                "base64"=>Ok(base64::engine::general_purpose::STANDARD.encode(&bytes)),
                "base64url"=>Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&bytes)),
                "hex"=>{
                    use std::fmt::Write;let mut output=String::with_capacity(bytes.len()*2);
                    for byte in bytes {let _=write!(&mut output,"{byte:02x}");}Ok(output)
                },
                _=>Err(rquickjs::Error::new_from_js_message("encoding", "Buffer string", "Unknown encoding")),
            }
        }).map_err(|e| e.to_string())?;
        ctx.globals().set("__hostBufferToString", buffer_to_string).map_err(|e| e.to_string())?;
        ctx.eval::<(), _>(include_str!("bootstrap.js")).map_err(|e| js_error(&ctx, e))?;
        ctx.globals().set("__sourceText", script).map_err(|e| e.to_string())?;
        ctx.eval::<(), _>(format!("__auralis.setup({}, {}, __sourceText); delete globalThis.__sourceText;", serde_json::to_string(kind).unwrap(), header))
            .map_err(|e| js_error(&ctx, e))?;
        #[cfg(debug_assertions)]
        if request.get("diagnostics").and_then(Value::as_bool)==Some(true) {
            super::diagnostics::install(&ctx)?;
        }
        ctx.eval::<(), _>(script).map_err(|e| {
            if Instant::now() >= deadline { "音源脚本顶层执行超过 12 秒限制（尚未进入初始化等待）".to_owned() }
            else { js_error(&ctx, e) }
        })?;
        ctx.eval::<(), _>(format!("__auralis.start({}, {});", serde_json::to_string(operation).unwrap(), params))
            .map_err(|e| js_error(&ctx, e))?;
        Ok(())
    })?;
    let timeout = || if operation == "inspect" && kind == "lx" {
        "LX 音源初始化超过 12 秒限制：未完成 inited 声明和请求处理器校验".to_owned()
    } else { "Source execution exceeded 12 second limit".to_owned() };
    loop {
        if Instant::now() >= deadline { return Err(timeout()); }
        let state: Value = context.with(|ctx| {
            ctx.drain_jobs().map_err(|_| "Source Promise job failed".to_owned())?;
            let raw: String = ctx.eval("__auralis.tick(); JSON.stringify(__auralis.state());")
                .map_err(|e| js_error(&ctx, e))?;
            if raw.len() > 2 * 1024 * 1024 { return Err("Source result exceeds 2 MiB UTF-8 limit".into()); }
            serde_json::from_str(&raw).map_err(|e| e.to_string())
        })?;
        if Instant::now() >= deadline { return Err(timeout()); }
        match state.get("status").and_then(Value::as_str) {
            Some("done") => return Ok(state.get("value").cloned().unwrap_or(Value::Null)),
            Some("error") => return Err(state.get("error").and_then(Value::as_str).unwrap_or("Source failed").to_owned()),
            _ => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}

fn js_error(ctx: &rquickjs::Ctx<'_>, error: rquickjs::Error) -> String {
    if matches!(error, rquickjs::Error::Exception) {
        let exception = ctx.catch();
        if let Ok(object) = exception.clone().into_object().ok_or(()) {
            if let Ok(message) = object.get::<_, String>("message") { return message; }
        }
        return "JavaScript source raised an exception".into();
    }
    error.to_string()
}

fn network_message(message: &str) -> Result<Value, String> {
    if message.len() > 64 * 1024 { return Err("Network request exceeds message limit".into()); }
    let request: Value = serde_json::from_str(message).map_err(|_| "Invalid network request")?;
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{}", json!({"event":"http","request":request})).map_err(|e| e.to_string())?;
    stdout.flush().map_err(|e| e.to_string())?;
    drop(stdout);
    let mut input = std::io::stdin().lock();
    let mut line = String::new();
    let bytes = std::io::Read::take(&mut input, MAX_MESSAGE_BYTES + 1).read_line(&mut line).map_err(|e| e.to_string())?;
    if bytes == 0 || bytes as u64 > MAX_MESSAGE_BYTES { return Err("Parent closed network channel or response exceeded limit".into()); }
    serde_json::from_str(&line).map_err(|_| "Invalid parent network response".into())
}

fn script_header(script: &str) -> Value {
    let mut result = json!({"name":"Unnamed source","version":"0.0.0","description":""});
    for line in script.lines().take(80) {
        let text = line.trim().trim_start_matches('*').trim();
        for key in ["name", "version", "description", "author", "homepage"] {
            if let Some(value) = text.strip_prefix(&format!("@{key} ")) {
                result[key] = Value::String(value.trim().chars().take(512).collect());
            }
        }
    }
    result
}

#[cfg(test)]
#[path = "runtime_http_tests.rs"]
mod http_callback_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lx_event_registration_supports_promise_chaining() {
        let script = r#"
          if(lx.version!=='2.0.0') throw Error('Wrong source API version');
          lx.on(lx.EVENT_NAMES.request, () => Promise.resolve('https://example.com/song.mp3'))
            .then(() => lx.send(lx.EVENT_NAMES.inited, {sources:{tx:{actions:['musicUrl']}}}));
        "#;
        let result=execute_worker(json!({"script":script,"kind":"lx","operation":"inspect"})).unwrap();
        assert_eq!(result["capabilities"],json!(["get_song_url"]));
    }

    #[test]
    fn bounded_nested_thunks_work_but_unbounded_recursion_is_contained() {
        let script=r#"
          let thunk=()=>({sources:{tx:{actions:['musicUrl']}}});
          for(let i=0;i<180;i++){const previous=thunk;thunk=()=>previous();}
          const manifest=thunk();lx.on('request',()=>null);lx.send('inited',manifest);
        "#;
        assert!(execute_worker(json!({"script":script,"kind":"lx"})).is_ok());
        let script="function recurse(){return 1+recurse()}recurse();";
        assert!(execute_worker(json!({"script":script,"kind":"lx"})).is_err());
    }

    #[test]
    fn lx_declares_only_real_capabilities() {
        let script = "/**\n * @name Test LX\n * @version 1.2.3\n */\nlx.on(lx.EVENT_NAMES.request,()=>Promise.resolve('https://example.com/song.mp3'));lx.send(lx.EVENT_NAMES.inited,{sources:{wy:{name:'Test',actions:['musicUrl'],qualitys:['128k']}}});";
        let metadata = execute_worker(json!({"script":script,"kind":"lx","operation":"inspect"})).unwrap();
        assert_eq!(metadata["name"], "Test LX");
        assert_eq!(metadata["capabilities"], json!(["get_song_url"]));
        assert!(execute_worker(json!({"script":script,"kind":"lx","operation":"search"})).unwrap_err().contains("Capability not supported"));
    }

    #[test]
    fn lx_preserves_song_and_quality() {
        let script = "lx.on(lx.EVENT_NAMES.request,p=>Promise.resolve(p));lx.send(lx.EVENT_NAMES.inited,{sources:{tx:{actions:['musicUrl']}}});";
        let result = execute_worker(json!({"script":script,"kind":"lx","operation":"get_song_url","params":{"platform":"tx","quality":"flac","musicInfo":{"id":"mid123","meta":{"qq":{"songid":123}}}}})).unwrap();
        assert_eq!(result["info"]["type"], "flac");
        assert_eq!(result["info"]["musicInfo"]["meta"]["qq"]["songid"], 123);
        assert_eq!(result["source"], "tx");
    }

    #[test]
    fn native_async_timer_and_no_node_access() {
        let script = "auralis.register({name:'Native',search:async()=>{await new Promise(r=>setTimeout(r,1));return {process:typeof process,require:typeof require,items:[]};}});";
        let result = execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).unwrap();
        assert_eq!(result["process"], "undefined");
        assert_eq!(result["require"], "undefined");
    }

    #[test]
    fn lx_md5_matches_node_utf8_and_raw_view_contract() {
        // Independent expected digests generated by Node crypto, including
        // UTF-8 replacement of an unpaired surrogate and byteOffset views.
        let script = r#"
          auralis.register({search:()=>{
            const md5=lx.utils.crypto.md5, b=new Uint8Array([99,0,128,255,42]);
            return ['', 'abc', 'message digest', '你好😀', '\ud800', 'a\0b'].map(md5)
              .concat([md5(b.subarray(1,4)),md5(new DataView(b.buffer,1,3)),md5(new Uint16Array([0x1234,0xabcd]))]);
          }});
        "#;
        let result=execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).unwrap();
        assert_eq!(result,json!([
            "d41d8cd98f00b204e9800998ecf8427e", "900150983cd24fb0d6963f7d28e17f72",
            "f96b697d7cb7938d525a2f31aaf161d0", "56dcab568c0fc000bdfedeb246359476", "9b759040321a408a5c7768b4511287a6",
            "70350f6027bce3713f6b76473084309b", "edaa0390b22ab88b20932fa7a5e019ff", "edaa0390b22ab88b20932fa7a5e019ff", "74afec74c196cb4c2fb96fcbc6eddff2"
        ]));
    }

    #[test]
    fn lx_buffer_to_string_matches_node_vectors_and_view_semantics() {
        let script=r#"auralis.register({search:()=>{
          const b=lx.utils.buffer.bufToString,a=new Uint8Array([99,0,128,255,42]);
          return {textHex:b('你好😀','hex'),arrayHex:b([257,-1,3.7,NaN,'65',null,undefined],'hex'),
            u16Hex:b(new Uint16Array([0x1234,0xabcd]),'hex'),viewHex:b(new DataView(a.buffer,1,3),'hex'),
            offsetHex:b(a.subarray(1,4),'hex'),abHex:b(a.buffer,'hex'),
            invalidUtf8:Array.from(b([0xf0,0x28,0x8c,0xbc,0xe2,0x82,0xc0,0xaf,0xff],'utf8'),s=>s.charCodeAt(0)),
            encodings:['hex','base64','base64url','ascii','binary','latin1'].map(e=>b([0xfb,0xff,65],e)),
            utf16Codes:Array.from(b([0xff,0xd8,65],'utf16le'),s=>s.charCodeAt(0)),
            aesHex:b(lx.utils.crypto.aesEncrypt('abc','aes-128-ecb','e82ckenh8dichen8',''),'hex'),
            aliases:['UTF-8','utf-8','ucs2','ucs-2','utf-16le'].map(e=>b([65,0],e)),
            default:b([65,66]),jsonBuffer:b({type:'Buffer',data:[65,255]},'hex'),
            hidden:typeof __hostBufferToString};}});"#;
        assert_eq!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).unwrap(),json!({
            "textHex":"607d3d00","arrayHex":"01ff0300410000","u16Hex":"34cd","viewHex":"",
            "offsetHex":"0080ff","abHex":"630080ff2a",
            "invalidUtf8":[65533,40,65533,65533,65533,65533,65533,65533],
            "encodings":["fbff41","+/9B","-_9B","{\u{7f}A","ûÿA","ûÿA"],
            "utf16Codes":[55551],"aesHex":"527f86669b8067f97d699b71fef4a51b",
            "aliases":["A\0","A\0","A","A","A"],"default":"AB","jsonBuffer":"41ff","hidden":"undefined"
        }));
    }

    #[test]
    fn lx_buffer_to_string_rejects_unknown_encoding_and_limits() {
        let script=r#"auralis.register({search:()=>{const b=lx.utils.buffer.bufToString,out=[];
          for(const format of ['unknown','',null,123]){try{b([65],format);out.push(false)}catch(e){out.push(e instanceof TypeError)}}
          for(const input of [null,{},1]){try{b(input,'hex');out.push(false)}catch(e){out.push(e instanceof TypeError)}}
          try{b({length:1024*1024+1},'hex');out.push(false)}catch(e){out.push(/1 MiB/.test(e.message))}
          out.push(['',null,0,false,NaN,true,{},'unknown'].every(format=>b([],format)===''));
          return out;}});"#;
        assert_eq!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).unwrap(),json!([true,true,true,true,true,true,true,true,true]));
    }

    #[test]
    fn lx_aes128_ecb_matches_node_padding_encoding_and_bytes() {
        let script=r#"auralis.register({search:()=>{
          const enc=lx.utils.crypto.aesEncrypt,hex=b=>Array.from(b,x=>x.toString(16).padStart(2,'0')).join('');
          const out=['','abc','你好😀','1234567890abcdef'].map(s=>hex(enc(s,'aes-128-ecb','e82ckenh8dichen8','')));
          out.push(hex(enc(new Uint8Array([0,128,255]),'aes-128-ecb',new Uint8Array(Array.from({length:16},(_,i)=>i)),null)));
          out.push(typeof __hostAes128Ecb);return out;}});"#;
        assert_eq!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).unwrap(),json!([
            "6aa3b102fbe7296ab0db9ea5c46ad12b","527f86669b8067f97d699b71fef4a51b",
            "16da0dbe8b67fe24238fc660e8dcabee","6b5b9dbc92b59028e04a705d2c53961b6aa3b102fbe7296ab0db9ea5c46ad12b",
            "d70b8b642881c56beacefe87b45e7ddc","undefined"
        ]));
    }

    #[test]
    fn lx_aes_rejects_invalid_key_iv_and_unimplemented_mode() {
        let script=r#"auralis.register({search:()=>{const failed=[];
          for(const args of [['abc','aes-128-ecb','short',''],['abc','aes-128-ecb','e82ckenh8dichen8','bad'],['abc','aes-128-cbc','e82ckenh8dichen8','1234567890abcdef']]) {
            try{lx.utils.crypto.aesEncrypt(...args);failed.push(false)}catch(e){failed.push(true)}
          }return failed;}});"#;
        assert_eq!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).unwrap(),json!([true,true,true]));
    }

    #[test]
    fn lx_md5_rejects_non_node_inputs_and_preserves_bounds() {
        let script=r#"auralis.register({search:()=>{const failures=[];
          for(const value of [null,undefined,1,{},[],new ArrayBuffer(1)]) {
            try{lx.utils.crypto.md5(value);failures.push(false)}catch(e){failures.push(e instanceof TypeError)}
          }
          try{lx.utils.crypto.md5('a'.repeat(1024*1024+1));failures.push(false)}catch(e){failures.push(/1 MiB/.test(e.message))}
          failures.push(typeof __hostMd5==='undefined');return failures;}});"#;
        assert_eq!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).unwrap(),json!([true,true,true,true,true,true,true,true]));
    }

    #[test]
    fn cancelled_request_never_reaches_host() {
        let script = "auralis.register({name:'Cancel',search:()=>{const cancel=lx.request('https://example.invalid',{},()=>{throw Error('cancelled callback ran')});cancel();return []}});";
        assert_eq!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).unwrap(), json!([]));
    }

    #[test]
    fn allocation_bomb_is_contained() {
        let script = "auralis.register({name:'Memory',search:()=>{const x=[];while(true)x.push(new Array(1024).fill('a'.repeat(1024)));}});";
        assert!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).is_err());
    }

    #[test]
    fn invalid_json_result_fails_without_waiting_for_timeout() {
        let started = Instant::now();
        let script = "auralis.register({name:'Invalid',search:()=>BigInt(1)});";
        assert!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn infinite_loop_is_interrupted() {
        let started = Instant::now();
        let script = "auralis.register({name:'Loop',search:()=>{while(true){}}});";
        assert!(execute_worker(json!({"script":script,"kind":"auralis","operation":"search"})).is_err());
        assert!(started.elapsed() < Duration::from_secs(15));
    }
}
