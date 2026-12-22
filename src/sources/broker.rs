//! The only network authority available to source scripts. No browser cookies,
//! platform account settings, system proxy credentials or filesystem are exposed.
use super::*;
use reqwest::{redirect::Policy, Method};
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool,Ordering};
use std::time::{Duration, Instant};
use url::Url;

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a,b,c,_]=ip.octets();
            !(a==0 || a==10 || a==127 || a>=224 || (a==100 && (64..=127).contains(&b))
                || (a==169 && b==254) || (a==172 && (16..=31).contains(&b))
                || (a==192 && (b==168 || b==0 || (b==88 && c==99)))
                || (a==198 && (b==18 || b==19 || (b==51 && c==100)))
                || (a==203 && b==0 && c==113))
        },
        IpAddr::V6(ip) => {
            if let Some(v4)=ip.to_ipv4_mapped() { return is_public_ip(IpAddr::V4(v4)); }
            let s=ip.segments();
            // Only globally routed unicast; deny transition, documentation, LAN,
            // multicast, loopback and link-local prefixes conservatively.
            (s[0] & 0xe000)==0x2000 && s[0]!=0x2002
                && !(s[0]==0x2001 && (s[1] < 0x0200 || s[1]==0x0db8))
        }
    }
}
pub fn validate_url(value:&str, domains:&[String]) -> Result<(Url,Vec<SocketAddr>),String> {
    validate_url_with_dns_timeout(value,domains,Duration::from_secs(9))
}
fn validate_url_with_dns_timeout(value:&str, domains:&[String], dns_timeout:Duration) -> Result<(Url,Vec<SocketAddr>),String> {
    if value.len()>8192 { return Err("网络地址过长".into()); }
    let url=Url::parse(value).map_err(|_|"网络地址无效")?;
    if !matches!(url.scheme(),"https"|"http") || !url.username().is_empty() || url.password().is_some() {
        return Err("只允许不含内嵌凭据的 HTTP(S) 地址".into());
    }
    let host=url.host_str().ok_or("网络地址缺少主机名")?.trim_matches(['[',']']);
    if host.ends_with('.') || host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost")
        || host.to_ascii_lowercase().ends_with(".local") || host.to_ascii_lowercase().ends_with(".internal") {
        return Err("音源不能访问本机或局域网".into());
    }
    if !domains.is_empty() && !domains.iter().any(|d|d.eq_ignore_ascii_case(host)) { return Err("音源请求的主机未在网络权限中声明".into()); }
    let port=url.port_or_known_default().ok_or("未知网络端口")?;
    if port!=80 && port!=443 { return Err("音源只能使用 HTTP/HTTPS 标准端口".into()); }
    let addresses=if let Ok(ip)=host.parse::<IpAddr>() { vec![SocketAddr::new(ip,port)] }
        else {
            let host=host.to_owned();
            let (tx,rx)=std::sync::mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let result=(host.as_str(),port).to_socket_addrs().map(|items|items.take(32).collect::<Vec<_>>());
                let result=match result{
                    Ok(items) if !items.is_empty()&&items.iter().all(|a|matches!(a.ip(),IpAddr::V4(v) if v.octets()[0]==198&&(v.octets()[1]==18||v.octets()[1]==19)))=>public_dns(&host,port),
                    other=>other,
                };
                let _=tx.send(result);
            });
            rx.recv_timeout(dns_timeout.min(Duration::from_secs(9))).map_err(|_|"音源 DNS 解析超时")?.map_err(|_|"音源域名解析失败")?
        };
    if addresses.is_empty() || addresses.iter().any(|a|!is_public_ip(a.ip())) { return Err("音源域名指向非公网地址，已拒绝".into()); }
    Ok((url,addresses))
}
// Fake-IP proxy DNS uses reserved 198.18/15. Never connect to that space or
// weaken SSRF checks. Resolve only that case through a fixed, TLS-verified,
// public DoH service with its socket address pinned; validate every answer.
fn public_dns(host:&str,port:u16)->std::io::Result<Vec<SocketAddr>>{
    let fail=||std::io::Error::other("Public DNS resolution failed");
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async{
        for (resolver,ip,path) in [("cloudflare-dns.com","1.1.1.1","dns-query"),("dns.alidns.com","223.5.5.5","resolve")]{
            let socket=SocketAddr::new(ip.parse::<IpAddr>().map_err(|_|fail())?,443);
            let client=match reqwest::Client::builder().no_proxy().redirect(Policy::none()).timeout(Duration::from_secs(3)).resolve(resolver,socket).build(){Ok(c)=>c,Err(_)=>continue};
            let mut endpoint=Url::parse(&format!("https://{resolver}/{path}")).map_err(|_|fail())?;
            endpoint.query_pairs_mut().append_pair("name",host).append_pair("type","A");
            let response=match client.get(endpoint).header("Accept","application/dns-json").send().await{Ok(r) if r.status().is_success()=>r,_=>continue};
            if response.content_length().is_some_and(|n|n>32*1024){continue;}
            let mut bytes=Vec::new();let mut response=response;let mut good=true;
            loop{match response.chunk().await{Ok(Some(chunk))if bytes.len()+chunk.len()<=32*1024=>bytes.extend_from_slice(&chunk),Ok(None)=>break,_=>{good=false;break;}}}
            if !good{continue;}
            let value:Value=match serde_json::from_slice(&bytes){Ok(v)=>v,Err(_)=>continue};
            if value.get("Status").and_then(Value::as_u64)!=Some(0){continue;}
            let addresses:Vec<_>=value.get("Answer").and_then(Value::as_array).into_iter().flatten()
                .filter(|a|a.get("type").and_then(Value::as_u64)==Some(1))
                .filter_map(|a|a.get("data").and_then(Value::as_str).and_then(|s|s.parse::<IpAddr>().ok())).map(|ip|SocketAddr::new(ip,port)).take(32).collect();
            if !addresses.is_empty()&&addresses.iter().all(|a|is_public_ip(a.ip())){return Ok(addresses);}
        }
        Err(fail())
    })
}
pub fn validate_install_url(value:&str) -> Result<String,String> {
    let (url,_)=validate_url(value,&[])?;
    if url.scheme()!="https" || url.query().is_some() || url.fragment().is_some() { return Err("安装/更新地址必须为 HTTPS 直接脚本链接，不含查询凭据或片段".into()); }
    Ok(url.to_string())
}
const MAX_REQUEST_REDIRECTS: usize = 5;
const LEGACY_BROKER_REQUEST_BUDGET:Duration=Duration::from_secs(8);

