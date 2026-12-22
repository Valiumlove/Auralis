//! Explicit, debug-build-only source diagnostics. Never compiled into Release.
//! Reports are local evidence, not trusted script assertions or telemetry.
use super::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::Path;
use std::time::Instant;

thread_local! { static TRACE: RefCell<Option<Vec<Value>>> = const { RefCell::new(None) }; }
const MAX_EVENTS: usize = 640;
const MAX_TRACE_BYTES: usize = 512 * 1024;

pub(super) fn install(ctx: &rquickjs::Ctx<'_>) -> Result<(), String> {
    use std::cell::Cell;
    // The child emits bounded evidence messages; it receives no filesystem or
    // process capability. Its parent owns the output file and HTTP authority.
    let count = Cell::new(0usize);
    let bytes = Cell::new(0usize);
    let callback = rquickjs::Function::new(ctx.clone(), move |text: String| {
        if count.get() >= 513 || text.len()>4096 || bytes.get()+text.len()>MAX_TRACE_BYTES { return; }
        count.set(count.get()+1); bytes.set(bytes.get()+text.len());
        if let Ok(entry) = serde_json::from_str::<Value>(&text) {
            use std::io::Write;
            let mut output = std::io::stdout().lock();
            let _ = writeln!(output, "{}", json!({"event":"diagnostic","entry":entry}));
            let _ = output.flush();
        }
    }).map_err(|e|e.to_string())?;
    ctx.globals().set("__hostDiagnostic", callback).map_err(|e|e.to_string())?;
    ctx.eval::<(),_>(include_str!("diagnostics.js")).map_err(|_|"Debug diagnostic bootstrap failed".to_owned())?;
    Ok(())
}

pub(super) fn record(event: Value) {
    TRACE.with(|trace| {
        if let Some(events) = trace.borrow_mut().as_mut() {
            if events.len() < MAX_EVENTS { events.push(event); }
        }
    });
}

pub(super) fn host_http(input: &Value, reply: Option<&Value>) {
    let domain = input.get("url").and_then(Value::as_str)
        .and_then(|s| url::Url::parse(s).ok())
        .and_then(|u| u.host_str().map(str::to_owned));
    let mut event = json!({"type":"host.http","domain":domain});
    if let Some(reply) = reply {
        event["status"] = reply.get("status").cloned().unwrap_or(Value::Null);
        event["error"] = reply.get("error").cloned().unwrap_or(Value::Null);
    } else { event["phase"] = json!("dispatch"); }
    record(event);
}

fn summarize(value: &Value) -> Value {
    match value {
        Value::String(s) => json!({"type":"string","bytes":s.len()}),
        Value::Array(a) => json!({"type":"array","length":a.len()}),
        Value::Object(o) => json!({"type":"object","keys":o.keys().take(32).collect::<Vec<_>>()}),
        _ => value.clone(),
    }
}

/// Uses the same bounded worker, broker, deadlines and Job as normal calls.
pub fn diagnose(script: &str, operation: &str, params: Value) -> Value {
    diagnose_internal(script, operation, params).0
}

fn result_summary(result: &Result<Value, String>, operation: &str) -> Value {
    match result {
        Ok(value) => json!({"outcome":"returned","detail":if operation=="inspect" {value.clone()} else {summarize(value)}}),
        Err(error) => {
            let timeout = error=="Source execution exceeded 12 second limit"
                || error.starts_with("LX 音源初始化超过 12 秒限制")
                || error.starts_with("音源脚本顶层执行超过 12 秒限制")
                || error.starts_with("音源网络请求超时")
                || error.starts_with("音源解析超时")
                || error.starts_with("音源解析预算超时")
                || error.starts_with("音源进程超时或意外退出");
            json!({"outcome":if timeout {"timeout"} else {"error"},"detail":{"message":error}})
        },
    }
}

fn diagnose_internal(script: &str, operation: &str, params: Value) -> (Value, Option<Value>) {
    let kind = if script.contains("auralis.register") { "auralis" } else { "lx" };
    // Every diagnostic request gets an uninstrumented control. A facade- or
    // timing-only failure is not proof that a source needs a different host.
    let baseline_started = Instant::now();
    let baseline_result = process::invoke(json!({"script":script,"kind":kind,"operation":operation,"params":params}), &[]);
    let mut baseline = result_summary(&baseline_result, operation);
    baseline["elapsed_ms"] = json!(baseline_started.elapsed().as_millis() as u64);
    TRACE.with(|trace| *trace.borrow_mut() = Some(Vec::new()));
    struct Restore;
    impl Drop for Restore { fn drop(&mut self) { TRACE.with(|t| *t.borrow_mut() = None); } }
    let _restore = Restore;
    let started = Instant::now();
    let result = process::invoke(json!({"script":script,"kind":kind,"operation":operation,"params":params,"diagnostics":true}), &[]);
    let events = TRACE.with(|trace| trace.borrow_mut().take().unwrap_or_default());
    let mut report = result_summary(&result, operation);
    let raw_result = result.ok();
    let mut kept = Vec::new();
    let mut size = 0;
    for event in events {
        let n = serde_json::to_vec(&event).map(|v|v.len()).unwrap_or(MAX_TRACE_BYTES);
        if size+n > MAX_TRACE_BYTES { kept.push(json!({"type":"host.trace_truncated"})); break; }
        size += n; kept.push(event);
    }
    report["operation"]=json!(operation);
    report["params_summary"]=summarize(&params);
    report["elapsed_ms"]=json!(started.elapsed().as_millis() as u64);
    report["baseline"]=baseline;
    report["events"]=json!(kept);
    (report,raw_result)
}

