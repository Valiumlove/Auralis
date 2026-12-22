use super::*;
use serde_json::{json,Value};
use std::io::{BufRead,BufReader,Write};
use std::process::{Command,Stdio};
use std::sync::{Arc,Mutex,mpsc};
use std::sync::atomic::{AtomicBool,Ordering};
use std::time::{Duration,Instant};

const LEGACY_SOURCE_OPERATION_BUDGET:Duration=Duration::from_secs(22);
const SOURCE_WORKER_KILL_BUDGET:Duration=Duration::from_secs(24);
const SOURCE_WORKER_NETWORK_CALL_LIMIT:usize=16;
const SOURCE_WORKER_ENV_ALLOWLIST:[&str;3]=["SystemRoot","WINDIR","SYSTEMDRIVE"];
const SOURCE_WORKER_CPU_TIME_TICKS:i64=12*10_000_000;
const SOURCE_WORKER_MEMORY_LIMIT:usize=192*1024*1024;
const SOURCE_WORKER_PROCESS_LIMIT:u32=1;

#[derive(Clone,Copy)]
enum WorkerPhase { WaitingWorker, Http }

struct WorkerDiagnostics {
    started:Instant,
    budget:Duration,
    phase:WorkerPhase,
    network_calls:usize,
}

enum WorkerExit { Code(i32), NoCode, StillRunning, Unavailable }