#[derive(Clone,Copy)]
enum ResponseText { LxCompatible, Utf8Script }

fn broker_timeout(requested:Duration)->Duration{requested.min(LEGACY_BROKER_REQUEST_BUDGET)}
fn response_size_within(content_length:Option<u64>,limit:usize)->bool{content_length.is_none_or(|length|length<=limit as u64)}
fn append_size_within(current:usize,chunk:usize,limit:usize)->bool{current.checked_add(chunk).is_some_and(|total|total<=limit)}

pub(super) fn script_http_response(status:u16,headers:BTreeMap<String,String>,bytes:&[u8])->Value{
    // LX converts resp.raw with Node Buffer.toString() before attempting JSON.
    // Match its UTF-8 replacement semantics so bounded audio Range responses
    // still deliver their real status/headers to a source playback probe.
    let raw=String::from_utf8_lossy(bytes).into_owned();
    let body:Value=serde_json::from_str(&raw).unwrap_or_else(|_|Value::String(raw.clone()));
    json!({"ok":true,"status":status,"statusCode":status,"headers":headers,"body":body,"rawBody":raw})
}

fn http_response(status:u16,headers:BTreeMap<String,String>,bytes:&[u8],text:ResponseText)->Result<Value,String>{
    if matches!(text,ResponseText::Utf8Script) {
        std::str::from_utf8(bytes).map_err(|_|"音源脚本必须为 UTF-8 文本；旧版本未更改")?;
    }
    Ok(script_http_response(status,headers,bytes))
}

fn request_remaining(deadline:Instant,now:Instant)->Result<Duration,String>{
    deadline.checked_duration_since(now).filter(|remaining|!remaining.is_zero())
        .ok_or_else(||"音源网络请求总时间超限".into())
}

async fn wait_for_cancel(cancelled:Arc<AtomicBool>){
    while !cancelled.load(Ordering::Relaxed){tokio::time::sleep(Duration::from_millis(20)).await;}
}

async fn validate_url_cancellable(value:&str,domains:&[String],timeout:Duration,cancelled:Arc<AtomicBool>)->Result<(Url,Vec<SocketAddr>),String>{
    if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
    if timeout.is_zero(){return Err("音源 DNS 解析超时".into());}
    let value=value.to_owned();let domains=domains.to_vec();
    let (sender,resolver)=tokio::sync::oneshot::channel();
    // Do not put blocking system DNS on this short-lived runtime: dropping a
    // runtime waits for spawn_blocking tasks even after cancellation. The
    // original resolver deadline and public-address checks remain unchanged.
    std::thread::Builder::new().name("source-dns-validation".into()).spawn(move||{
        let _=sender.send(validate_url_with_dns_timeout(&value,&domains,timeout));
    }).map_err(|_|"无法启动音源 DNS 校验")?;
    tokio::select!{
        biased;
        _=wait_for_cancel(cancelled.clone())=>Err("自动换源请求已取消".into()),
        result=tokio::time::timeout(timeout,resolver)=>result.map_err(|_|"音源 DNS 解析超时")?.map_err(|_|"音源 DNS 校验任务失败")?,
    }
}

/// Redirect decisions are explicit: reqwest never follows an unchecked target.
/// The caller validates/pins the returned URL before opening its connection.
fn redirect_target(current:&Url,location:&str,status:u16,followed:usize,method:&Method,has_body:bool)
    ->Result<(Url,Method,bool,bool),String>{
    if followed>=MAX_REQUEST_REDIRECTS {return Err("音源请求重定向超过 5 跳".into());}
    if !matches!(status,301|302|303|307|308) {return Err("不支持的音源重定向状态".into());}
    let mut next=current.join(location).map_err(|_|"音源重定向地址无效")?;
    next.set_fragment(None);
    let cross_origin=current.origin()!=next.origin();
    let drop_body=status==303 && *method!=Method::HEAD
        || matches!(status,301|302) && *method==Method::POST;
    let next_method=if drop_body {Method::GET}else{method.clone()};
    // 307/308 cannot safely turn a POST into a GET. Never forward its payload
    // or another non-read-only method to a different origin.
    if cross_origin && ((next_method!=Method::GET && next_method!=Method::HEAD) || has_body&&!drop_body){
        return Err("禁止跨域重定向转发请求正文或非只读方法".into());
    }
    Ok((next,next_method,drop_body,cross_origin))
}

fn redirect_headers(headers:&mut reqwest::header::HeaderMap,cross_origin:bool,drop_body:bool){
    if cross_origin {
        // Clear all caller headers, including nonstandard token names and
        // Referer. This mutates the carried state; later hops cannot restore it.
        headers.clear();
    } else if drop_body {
        headers.remove(reqwest::header::CONTENT_TYPE);
        headers.remove(reqwest::header::CONTENT_ENCODING);
    }
}

pub(super) fn request_with_timeout_and_cancel(input:Value,domains:&[String],limit:usize,timeout:Duration,cancelled:Arc<AtomicBool>)->Result<Value,String>{
    request_with_redirects(input,domains,limit,true,timeout,cancelled,ResponseText::LxCompatible)
}