/// Local command: script, JSON request plan, JSON output. No media is downloaded.
pub fn command_line() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(2).collect();
    if args.len()!=3 { return Err("usage: --auralis-source-diagnose <source.js> <plan.json> <report.json>".into()); }
    let script = String::from_utf8(repository::read_limited(Path::new(&args[0]), MAX_SCRIPT_BYTES)?)
        .map_err(|_|"Source must be UTF-8")?;
    let plan: Value = serde_json::from_slice(&repository::read_limited(Path::new(&args[1]), 128*1024)?)
        .map_err(|e|e.to_string())?;
    let requests = plan.get("requests").and_then(Value::as_array).ok_or("plan requires requests array")?;
    if requests.is_empty() || requests.len()>16 { return Err("diagnostic plan supports 1..16 requests".into()); }
    let mut reports = Vec::new();
    let mut results: Vec<Option<Value>> = Vec::new();
    for request in requests {
        let operation = request.get("operation").and_then(Value::as_str).ok_or("Missing operation")?;
        if !["inspect","get_song_url","search","get_lyrics","get_cover"].contains(&operation) { return Err("Unsupported diagnostic operation".into()); }
        let mut params = request.get("params").cloned().unwrap_or(json!({}));
        if let Some(index) = request.get("music_info_from_search").and_then(Value::as_u64) {
            let previous = results.get(index as usize).and_then(Option::as_ref);
            let songs = previous.and_then(|v|v.as_array().or_else(||v.get("songs").and_then(Value::as_array)).or_else(||v.get("list").and_then(Value::as_array)));
            let Some(song) = songs.and_then(|v|v.first()) else {
                reports.push(json!({"operation":operation,"outcome":"not_dispatched","detail":{"message":"Referenced real search did not return a song; no fabricated fixture dispatched"}}));
                results.push(None);
                continue;
            };
            params["musicInfo"] = song.get("musicInfo").filter(|v|v.is_object()).unwrap_or(song).clone();
        }
        let (report,result) = diagnose_internal(&script, operation, params);
        reports.push(report); results.push(result);
    }
    let report = json!({"debug_only":true,"source_sha256":SourceValidator::digest(script.as_bytes()),"source_bytes":script.len(),"limitations":["Script-generated trace entries are untrusted.","Facade wrapping and Promise observers can alter identity, timing and unhandled-rejection observations; compare to a non-diagnostic run.","Only explicit globalThis property probes and selected existing global data properties can be observed; absent bare identifiers and comparisons cannot be transparently intercepted.","Expected environment values require separate source/comparison evidence.","Original errors are local-only and may contain source-supplied secrets; review before sharing."],"runs":reports});
    let bytes = serde_json::to_vec_pretty(&report).map_err(|e|e.to_string())?;
    std::fs::write(Path::new(&args[2]), bytes).map_err(|e|e.to_string())?;
    println!("debug diagnostic report saved ({} runs); no playback performed", requests.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summaries_do_not_contain_argument_values_or_urls() {
        let value=json!({"token":"secret","url":"https://example.org/?key=secret"});
        let summary=summarize(&value).to_string();
        assert!(!summary.contains("secret"));
        assert!(!summary.contains("example.org"));
    }
    #[test]
    fn stack_overflow_is_not_misclassified_as_execution_timeout() {
        let error=Err("Maximum call stack size exceeded".to_owned());
        assert_eq!(result_summary(&error,"inspect")["outcome"],"error");
        let timeout=Err("Source execution exceeded 12 second limit".to_owned());
        assert_eq!(result_summary(&timeout,"get_song_url")["outcome"],"timeout");
    }
    #[test]
    fn parent_budget_timeout_and_closed_stdout_keep_distinct_outcomes() {
        for message in ["音源网络请求超时，请稍后重试","音源解析超时，请稍后重试"] {
            let timeout=Err(message.to_owned());
            assert_eq!(result_summary(&timeout,"get_song_url")["outcome"],"timeout");
        }
        let disconnected=Err("音源进程输出中断，未返回解析结果".to_owned());
        assert_eq!(result_summary(&disconnected,"get_song_url")["outcome"],"error");
    }
}