struct WorkerFailure { message:&'static str, diagnostic:String }

impl WorkerDiagnostics {
    fn new(budget:Duration)->Self {
        Self { started:Instant::now(), budget, phase:WorkerPhase::WaitingWorker, network_calls:0 }
    }
    fn deadline(&self)->Instant { self.started+self.budget }
    fn context_at(&self,now:Instant)->String {
        let phase=match self.phase {WorkerPhase::WaitingWorker=>"waiting-worker",WorkerPhase::Http=>"http"};
        format!("phase={phase}, elapsed_ms={}, budget_ms={}, network_calls={}",
            now.saturating_duration_since(self.started).as_millis(),self.budget.as_millis(),self.network_calls)
    }
    fn timeout_at(&self,now:Instant)->WorkerFailure {
        let message=match self.phase {
            WorkerPhase::WaitingWorker=>"音源解析超时，请稍后重试",
            WorkerPhase::Http=>"音源网络请求超时，请稍后重试",
        };
        WorkerFailure { message, diagnostic:format!("音源解析预算超时（已隔离；{}）",self.context_at(now)) }
    }
    fn disconnected_at(&self,now:Instant,exit:WorkerExit)->WorkerFailure {
        let exit_code=match exit {
            WorkerExit::Code(code)=>code.to_string(),WorkerExit::NoCode=>"unavailable".into(),
            WorkerExit::StillRunning=>"still-running".into(),WorkerExit::Unavailable=>"status-unavailable".into(),
        };
        WorkerFailure {
            message:"音源进程输出中断，未返回解析结果",
            diagnostic:format!("音源进程输出中断，未收到结果（已隔离；{}, exit_code={exit_code}）",self.context_at(now)),
        }
    }
}

fn observe_worker_exit(child:&Arc<Mutex<std::process::Child>>)->WorkerExit {
    match child.lock().ok().and_then(|mut child|child.try_wait().ok()) {
        Some(Some(status))=>status.code().map(WorkerExit::Code).unwrap_or(WorkerExit::NoCode),
        Some(None)=>WorkerExit::StillRunning,
        None=>WorkerExit::Unavailable,
    }
}

fn record_worker_failure(failure:WorkerFailure)->String {
    // Only host-owned phase/timing/count/exit data enters these diagnostics.
    crate::logger::warn("source-worker",&failure.diagnostic);
    failure.message.to_owned()
}

fn encode_worker_http_reply(reply:&Value)->Result<String,String>{
    let encoded=serde_json::to_string(reply).map_err(|e|e.to_string())?;
    // The child counts the terminating newline in its bounded protocol read.
    if encoded.len()>=MAX_MESSAGE_BYTES {return Err("音源网络响应编码后超过通信限制".into());}
    Ok(encoded)
}

fn receive_worker_message(
    rx:&mpsc::Receiver<Result<String,String>>,diagnostic:&WorkerDiagnostics,cancelled:&AtomicBool,
    child_exit:impl FnOnce()->WorkerExit,
)->Result<String,String> {
    loop {
        if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
        let now=Instant::now();
        let remaining=diagnostic.deadline().saturating_duration_since(now);
        if remaining.is_zero(){return Err(record_worker_failure(diagnostic.timeout_at(now)));}
        match rx.recv_timeout(remaining.min(Duration::from_millis(40))) {
            Ok(message)=>return message,
            Err(mpsc::RecvTimeoutError::Timeout)=>{},
            Err(mpsc::RecvTimeoutError::Disconnected)=>return Err(record_worker_failure(
                diagnostic.disconnected_at(Instant::now(),child_exit()))),
        }
    }
}

pub(super) fn read_line_bounded(reader:&mut impl BufRead, limit:usize)->Result<Option<String>,String> {
    let mut result=Vec::new();
    loop {
        let chunk=reader.fill_buf().map_err(|_|"脚本通信读取失败")?;
        if chunk.is_empty() {if result.is_empty(){return Ok(None);} break;}
        let n=chunk.iter().position(|b|*b==b'\n').map(|i|i+1).unwrap_or(chunk.len());
        if result.len()+n>limit {return Err("脚本通信消息超过限制".into());}
        let end=chunk[n-1]==b'\n'; result.extend_from_slice(&chunk[..n]); reader.consume(n);
        if end {break;}
    }
    String::from_utf8(result).map(Some).map_err(|_|"脚本通信不是 UTF-8".into())
}
pub fn worker_main(){
    let result=(|| -> Result<Value,String> {
        let first=read_line_bounded(&mut BufReader::new(std::io::stdin()),MAX_MESSAGE_BYTES)?.ok_or("缺少音源请求")?;
        let request:Value=serde_json::from_str(&first).map_err(|_|"无效的音源请求")?;
        runtime::execute_worker(request)
    })();
    let output=match result {Ok(value)=>json!({"event":"result","ok":true,"value":value}),Err(error)=>json!({"event":"result","ok":false,"error":error})};
    let text=serde_json::to_string(&output).unwrap_or_default();
    if text.len()<=MAX_MESSAGE_BYTES { let mut out=std::io::stdout().lock(); let _=writeln!(out,"{text}"); let _=out.flush(); }
}
pub(super) fn invoke(request:Value,domains:&[String])->Result<Value,String>{
    invoke_with_timeout_and_cancel(request,domains,LEGACY_SOURCE_OPERATION_BUDGET,Arc::new(AtomicBool::new(false)))
}

/// Runs a source operation with a caller-provided wall-clock budget. The
/// isolated worker, environment allowlist, job limits, message bounds and
/// broker validation are identical to `invoke`; only the parent deadline is
/// shorter for auto-fallback attempts.
pub(super) fn invoke_with_timeout(request:Value,domains:&[String],timeout:Duration)->Result<Value,String>{
    invoke_with_timeout_and_cancel(request,domains,timeout,Arc::new(AtomicBool::new(false)))
}

pub(super) fn invoke_with_timeout_and_cancel(request:Value,domains:&[String],timeout:Duration,cancelled:Arc<AtomicBool>)->Result<Value,String>{
    if timeout.is_zero(){return Err("音源操作超时".into());}
    let mut diagnostic=WorkerDiagnostics::new(timeout);
    let deadline=diagnostic.deadline();
    if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
    static WORKERS:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
    if WORKERS.fetch_add(1,Ordering::SeqCst)>=3 {WORKERS.fetch_sub(1,Ordering::SeqCst);return Err("音源繁忙，请稍后重试".into());}
    struct Permit; impl Drop for Permit {fn drop(&mut self){WORKERS.fetch_sub(1,Ordering::SeqCst);}} let _permit=Permit;
    let encoded=serde_json::to_string(&request).map_err(|e|e.to_string())?;
    if encoded.len()>MAX_MESSAGE_BYTES { return Err("音源请求过大".into()); }
    let exe=std::env::current_exe().map_err(|e|e.to_string())?;
    let exe=if exe.file_stem().and_then(|s|s.to_str())==Some("Auralis") {exe}
        else {
            // Cargo integration tests run from target/<profile>/deps. Never
            // launch a test harness and mistake it for a source worker.
            let base=exe.parent().ok_or("无法定位音源工作进程")?;
            base.ancestors().take(7).filter(|p|p.file_name().is_some_and(|n|n=="debug"||n=="release"))
                .map(|p|p.join("Auralis.exe")).find(|p|p.is_file()).ok_or("请先构建 Auralis 可执行文件以运行独立音源工作进程")?
        };
    let mut cmd=Command::new(exe);
    cmd.arg("--auralis-source-worker").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    cmd.env_clear();
    for key in SOURCE_WORKER_ENV_ALLOWLIST {if let Some(v)=std::env::var_os(key){cmd.env(key,v);}}
    #[cfg(windows)] {use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000);}
    let mut child=cmd.spawn().map_err(|_|"无法启动音源隔离进程")?;
    #[cfg(windows)]
    let _job=match job::Job::attach(&child) {Ok(job)=>job,Err(e)=>{let _=child.kill();let _=child.wait();return Err(e);}};
    let mut input=child.stdin.take().ok_or("工作进程输入不可用")?;
    let output=child.stdout.take().ok_or("工作进程输出不可用")?;
    let child=Arc::new(Mutex::new(child));
    let exit_child=child.clone();
    struct Cleanup(Arc<Mutex<std::process::Child>>);
    impl Drop for Cleanup {fn drop(&mut self){if let Ok(mut child)=self.0.lock(){let _=child.kill();let _=child.wait();}}}
    let _cleanup=Cleanup(child.clone());
    let (done_tx,done_rx)=mpsc::channel::<()>();
    struct Signal(mpsc::Sender<()>); impl Drop for Signal {fn drop(&mut self){let _=self.0.send(());}} let _signal=Signal(done_tx);
    std::thread::spawn(move || {if done_rx.recv_timeout(SOURCE_WORKER_KILL_BUDGET).is_err(){if let Ok(mut child)=child.lock(){let _=child.kill();}}});
    let(tx,rx)=mpsc::sync_channel(2);
    std::thread::spawn(move || {
        let mut reader=BufReader::new(output);
        loop {match read_line_bounded(&mut reader,MAX_MESSAGE_BYTES) {
            Ok(Some(line))=>{if tx.send(Ok(line)).is_err(){break;}},
            Ok(None)=>break,Err(e)=>{let _=tx.send(Err(e));break;}
        }}
    });
    writeln!(input,"{encoded}").and_then(|_|input.flush()).map_err(|_|"无法发送音源工作请求")?;
    loop {
        if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
        let line=receive_worker_message(&rx,&diagnostic,&cancelled,||observe_worker_exit(&exit_child))?;
        let message:Value=serde_json::from_str(&line).map_err(|_|"音源工作进程消息格式错误")?;
        match message.get("event").and_then(Value::as_str){
            Some("http")=>{
                diagnostic.phase=WorkerPhase::Http;
                diagnostic.network_calls+=1; if diagnostic.network_calls>SOURCE_WORKER_NETWORK_CALL_LIMIT {return Err("单次音源操作超过 16 次网络请求限制".into());}
                #[cfg(debug_assertions)]
                super::diagnostics::host_http(message.get("request").unwrap_or(&Value::Null), None);
                let remaining=deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero(){return Err(record_worker_failure(diagnostic.timeout_at(Instant::now())));}
                let broker_timeout=remaining.min(Duration::from_secs(8));
                let reply=match broker::request_with_timeout_and_cancel(message.get("request").cloned().ok_or("缺少网络请求")?,domains,1024*1024,broker_timeout,cancelled.clone()){
                    Ok(value)=>value,Err(error)=>json!({"ok":false,"error":error})
                };
                if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
                // Preserve the HTTP phase if DNS/request/read consumed the
                // operation budget; do not expose the broker's raw error.
                if Instant::now()>=deadline {return Err(record_worker_failure(diagnostic.timeout_at(Instant::now())));}
                #[cfg(debug_assertions)]
                super::diagnostics::host_http(message.get("request").unwrap_or(&Value::Null), Some(&reply));
                let encoded=encode_worker_http_reply(&reply)?;
                writeln!(input,"{encoded}").and_then(|_|input.flush()).map_err(|_|"音源请求已取消")?;
                diagnostic.phase=WorkerPhase::WaitingWorker;
            },
            #[cfg(debug_assertions)]
            Some("diagnostic")=>{
                super::diagnostics::record(message.get("entry").cloned().unwrap_or(Value::Null));
            },
            Some("result")=>{
                return if message.get("ok").and_then(Value::as_bool)==Some(true){Ok(message.get("value").cloned().unwrap_or(Value::Null))}
                else{Err(message.get("error").and_then(Value::as_str).unwrap_or("音源执行失败").chars().take(1024).collect())};
            },
            _=>return Err("未知音源消息类型".into()),
        }
    }
}
#[cfg(windows)]
mod job {
    use super::{SOURCE_WORKER_CPU_TIME_TICKS,SOURCE_WORKER_MEMORY_LIMIT,SOURCE_WORKER_PROCESS_LIMIT};
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{CloseHandle,HANDLE};
    use windows::Win32::System::JobObjects::*;
    pub struct Job(HANDLE);
    impl Job {pub fn attach(child:&std::process::Child)->Result<Self,String>{unsafe{
        let handle=CreateJobObjectW(None,None).map_err(|_|"无法建立音源 Job 隔离；拒绝执行")?;
        let job=Self(handle);
        let mut info=JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE|JOB_OBJECT_LIMIT_ACTIVE_PROCESS|JOB_OBJECT_LIMIT_PROCESS_MEMORY|JOB_OBJECT_LIMIT_PROCESS_TIME|JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        info.BasicLimitInformation.ActiveProcessLimit=SOURCE_WORKER_PROCESS_LIMIT;
        info.BasicLimitInformation.PerProcessUserTimeLimit=SOURCE_WORKER_CPU_TIME_TICKS;
        info.ProcessMemoryLimit=SOURCE_WORKER_MEMORY_LIMIT;
        SetInformationJobObject(handle,JobObjectExtendedLimitInformation,&info as *const _ as *const _,std::mem::size_of_val(&info) as u32).map_err(|_|"设置音源资源限制失败")?;
        AssignProcessToJobObject(handle,HANDLE(child.as_raw_handle())).map_err(|_|"无法将音源进程放入隔离 Job；拒绝执行")?;
        Ok(job)
    }}}
    impl Drop for Job {fn drop(&mut self){unsafe{let _=CloseHandle(self.0);}}}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallback_deadlines_do_not_change_legacy_worker_isolation_limits(){
        assert_eq!(LEGACY_SOURCE_OPERATION_BUDGET,Duration::from_secs(22));
        assert_eq!(SOURCE_WORKER_KILL_BUDGET,Duration::from_secs(24));
        assert_eq!(SOURCE_WORKER_NETWORK_CALL_LIMIT,16);
        assert_eq!(SOURCE_WORKER_ENV_ALLOWLIST,["SystemRoot","WINDIR","SYSTEMDRIVE"]);
        assert_eq!(SOURCE_WORKER_CPU_TIME_TICKS,120_000_000);
        assert_eq!(SOURCE_WORKER_MEMORY_LIMIT,192*1024*1024);
        assert_eq!(SOURCE_WORKER_PROCESS_LIMIT,1);
        assert_eq!(MAX_MESSAGE_BYTES,4*1024*1024);
    }
    #[test]
    fn worker_protocol_reader_enforces_the_existing_message_bound(){
        let mut accepted=std::io::Cursor::new(b"abc\n".to_vec());
        assert_eq!(read_line_bounded(&mut accepted,4).unwrap().as_deref(),Some("abc\n"));
        let mut oversized=std::io::Cursor::new(b"abcde\n".to_vec());
        assert!(read_line_bounded(&mut oversized,4).unwrap_err().contains("超过限制"));
    }
    #[test]
    fn binary_probe_text_still_fits_the_existing_worker_reply_limit(){
        let headers=std::collections::BTreeMap::from([("content-type".to_owned(),"audio/mpeg".to_owned())]);
        let reply=broker::script_http_response(206,headers,&[0xff;1024]);
        let encoded=encode_worker_http_reply(&reply).unwrap();
        assert!(encoded.len()+1<=MAX_MESSAGE_BYTES);
        assert_eq!(serde_json::from_str::<Value>(&encoded).unwrap()["statusCode"],206);

        // A bounded raw HTTP response may expand through JSON escaping and
        // duplicate body/rawBody fields. Never send an oversized protocol line.
        let reply=broker::script_http_response(200,Default::default(),&vec![0;1024*1024]);
        assert_eq!(encode_worker_http_reply(&reply).unwrap_err(),"音源网络响应编码后超过通信限制");
    }
    #[test]
    fn worker_reply_limit_includes_the_terminating_newline(){
        let largest=Value::String("a".repeat(MAX_MESSAGE_BYTES-3));
        let encoded=encode_worker_http_reply(&largest).unwrap();
        assert_eq!(encoded.len()+1,MAX_MESSAGE_BYTES);
        let oversized=Value::String("a".repeat(MAX_MESSAGE_BYTES-2));
        assert!(encode_worker_http_reply(&oversized).is_err());
    }
    #[test]
    fn waiting_worker_budget_and_closed_stdout_report_distinct_failures(){
        let cancelled=AtomicBool::new(false);
        let (_sender,rx)=mpsc::channel::<Result<String,String>>();
        let diagnostic=WorkerDiagnostics::new(Duration::from_millis(20));
        let timeout=receive_worker_message(&rx,&diagnostic,&cancelled,||panic!("open stdout must not query child exit")).unwrap_err();
        assert_eq!(timeout,"音源解析超时，请稍后重试");
        let failure=diagnostic.timeout_at(diagnostic.deadline());
        assert!(failure.diagnostic.contains("phase=waiting-worker"));
        assert!(failure.diagnostic.contains("budget_ms=20, network_calls=0"));
        assert!(!failure.diagnostic.contains("exit_code="));

        let (sender,rx)=mpsc::channel::<Result<String,String>>();
        drop(sender);
        let diagnostic=WorkerDiagnostics::new(Duration::from_secs(1));
        let disconnected=receive_worker_message(&rx,&diagnostic,&cancelled,||WorkerExit::Code(23)).unwrap_err();
        assert_eq!(disconnected,"音源进程输出中断，未返回解析结果");
        let failure=diagnostic.disconnected_at(diagnostic.started,WorkerExit::Code(23));
        assert!(failure.diagnostic.contains("exit_code=23"));
        assert!(!failure.diagnostic.starts_with("音源解析预算超时"));
    }
    #[test]
    fn http_budget_diagnostic_contains_only_host_owned_state(){
        let mut diagnostic=WorkerDiagnostics::new(Duration::from_secs(6));
        diagnostic.phase=WorkerPhase::Http;
        diagnostic.network_calls=3;
        let failure=diagnostic.timeout_at(diagnostic.deadline());
        assert_eq!(failure.message,"音源网络请求超时，请稍后重试");
        assert_eq!(failure.diagnostic,
            "音源解析预算超时（已隔离；phase=http, elapsed_ms=6000, budget_ms=6000, network_calls=3）");
        // A consumed broker budget remains an HTTP timeout even if stdout
        // subsequently closes; it must not become a worker-crash diagnosis.
        diagnostic.started=Instant::now()-Duration::from_secs(6);
        let (sender,rx)=mpsc::channel::<Result<String,String>>();
        drop(sender);
        let error=receive_worker_message(&rx,&diagnostic,&AtomicBool::new(false),
            ||panic!("expired HTTP budget must not query child exit")).unwrap_err();
        assert_eq!(error,"音源网络请求超时，请稍后重试");
    }
    #[test]
    fn cancellation_keeps_its_own_error_without_timeout_or_exit_diagnostics(){
        let (sender,rx)=mpsc::channel::<Result<String,String>>();
        drop(sender);
        let diagnostic=WorkerDiagnostics::new(Duration::from_secs(1));
        assert_eq!(receive_worker_message(&rx,&diagnostic,&AtomicBool::new(true),
            ||panic!("cancelled requests must not query child exit")).unwrap_err(),
            "自动换源请求已取消");
    }
}