fn request_with_redirects(input:Value, domains:&[String], limit:usize, allow_redirects:bool, timeout:Duration,cancelled:Arc<AtomicBool>,text:ResponseText) -> Result<Value,String> {
    // One budget covers DNS, all hops and response reads. Answers are checked
    // at every hop and pinned into a fresh no-proxy/no-cookie-jar client.
    let timeout=broker_timeout(timeout);
    if timeout.is_zero(){return Err("音源网络请求总时间超限".into());}
    let deadline=Instant::now()+timeout;
    let mut current=input.get("url").and_then(Value::as_str).ok_or("请求缺少 URL")?.to_owned();
    let options=input.get("options").unwrap_or(&input);
    let method_text=options.get("method").and_then(Value::as_str).unwrap_or("GET").to_ascii_uppercase();
    if !matches!(method_text.as_str(),"GET"|"POST"|"PUT"|"DELETE"|"HEAD"|"PATCH") { return Err("不支持的 HTTP 方法".into()); }
    let mut method=Method::from_bytes(method_text.as_bytes()).map_err(|_|"HTTP method")?;
    let mut headers=reqwest::header::HeaderMap::new();
    if let Some(items)=options.get("headers").and_then(Value::as_object) {
        if items.len()>48 { return Err("请求头过多".into()); }
        for (key,value) in items {
            if matches!(key.to_ascii_lowercase().as_str(),"host"|"proxy-authorization"|"proxy-connection"|"connection"|"content-length"|"transfer-encoding") { return Err("禁止覆盖连接或代理请求头".into()); }
            let text=value.as_str().ok_or("请求头值必须是字符串")?; if text.len()>8192 {return Err("请求头值过长".into());}
            let name=reqwest::header::HeaderName::from_bytes(key.as_bytes()).map_err(|_|"请求头名称无效")?;
            let value=reqwest::header::HeaderValue::from_str(text).map_err(|_|"请求头值无效")?;
            headers.insert(name,value);
        }
    }
    let mut form=options.get("form").filter(|v|v.is_object()).map(|v|v.as_object().unwrap().iter()
        .map(|(k,v)|(k.clone(),v.as_str().map(str::to_owned).unwrap_or_else(||v.to_string()))).collect::<BTreeMap<String,String>>());
    let mut body=if form.is_none(){options.get("body").or_else(||options.get("data"))
        .map(|v|v.as_str().map(str::to_owned).unwrap_or_else(||v.to_string()))}else{None};
    if form.as_ref().is_some_and(|v|serde_json::to_vec(v).map_or(true,|v|v.len()>256*1024))
        || body.as_ref().is_some_and(|v|v.len()>256*1024) {return Err("请求数据过大".into());}
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())?;
    rt.block_on(async {
      let operation=async {
        let mut followed=0;
        loop {
            let remaining=request_remaining(deadline,Instant::now())?;
            let (url,addresses)=validate_url_cancellable(&current,domains,remaining,cancelled.clone()).await?;
            let remaining=request_remaining(deadline,Instant::now())?;
            let host=url.host_str().ok_or("URL host")?.trim_matches(['[',']']).to_string();
            let client=reqwest::Client::builder().no_proxy().redirect(Policy::none())
                .connect_timeout(remaining.min(Duration::from_secs(4))).timeout(remaining)
                .resolve_to_addrs(&host,&addresses).build().map_err(|_|"无法初始化音源网络服务")?;
            let mut request=client.request(method.clone(),url.clone()).headers(headers.clone());
            if let Some(data)=&form {request=request.form(data);}
            else if let Some(data)=&body {request=request.body(data.clone());}
            let mut response=request.send().await.map_err(|_|"音源网络请求失败或超时")?;
            #[cfg(debug_assertions)]
            super::diagnostics::record(json!({"type":"host.http_status","domain":host,"status":response.status().as_u16(),"redirect_hop":followed}));
            if response.status().is_redirection() {
                if !allow_redirects {return Err("安装/更新脚本必须使用直接地址，不接受重定向".into());}
                let location=response.headers().get(reqwest::header::LOCATION).and_then(|v|v.to_str().ok()).ok_or("音源重定向缺少有效地址")?;
                let(next,next_method,drop_body,cross_origin)=redirect_target(&url,location,response.status().as_u16(),followed,&method,form.is_some()||body.is_some())?;
                redirect_headers(&mut headers,cross_origin,drop_body);
                if drop_body {form=None;body=None;}
                current=next.to_string();method=next_method;followed+=1;continue;
            }
            if !response_size_within(response.content_length(),limit) { return Err("音源网络响应过大".into()); }
            let status=response.status().as_u16();
            let headers:BTreeMap<String,String>=response.headers().iter().filter_map(|(k,v)|v.to_str().ok().map(|v|(k.to_string(),v.to_string()))).collect();
            let mut bytes=Vec::new();
            while let Some(chunk)=response.chunk().await.map_err(|_|"读取音源响应失败")? {
                request_remaining(deadline,Instant::now())?;
                if !append_size_within(bytes.len(),chunk.len(),limit) { return Err("音源网络响应超出限制".into()); } bytes.extend_from_slice(&chunk);
            }
            request_remaining(deadline,Instant::now())?;
            let utf8_replaced=std::str::from_utf8(&bytes).is_err();
            if utf8_replaced || status>=400 {
                crate::logger::info("source-http",&format!(
                    "response status={status} bytes={} utf8_replaced={utf8_replaced}",bytes.len()));
            }
            return http_response(status,headers,&bytes,text);
        }
      };
      tokio::select! {
        biased;
        _=wait_for_cancel(cancelled.clone())=>Err("自动换源请求已取消".into()),
        result=operation=>result,
      }
    })
}
pub fn download_script(url:&str) -> Result<String,String> {
    validate_install_url(url)?;
    let output=request_with_redirects(json!({"url":url}),&[],MAX_SCRIPT_BYTES,false,Duration::from_secs(8),Arc::new(AtomicBool::new(false)),ResponseText::Utf8Script)?;
    if output.get("status").and_then(Value::as_u64)!=Some(200) {return Err("下载音源失败（HTTP 非 200）；旧版本未更改".into());}
    output.get("rawBody").and_then(Value::as_str).map(str::to_owned).ok_or_else(||"脚本响应无效".into())
}

