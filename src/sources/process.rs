use super::*;
use serde_json::{json,Value};
use std::io::{BufRead,BufReader,Write};
use std::process::{Command,Stdio};
use std::sync::{Arc,Mutex,mpsc};
use std::time::{Duration,Instant};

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
    static WORKERS:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
    use std::sync::atomic::Ordering;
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
    for key in ["SystemRoot","WINDIR","SYSTEMDRIVE"] {if let Some(v)=std::env::var_os(key){cmd.env(key,v);}}
    #[cfg(windows)] {use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000);}
    let mut child=cmd.spawn().map_err(|_|"无法启动音源隔离进程")?;
    #[cfg(windows)]
    let _job=match job::Job::attach(&child) {Ok(job)=>job,Err(e)=>{let _=child.kill();let _=child.wait();return Err(e);}};
    let mut input=child.stdin.take().ok_or("工作进程输入不可用")?;
    let output=child.stdout.take().ok_or("工作进程输出不可用")?;
    let child=Arc::new(Mutex::new(child));
    struct Cleanup(Arc<Mutex<std::process::Child>>);
    impl Drop for Cleanup {fn drop(&mut self){if let Ok(mut child)=self.0.lock(){let _=child.kill();let _=child.wait();}}}
    let _cleanup=Cleanup(child.clone());
    let (done_tx,done_rx)=mpsc::channel::<()>();
    struct Signal(mpsc::Sender<()>); impl Drop for Signal {fn drop(&mut self){let _=self.0.send(());}} let _signal=Signal(done_tx);
    std::thread::spawn(move || {if done_rx.recv_timeout(Duration::from_secs(24)).is_err(){if let Ok(mut child)=child.lock(){let _=child.kill();}}});
    let(tx,rx)=mpsc::sync_channel(2);
    std::thread::spawn(move || {
        let mut reader=BufReader::new(output);
        loop {match read_line_bounded(&mut reader,MAX_MESSAGE_BYTES) {
            Ok(Some(line))=>{if tx.send(Ok(line)).is_err(){break;}},
            Ok(None)=>break,Err(e)=>{let _=tx.send(Err(e));break;}
        }}
    });
    writeln!(input,"{encoded}").and_then(|_|input.flush()).map_err(|_|"无法发送音源工作请求")?;
    let deadline=Instant::now()+Duration::from_secs(22); let mut network_calls=0;
    loop {
        let remaining=deadline.saturating_duration_since(Instant::now());
        let line=rx.recv_timeout(remaining).map_err(|_|"音源进程超时或意外退出（已隔离）")??;
        let message:Value=serde_json::from_str(&line).map_err(|_|"音源工作进程消息格式错误")?;
        match message.get("event").and_then(Value::as_str){
            Some("http")=>{
                network_calls+=1; if network_calls>16 {return Err("单次音源操作超过 16 次网络请求限制".into());}
                #[cfg(debug_assertions)]
                super::diagnostics::host_http(message.get("request").unwrap_or(&Value::Null), None);
                let reply=match broker::request(message.get("request").cloned().ok_or("缺少网络请求")?,domains,1024*1024){
                    Ok(value)=>value,Err(error)=>json!({"ok":false,"error":error})
                };
                #[cfg(debug_assertions)]
                super::diagnostics::host_http(message.get("request").unwrap_or(&Value::Null), Some(&reply));
                let encoded=serde_json::to_string(&reply).map_err(|e|e.to_string())?;
                writeln!(input,"{encoded}").and_then(|_|input.flush()).map_err(|_|"音源请求已取消")?;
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
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{CloseHandle,HANDLE};
    use windows::Win32::System::JobObjects::*;
    pub struct Job(HANDLE);
    impl Job {pub fn attach(child:&std::process::Child)->Result<Self,String>{unsafe{
        let handle=CreateJobObjectW(None,None).map_err(|_|"无法建立音源 Job 隔离；拒绝执行")?;
        let job=Self(handle);
        let mut info=JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE|JOB_OBJECT_LIMIT_ACTIVE_PROCESS|JOB_OBJECT_LIMIT_PROCESS_MEMORY|JOB_OBJECT_LIMIT_PROCESS_TIME|JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        info.BasicLimitInformation.ActiveProcessLimit=1;
        info.BasicLimitInformation.PerProcessUserTimeLimit=12*10_000_000;
        info.ProcessMemoryLimit=192*1024*1024;
        SetInformationJobObject(handle,JobObjectExtendedLimitInformation,&info as *const _ as *const _,std::mem::size_of_val(&info) as u32).map_err(|_|"设置音源资源限制失败")?;
        AssignProcessToJobObject(handle,HANDLE(child.as_raw_handle())).map_err(|_|"无法将音源进程放入隔离 Job；拒绝执行")?;
        Ok(job)
    }}}
    impl Drop for Job {fn drop(&mut self){unsafe{let _=CloseHandle(self.0);}}}
}