/// Probe a source-provided media URL without downloading the track. This uses
/// the broker's public-IP/DNS pinning and explicit redirect policy and accepts
/// only a one-byte 206 audio response with a plausible declared total size.
pub(super) fn probe_media(stream:&crate::backends::ResolvedAudioStream, timeout:Duration,cancelled:Arc<AtomicBool>) -> Result<Option<f64>,String> {
    use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
    let deadline=Instant::now()+timeout.min(Duration::from_secs(6));
    if timeout.is_zero(){return Err("音源媒体探测超时".into());}
    if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
    let mut current=stream.url.clone();
    let mut headers=HeaderMap::new();
    for (name,value) in &stream.extra_headers {
        if matches!(name.to_ascii_lowercase().as_str(),"host"|"proxy-authorization"|"proxy-connection"|"connection"|"content-length"|"transfer-encoding"|"range") {
            return Err("音源包含不允许的媒体请求头".into());
        }
        let name=HeaderName::from_bytes(name.as_bytes()).map_err(|_|"音源包含无效媒体请求头")?;
        let value=HeaderValue::from_str(value).map_err(|_|"音源包含无效媒体请求头")?;
        headers.insert(name,value);
    }
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())?;
    rt.block_on(async {
        let operation=async {
            for followed in 0..=MAX_REQUEST_REDIRECTS {
                let remaining=request_remaining(deadline,Instant::now()).map_err(|_|"音源媒体探测超时")?;
                let (url,addresses)=validate_url_cancellable(&current,&[],remaining,cancelled.clone()).await?;
                let remaining=request_remaining(deadline,Instant::now()).map_err(|_|"音源媒体探测超时")?;
                let host=url.host_str().ok_or("媒体缺少主机名")?.trim_matches(['[',']']).to_owned();
                let client=reqwest::Client::builder().no_proxy().redirect(Policy::none())
                    .connect_timeout(remaining.min(Duration::from_secs(4))).timeout(remaining)
                    .resolve_to_addrs(&host,&addresses).build().map_err(|_|"无法创建媒体探测服务")?;
                let mut response=client.get(url.clone()).headers(headers.clone()).header(RANGE,"bytes=0-0")
                    .send().await.map_err(|_|"音源媒体探测失败或超时")?;
                if response.status().is_redirection() {
                    let location=response.headers().get(reqwest::header::LOCATION).and_then(|v|v.to_str().ok()).ok_or("媒体重定向缺少地址")?;
                    let (next,_,_,cross)=redirect_target(&url,location,response.status().as_u16(),followed,&Method::GET,false)?;
                    redirect_headers(&mut headers,cross,false);
                    current=next.to_string();
                    continue;
                }
                let content_type=response.headers().get(CONTENT_TYPE).and_then(|v|v.to_str().ok()).unwrap_or_default();
                let content_length=response.headers().get(CONTENT_LENGTH).and_then(|v|v.to_str().ok()).and_then(|v|v.parse::<u64>().ok());
                let content_range=response.headers().get(CONTENT_RANGE).and_then(|v|v.to_str().ok()).unwrap_or_default();
                validate_range_probe(response.status().as_u16(),content_type,content_length,content_range)?;
                let initial_total=content_range.rsplit_once('/').and_then(|(_,total)|total.parse::<u64>().ok())
                    .ok_or("音源媒体 Content-Range 无效")?;
                let mut received=0usize;
                while let Some(chunk)=response.chunk().await.map_err(|_|"音源媒体 Range 正文读取失败")? {
                    request_remaining(deadline,Instant::now()).map_err(|_|"音源媒体探测超时")?;
                    received=received.saturating_add(chunk.len()).min(2);
                    if received==2 {return Err("音源媒体 Range 正文大小无效".into());}
                }
                validate_range_probe_body_len(received)?;
                request_remaining(deadline,Instant::now()).map_err(|_|"音源媒体探测超时")?;
                let (prefix,total_size)=fetch_media_prefix(&current,&headers,deadline,cancelled.clone()).await?;
                validate_probe_total_size(initial_total,total_size)?;
                let extension=stream.file_ext.as_str();
                return Ok(crate::local_media::audio_duration_from_prefix(&prefix,total_size,extension));
            }
            Err("媒体重定向次数过多".into())
        };
        tokio::select! {
            biased;
            _=wait_for_cancel(cancelled.clone())=>Err("自动换源请求已取消".into()),
            result=operation=>result,
        }
    })
}

/// Reads a bounded header prefix through the same pinned-address and redirect
/// policy as the one-byte probe. This allows FLAC/MP3 duration checks without
/// downloading the entire song inside the short source-resolution budget.
async fn fetch_media_prefix(current:&str,headers:&reqwest::header::HeaderMap,deadline:Instant,cancelled:Arc<AtomicBool>)->Result<(Vec<u8>,u64),String>{
    use reqwest::header::{CONTENT_LENGTH,CONTENT_RANGE,CONTENT_TYPE,RANGE};
    const PREFIX_BYTES:usize=256*1024;
    let mut current=current.to_owned();
    let mut headers=headers.clone();
    for followed in 0..=MAX_REQUEST_REDIRECTS {
        let remaining=request_remaining(deadline,Instant::now()).map_err(|_|"音源媒体探测超时")?;
        let (url,addresses)=validate_url_cancellable(&current,&[],remaining,cancelled.clone()).await?;
        let remaining=request_remaining(deadline,Instant::now()).map_err(|_|"音源媒体探测超时")?;
        let host=url.host_str().ok_or("媒体缺少主机名")?.trim_matches(['[',']']).to_owned();
        let client=reqwest::Client::builder().no_proxy().redirect(Policy::none())
            .connect_timeout(remaining.min(Duration::from_secs(4))).timeout(remaining)
            .resolve_to_addrs(&host,&addresses).build().map_err(|_|"无法创建媒体探测服务")?;
        let mut response=client.get(url.clone()).headers(headers.clone())
            .header(RANGE,format!("bytes=0-{}",PREFIX_BYTES-1)).send().await
            .map_err(|_|"音源媒体前缀探测失败或超时")?;
        if response.status().is_redirection() {
            let location=response.headers().get(reqwest::header::LOCATION).and_then(|v|v.to_str().ok()).ok_or("媒体重定向缺少地址")?;
            let (next,_,_,cross)=redirect_target(&url,location,response.status().as_u16(),followed,&Method::GET,false)?;
            redirect_headers(&mut headers,cross,false);
            current=next.to_string();
            continue;
        }
        let content_type=response.headers().get(CONTENT_TYPE).and_then(|v|v.to_str().ok()).unwrap_or_default();
        let content_length=response.headers().get(CONTENT_LENGTH).and_then(|v|v.to_str().ok()).and_then(|v|v.parse::<usize>().ok());
        let content_range=response.headers().get(CONTENT_RANGE).and_then(|v|v.to_str().ok()).unwrap_or_default();
        let total_size=validate_prefix_probe(response.status().as_u16(),content_type,content_length,content_range,PREFIX_BYTES)?;
        let mut prefix=Vec::with_capacity(content_length.unwrap_or(PREFIX_BYTES));
        while let Some(chunk)=response.chunk().await.map_err(|_|"音源媒体前缀读取失败")? {
            request_remaining(deadline,Instant::now()).map_err(|_|"音源媒体探测超时")?;
            if prefix.len().saturating_add(chunk.len())>PREFIX_BYTES {return Err("音源媒体前缀超过限制".into());}
            prefix.extend_from_slice(&chunk);
        }
        if prefix.len()!=content_length.unwrap_or(0) {return Err("音源媒体前缀长度不匹配".into());}
        request_remaining(deadline,Instant::now()).map_err(|_|"音源媒体探测超时")?;
        return Ok((prefix,total_size));
    }
    Err("媒体重定向次数过多".into())
}

fn validate_prefix_probe(status:u16,content_type:&str,content_length:Option<usize>,content_range:&str,max_bytes:usize)->Result<u64,String>{
    if status!=206{return Err("音源媒体不支持有效的 Range 前缀探测".into());}
    if !content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase().starts_with("audio/") {
        return Err("音源媒体 Content-Type 不是音频".into());
    }
    let length=content_length.filter(|n|*n>0&&*n<=max_bytes).ok_or("音源媒体前缀响应大小无效")?;
    let mut fields=content_range.split_whitespace();
    if fields.next()!=Some("bytes"){return Err("音源媒体 Content-Range 无效".into());}
    let range=fields.next().ok_or("音源媒体 Content-Range 无效")?;
    if fields.next().is_some(){return Err("音源媒体 Content-Range 无效".into());}
    let (span,total)=range.split_once('/').ok_or("音源媒体 Content-Range 无效")?;
    let (start,end)=span.split_once('-').ok_or("音源媒体 Content-Range 无效")?;
    let total=total.parse::<u64>().ok().filter(|n|*n>0&&*n<=256*1024*1024).ok_or("音源媒体文件大小无效或超过 256 MiB")?;
    let end=end.parse::<u64>().map_err(|_|"音源媒体 Content-Range 无效")?;
    if start!="0"||end.saturating_add(1)!=length as u64||end>=total{return Err("音源媒体 Range 响应不匹配".into());}
    Ok(total)
}

fn validate_range_probe_body_len(received:usize)->Result<(),String>{
    if received==1 {Ok(())} else {Err("音源媒体 Range 正文大小无效".into())}
}

fn validate_probe_total_size(initial_total:u64,prefix_total:u64)->Result<(),String>{
    if initial_total==prefix_total {Ok(())} else {Err("音源媒体探测前后文件大小不一致".into())}
}

fn validate_range_probe(status:u16,content_type:&str,content_length:Option<u64>,content_range:&str)->Result<(),String>{
    if status!=206{return Err("音源媒体不支持有效的 Range 探测".into());}
    if !content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase().starts_with("audio/") {
        return Err("音源媒体 Content-Type 不是音频".into());
    }
    if content_length!=Some(1){return Err("音源媒体 Range 响应大小无效".into());}
    let mut fields=content_range.split_whitespace();
    if fields.next()!=Some("bytes"){return Err("音源媒体 Content-Range 无效".into());}
    let range=fields.next().ok_or("音源媒体 Content-Range 无效")?;
    if fields.next().is_some(){return Err("音源媒体 Content-Range 无效".into());}
    let (span,total)=range.split_once('/').ok_or("音源媒体 Content-Range 无效")?;
    let (start,end)=span.split_once('-').ok_or("音源媒体 Content-Range 无效")?;
    let total=total.parse::<u64>().ok().filter(|n|*n>0&&*n<=256*1024*1024).ok_or("音源媒体文件大小无效或超过 256 MiB")?;
    if start!="0"||end!="0"||total==0{return Err("音源媒体 Range 响应不匹配".into());}
    Ok(())
}

/// Download plugin media through the same public-network boundary, then hand
/// a local file to the existing decoder. Never let a plugin URL bypass policy
/// through native_player's general-purpose (LAN-capable) client.
pub(super) fn download_media(stream:&crate::backends::ResolvedAudioStream,cache_key:&str)->Result<std::path::PathBuf,String>{
    download_media_with_cancel(stream,cache_key,Arc::new(AtomicBool::new(false)))
}
pub(super) fn download_media_with_cancel(stream:&crate::backends::ResolvedAudioStream,cache_key:&str,cancelled:Arc<AtomicBool>)->Result<std::path::PathBuf,String>{
    let timeout=media_download_budget(stream.quality_label=="plugin-cover",Duration::from_secs(90));
    download_media_with_timeout_and_cancel(stream,cache_key,timeout,cancelled)
}
fn media_download_budget(cover:bool,requested:Duration)->Duration{requested.min(Duration::from_secs(if cover{12}else{90}))}
pub(super) fn download_media_with_timeout_and_cancel(stream:&crate::backends::ResolvedAudioStream,cache_key:&str,timeout:Duration,cancelled:Arc<AtomicBool>)->Result<std::path::PathBuf,String>{
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize,Ordering};
    let timeout=media_download_budget(stream.quality_label=="plugin-cover",timeout);
    if timeout.is_zero(){return Err("音源媒体下载总时间超限".into());}
    let deadline=Instant::now()+timeout;
    static ACTIVE:AtomicUsize=AtomicUsize::new(0);
    if ACTIVE.fetch_add(1,Ordering::SeqCst)>=6 { ACTIVE.fetch_sub(1,Ordering::SeqCst); return Err("音源媒体下载繁忙，请重试".into()); }
    struct Slot; impl Drop for Slot {fn drop(&mut self){ACTIVE.fetch_sub(1,Ordering::SeqCst);}} let _slot=Slot;
    let cover=stream.quality_label=="plugin-cover";
    let limit=if cover {8*1024*1024} else {256*1024*1024};
    let extension=if cover {"img"}else{match stream.file_ext.as_str(){"flac"=>"flac","m4a"=>"m4a","aac"=>"aac","ogg"=>"ogg","wav"=>"wav","opus"=>"opus",_=>"mp3"}};
    let base=crate::test_sandbox::data_env("LOCALAPPDATA").or_else(||crate::test_sandbox::data_env("APPDATA")).ok_or("无法定位媒体缓存")?;
    let dir=std::path::PathBuf::from(base).join("AMLight").join("source_media");
    std::fs::create_dir_all(&dir).map_err(|_|"无法创建音源媒体缓存")?;
    let key=SourceValidator::digest(format!("{cover}:{cache_key}").as_bytes());
    let path=dir.join(format!("{key}.{extension}"));
    if cancelled.load(Ordering::Relaxed){return Err("自动换源请求已取消".into());}
    if std::fs::metadata(&path).is_ok_and(|m|m.is_file()&&m.len()>0&&m.len()<=limit as u64){return Ok(path);}
    static SEQ:AtomicUsize=AtomicUsize::new(0);
    let temp=dir.join(format!("{key}.{}.{}.part",std::process::id(),SEQ.fetch_add(1,Ordering::Relaxed)));
    // One budget covers DNS, every redirect and the complete response body.
    // Starting a new request must never reset the media operation's deadline.
    let result=(||{
        let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())?;
        rt.block_on(async {
          let operation=async {
            let mut current=stream.url.clone(); let mut send_headers=true;
            for _ in 0..5 {
                let remaining=media_remaining(deadline,Instant::now())?;
                let(url,addresses)=validate_url_cancellable(&current,&[],remaining,cancelled.clone()).await?;
                let remaining=media_remaining(deadline,Instant::now())?;
                let host=url.host_str().ok_or("媒体缺少主机名")?.trim_matches(['[',']']).to_owned();
                let client=reqwest::Client::builder().no_proxy().redirect(Policy::none())
                    .connect_timeout(remaining.min(Duration::from_secs(4))).timeout(remaining)
                    .resolve_to_addrs(&host,&addresses).build().map_err(|_|"无法创建媒体网络服务")?;
                let mut request=client.get(url.clone());
                if send_headers {
                    for (name,value) in &stream.extra_headers {
                        if matches!(name.to_ascii_lowercase().as_str(),"host"|"proxy-authorization"|"proxy-connection"|"connection"|"content-length"|"transfer-encoding") {return Err("禁止的媒体请求头".into());}
                        request=request.header(name,value);
                    }
                }
                let mut response=request.send().await.map_err(|_|"音源媒体连接失败或超时")?;
                if response.status().is_redirection(){
                    let next=response.headers().get(reqwest::header::LOCATION).and_then(|v|v.to_str().ok()).ok_or("媒体重定向缺少地址")?;
                    let next=url.join(next).map_err(|_|"媒体重定向地址无效")?;
                    if next.host_str()!=url.host_str(){send_headers=false;}
                    current=next.to_string();continue;
                }
                if !response.status().is_success(){return Err(format!("音源媒体返回 HTTP {}",response.status().as_u16()));}
                if response.content_length().is_some_and(|n|n>limit as u64){return Err("音源媒体超过大小限制".into());}
                let mut file=std::fs::File::create(&temp).map_err(|_|"无法写入音源媒体缓存")?;
                let mut total=0usize;
                while let Some(chunk)=response.chunk().await.map_err(|_|"音源媒体下载中断")? {
                    media_remaining(deadline,Instant::now())?;
                    total+=chunk.len();if total>limit{return Err("音源媒体超过大小限制".into());}
                    file.write_all(&chunk).map_err(|_|"音源媒体缓存写入失败")?;
                }
                media_remaining(deadline,Instant::now())?;
                if total==0{return Err("音源媒体为空".into());}
                file.sync_all().map_err(|_|"音源媒体同步失败")?;drop(file);
                media_remaining(deadline,Instant::now())?;
                std::fs::rename(&temp,&path).map_err(|_|"音源媒体缓存提交失败")?;return Ok(path.clone());
            }
            Err("媒体重定向次数过多".into())
          };
          tokio::select!{
            biased;
            _=wait_for_cancel(cancelled.clone())=>Err("自动换源请求已取消".into()),
            result=operation=>result,
          }
        })
    })();
    if result.is_err(){let _=std::fs::remove_file(&temp);}
    if result.is_ok(){prune_media(&dir,&path);}
    result
}
fn media_remaining(deadline:Instant,now:Instant)->Result<Duration,String>{
    deadline.checked_duration_since(now).filter(|remaining|!remaining.is_zero())
        .ok_or_else(||"音源媒体下载总时间超限".into())
}
fn prune_media(dir:&std::path::Path,keep:&std::path::Path){
    let Ok(items)=std::fs::read_dir(dir)else{return;};
    let mut files:Vec<_>=items.flatten().filter_map(|entry|{let path=entry.path();let m=entry.metadata().ok()?;
        (m.is_file()&&path.extension().is_some_and(|e|e!="part")).then(||(path,m.len(),m.modified().ok()))}).collect();
    let mut total:u64=files.iter().map(|f|f.1).sum();files.sort_by_key(|f|f.2);
    for(path,len,_)in files{if total<=1024*1024*1024{break;} if path!=keep&&std::fs::remove_file(path).is_ok(){total=total.saturating_sub(len);}}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn source_installation_keeps_strict_utf8_while_lx_probes_accept_binary(){
        let binary=[0xff,0xfb,0x90,0,b'A'];
        let probe=http_response(206,Default::default(),&binary,ResponseText::LxCompatible).unwrap();
        assert_eq!(probe["statusCode"],206);
        let install=http_response(200,Default::default(),&binary,ResponseText::Utf8Script);
        assert_eq!(install.unwrap_err(),"音源脚本必须为 UTF-8 文本；旧版本未更改");
        let script="// 有效脚本\nauralis.register({name: 'Fixture'});";
        let install=http_response(200,Default::default(),script.as_bytes(),ResponseText::Utf8Script).unwrap();
        assert_eq!(install["rawBody"],script);
    }
    #[test] fn range_probe_requires_exactly_one_actual_response_byte(){
        assert!(validate_range_probe_body_len(1).is_ok());
        for received in [0,2,usize::MAX] {assert!(validate_range_probe_body_len(received).is_err());}
    }
    #[test] fn range_and_prefix_probes_must_agree_on_complete_file_size(){
        assert!(validate_probe_total_size(5_000_000,5_000_000).is_ok());
        assert!(validate_probe_total_size(5_000_000,4_000_000).unwrap_err().contains("文件大小不一致"));
        assert!(validate_probe_total_size(5_000_000,6_000_000).is_err());
    }
    #[test] fn fallback_budgets_preserve_existing_broker_timeout_and_size_limits(){
        assert_eq!(media_download_budget(false,Duration::from_secs(90)),Duration::from_secs(90));
        assert_eq!(media_download_budget(true,Duration::from_secs(90)),Duration::from_secs(12));
        assert_eq!(media_download_budget(false,Duration::from_secs(6)),Duration::from_secs(6));
        assert_eq!(media_download_budget(false,Duration::ZERO),Duration::ZERO);
        assert_eq!(broker_timeout(Duration::from_secs(22)),Duration::from_secs(8));
        assert_eq!(broker_timeout(Duration::from_secs(6)),Duration::from_secs(6));
        assert!(response_size_within(Some(1024*1024),1024*1024));
        assert!(!response_size_within(Some(1024*1024+1),1024*1024));
        assert!(append_size_within(1024*1024-1,1,1024*1024));
        assert!(!append_size_within(1024*1024,1,1024*1024));
        assert!(!append_size_within(usize::MAX,1,usize::MAX));
    }
    #[test] fn fallback_range_probe_rejects_non_audio_unbounded_or_mismatched_results(){
        assert!(validate_range_probe(206,"audio/mpeg; charset=binary",Some(1),"bytes 0-0/5000000").is_ok());
        for (status,mime,length,range) in [
            (200,"audio/mpeg",Some(1),"bytes 0-0/5000000"),
            (206,"text/html",Some(1),"bytes 0-0/5000000"),
            (206,"audio/mpeg",None,"bytes 0-0/5000000"),
            (206,"audio/mpeg",Some(2),"bytes 0-1/5000000"),
            (206,"audio/mpeg",Some(1),"bytes 0-0/*"),
            (206,"audio/mpeg",Some(1),"bytes 0-0/268435457"),
            (206,"audio/mpeg",Some(1),"bytes 1-1/5000000"),
        ] {assert!(validate_range_probe(status,mime,length,range).is_err());}
    }
    #[test] fn bounded_prefix_probe_checks_audio_size_range_and_total(){
        assert_eq!(validate_prefix_probe(206,"audio/flac",Some(262144),"bytes 0-262143/5000000",262144).unwrap(),5000000);
        for (status,mime,length,range) in [
            (200,"audio/flac",Some(16),"bytes 0-15/5000000"),
            (206,"text/html",Some(16),"bytes 0-15/5000000"),
            (206,"audio/flac",Some(0),"bytes 0-0/5000000"),
            (206,"audio/flac",Some(300000),"bytes 0-299999/5000000"),
            (206,"audio/flac",Some(16),"bytes 1-16/5000000"),
            (206,"audio/flac",Some(16),"bytes 0-15/268435457"),
            (206,"audio/flac",Some(15),"bytes 0-15/5000000"),
        ] {assert!(validate_prefix_probe(status,mime,length,range,262144).is_err());}
    }
    #[test] fn redirect_budget_allows_exactly_five_hops(){
        let mut current=Url::parse("https://1.1.1.1/start").unwrap();
        for followed in 0..5 {
            let(next,method,body,cross)=redirect_target(&current,"/next",302,followed,&Method::GET,false).unwrap();
            assert_eq!(method,Method::GET);assert!(!body);assert!(!cross);current=next;
        }
        assert!(redirect_target(&current,"/sixth",302,5,&Method::GET,false).unwrap_err().contains("5 跳"));
        assert!(redirect_target(&current,"/not-modified",304,0,&Method::GET,false).is_err());
    }
    #[test] fn redirect_revalidates_each_public_destination_and_permissions(){
        let current=Url::parse("https://1.1.1.1/start").unwrap();
        for target in ["http://127.0.0.1/x","http://[::1]/x","http://169.254.169.254/x","file:///C:/x","https://user:secret@1.1.1.1/x","https://1.1.1.1:445/x"]{
            let(next,_,_,_)=redirect_target(&current,target,302,0,&Method::GET,false).unwrap();
            assert!(validate_url(next.as_str(),&[]).is_err(),"{target}");
        }
        let(next,_,_,cross)=redirect_target(&current,"https://8.8.8.8/end",302,0,&Method::GET,false).unwrap();
        assert!(cross);
        assert!(validate_url(next.as_str(),&["1.1.1.1".into()]).is_err());
        let(_,addresses)=validate_url(next.as_str(),&[]).unwrap();
        assert_eq!(addresses,vec!["8.8.8.8:443".parse::<SocketAddr>().unwrap()]);
    }
    #[test] fn redirect_method_body_and_credentials_are_not_leaked(){
        let current=Url::parse("https://1.1.1.1/start").unwrap();
        let mut headers=reqwest::header::HeaderMap::new();
        for key in ["authorization","cookie","x-custom-secret","referer","content-type"]{
            headers.insert(reqwest::header::HeaderName::from_bytes(key.as_bytes()).unwrap(),reqwest::header::HeaderValue::from_static("secret"));
        }
        let(_,method,drop_body,cross)=redirect_target(&current,"https://8.8.8.8/end",302,0,&Method::POST,true).unwrap();
        assert_eq!(method,Method::GET);assert!(drop_body&&cross);
        redirect_headers(&mut headers,cross,drop_body);assert!(headers.is_empty());
        redirect_headers(&mut headers,false,false);assert!(headers.is_empty());
        for status in [301,303] {
            let(_,method,drop_body,cross)=redirect_target(&current,"/same-origin",status,0,&Method::POST,true).unwrap();
            assert_eq!(method,Method::GET);assert!(drop_body);assert!(!cross);
        }
        let mut same_origin=reqwest::header::HeaderMap::new();
        same_origin.insert("x-custom-secret",reqwest::header::HeaderValue::from_static("secret"));
        let(_,method,drop_body,cross)=redirect_target(&current,"/same-origin",302,0,&Method::GET,false).unwrap();
        assert_eq!(method,Method::GET);
        redirect_headers(&mut same_origin,cross,drop_body);
        assert_eq!(same_origin.get("x-custom-secret").unwrap(),"secret");
        for status in [307,308]{
            assert!(redirect_target(&current,"https://8.8.8.8/end",status,0,&Method::POST,true).is_err());
            let(_,method,drop_body,cross)=redirect_target(&current,"/same-origin",status,0,&Method::POST,true).unwrap();
            assert_eq!(method,Method::POST);assert!(!drop_body&&!cross);
        }
        assert!(redirect_target(&current,"http://1.1.1.1/end",307,0,&Method::GET,true).is_err());
        let(_,method,drop_body,cross)=redirect_target(&current,"/end",303,0,&Method::HEAD,false).unwrap();
        assert_eq!(method,Method::HEAD);assert!(!drop_body&&!cross);
    }
    #[test] fn request_deadline_does_not_reset_for_redirects(){
        let start=Instant::now();let deadline=start+Duration::from_secs(8);
        assert_eq!(request_remaining(deadline,start+Duration::from_secs(5)).unwrap(),Duration::from_secs(3));
        assert!(request_remaining(deadline,deadline).is_err());
        assert!(request_remaining(deadline,deadline+Duration::from_millis(1)).is_err());
    }
    #[test] fn media_deadline_is_shared_and_expires(){
        let start=Instant::now();let deadline=start+Duration::from_secs(90);
        assert_eq!(media_remaining(deadline,start).unwrap(),Duration::from_secs(90));
        assert_eq!(media_remaining(deadline,start+Duration::from_secs(40)).unwrap(),Duration::from_secs(50));
        assert_eq!(media_remaining(deadline,start+Duration::from_secs(89)).unwrap(),Duration::from_secs(1));
        assert!(media_remaining(deadline,deadline).is_err());
        assert!(media_remaining(deadline,deadline+Duration::from_millis(1)).is_err());
        let cover_deadline=start+Duration::from_secs(12);
        assert_eq!(media_remaining(cover_deadline,start+Duration::from_secs(11)).unwrap(),Duration::from_secs(1));
        assert!(media_remaining(cover_deadline,start+Duration::from_secs(12)).is_err());
    }
    #[test] fn prevents_local_and_special_network_access(){
        for address in ["127.0.0.1","10.0.0.1","100.64.0.1","169.254.169.254","172.16.0.2","192.168.1.1","198.18.0.1","224.0.0.1","0.0.0.0","::1","fe80::1","::ffff:127.0.0.1","fc00::1","2001:db8::1","2002:7f00:1::"] {assert!(!is_public_ip(address.parse().unwrap()),"{address}");}
        assert!(is_public_ip("1.1.1.1".parse().unwrap()));assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));
    }
    #[test] fn denies_non_http_credentials_ports_and_install_secrets(){
        for url in ["file:///C:/Windows/win.ini","http://127.0.0.1/a","https://localhost/a","https://name:password@1.1.1.1/","https://1.1.1.1:445/a","http://[::1]/a"]{assert!(validate_url(url,&[]).is_err(),"{url}");}
        assert!(validate_install_url("https://1.1.1.1/x?token=abc").is_err());
        assert!(validate_url("https://1.1.1.1/",&["example.com".into()]).is_err());
    }
}
