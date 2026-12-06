//! QQ Connect's official QR-code flow, followed by QQ Music's own OAuth exchange.
//! Login tokens and cookies stay in the background task; only a QR matrix reaches the UI.

use super::{compute_qq_gtk, normalize_qq_cookie, parse_qq_cookie_auth, verify_account};
use qrcode::{types::Color, QrCode};
use reqwest::{header, Client, Response};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use url::Url;

const CONNECT_ORIGIN: &str = "https://graph.qq.com";
const CONNECT_REFERER: &str = "https://graph.qq.com/connect/";
const CREATE_URL: &str = "https://graph.qq.com/connect/api/v1/qrcode/create";
const POLL_URL: &str = "https://graph.qq.com/connect/api/v1/qrcode/poll";
const CALLBACK_URL: &str = "https://y.qq.com/portal/wx_redirect.html?login_type=1&surl=https%3A%2F%2Fy.qq.com%2F";
const MUSIC_EXCHANGE_URL: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const MAX_BODY: usize = 1024 * 1024;
const MAX_CONTEXT: usize = 64 * 1024;
const SESSION_LIFETIME: Duration = Duration::from_secs(180);

/// Deliberately has no Debug/Serialize implementation: the private fields contain login secrets.
pub struct QQQrLoginSession {
    pub id: String,
    pub qr_width: usize,
    pub qr_modules: Vec<bool>,
    client: Client,
    uuid: String,
    state: String,
    token: String,
    context: String,
    cookies: ScopedCookies,
    created: Instant,
    terminal: bool,
}

/// A cookie is returned only after QQ Music accepts it through the existing account verifier.
pub struct QQQrPollResult {
    pub code: i64,
    pub message: String,
    pub cookie: Option<String>,
}

impl QQQrPollResult {
    fn status(code: i64, message: &str) -> Self {
        Self { code, message: message.to_owned(), cookie: None }
    }
}

pub async fn start_qr_login() -> Result<QQQrLoginSession, String> {
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .map_err(|_| "无法初始化 QQ 扫码连接".to_string())?;
    let random = random_bytes::<48>()?;
    let id = hex(&random[..16]);
    let state = hex(&random[16..48]);
    let mut uuid_bytes = random_bytes::<16>()?;
    uuid_bytes[6] = (uuid_bytes[6] & 0x0f) | 0x40;
    uuid_bytes[8] = (uuid_bytes[8] & 0x3f) | 0x80;
    let uuid_hex = hex(&uuid_bytes);
    let uuid = format!("{}-{}-{}-{}-{}", &uuid_hex[..8], &uuid_hex[8..12], &uuid_hex[12..16], &uuid_hex[16..20], &uuid_hex[20..]);
    let mut session = QQQrLoginSession {
        id, qr_width: 0, qr_modules: Vec::new(), client, uuid, state,
        token: String::new(), context: String::new(), cookies: ScopedCookies::default(),
        created: Instant::now(), terminal: false,
    };
    let response = session.connect_json(CREATE_URL, json!({
        "appid": 100497308,
        "redirect_uri": CALLBACK_URL,
        "scope": "get_user_info,get_app_friends",
        "response_type": "code",
        "state": session.state,
    })).await?;
    require_api_success(&response)?;
    let data = response.get("data").ok_or_else(|| "QQ 二维码响应缺少数据".to_string())?;
    session.token = bounded_string(data, "qrToken", 16 * 1024)?;
    let payload = bounded_string(data, "qrUrl", 4096)?;
    validate_qr_payload(&payload)?;
    let qr = QrCode::new(payload.as_bytes()).map_err(|_| "无法生成 QQ 登录二维码".to_string())?;
    session.qr_width = qr.width();
    session.qr_modules = (0..session.qr_width).flat_map(|y| {
        let qr = &qr;
        (0..session.qr_width).map(move |x| qr[(x, y)] == Color::Dark)
    }).collect();
    Ok(session)
}

pub async fn poll_qr_login(session: &mut QQQrLoginSession) -> Result<QQQrPollResult, String> {
    if session.terminal {
        return Err("QQ 扫码会话已结束，请刷新二维码".to_string());
    }
    if session.created.elapsed() >= SESSION_LIFETIME {
        session.terminal = true;
        return Ok(QQQrPollResult::status(65, "二维码已过期，请刷新"));
    }
    let response = session.connect_json(POLL_URL, json!({
        "qr_token": session.token,
        "__context__": session.context,
    })).await?;
    require_api_success(&response)?;
    let status = parse_poll_status(&response)?;
    match status {
        PollStatus::Waiting => Ok(QQQrPollResult::status(66, "请使用手机 QQ 扫码登录")),
        PollStatus::Scanned => Ok(QQQrPollResult::status(67, "已扫码，请在手机 QQ 上确认")),
        PollStatus::Expired => {
            session.terminal = true;
            Ok(QQQrPollResult::status(65, "二维码已过期，请刷新"))
        }
        PollStatus::Canceled => {
            session.terminal = true;
            Ok(QQQrPollResult::status(68, "已取消 QQ 扫码登录，请刷新重试"))
        }
        PollStatus::Confirmed => {
            // An authorization code is single-use. Never retry the exchange on a later poll.
            session.terminal = true;
            let redirect = bounded_string(&response["data"], "redirectUri", 16 * 1024)?;
            let code = validated_callback_code(&redirect, &session.state)?;
            let cookie = session.exchange_music_code(&code).await?;
            Ok(QQQrPollResult { code: 0, message: "QQ 音乐登录成功".to_string(), cookie: Some(cookie) })
        }
    }
}

impl QQQrLoginSession {
    async fn connect_json(&mut self, endpoint: &'static str, body: Value) -> Result<Value, String> {
        let url = Url::parse(endpoint).map_err(|_| "QQ 扫码地址无效".to_string())?;
        let mut request = self.client.post(endpoint)
            .header(header::ORIGIN, CONNECT_ORIGIN)
            .header(header::REFERER, CONNECT_REFERER)
            .header("x-connect-uuid", &self.uuid)
            .header("x-connect-locale", "2052")
            .json(&body);
        if let Some(cookie) = self.cookies.header_for(&url) {
            request = request.header(header::COOKIE, cookie);
        }
        let response = request.send().await.map_err(|_| "QQ 扫码请求失败，请稍后重试".to_string())?;
        self.cookies.receive(&url, response.headers());
        let value = read_json(response).await?;
        if let Some(context) = value.get("__context__").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            if context.len() > MAX_CONTEXT {
                return Err("QQ 扫码上下文超出限制".to_string());
            }
            self.context = context.to_owned();
        }
        Ok(value)
    }

    async fn exchange_music_code(&mut self, code: &str) -> Result<String, String> {
        let url = Url::parse(MUSIC_EXCHANGE_URL).map_err(|_| "QQ 音乐登录地址无效".to_string())?;
        let cookie = self.cookies.header_for(&url).unwrap_or_default();
        let body = music_exchange_body(code, &cookie);
        let mut request = self.client.post(MUSIC_EXCHANGE_URL)
            .header(header::ORIGIN, super::QQ_ORIGIN)
            .header(header::REFERER, super::QQ_REFERER)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::ACCEPT, "*/*")
            .body(body.to_string());
        if !cookie.is_empty() { request = request.header(header::COOKIE, cookie); }
        let response = request.send().await.map_err(|_| "QQ 音乐登录兑换失败，请重新扫码".to_string())?;
        self.cookies.receive(&url, response.headers());
        let value = read_json(response).await?;
        require_music_exchange_success(&value)?;
        let cookie = normalize_qq_cookie(&self.cookies.music_credentials());
        if !parse_qq_cookie_auth(&cookie).has_auth() {
            return Err("QQ 已确认，但音乐服务未返回完整登录凭据，请重新扫码或使用 Cookie 登录".to_string());
        }
        // The official callback's query login_type=1 means QQ OAuth, while the
        // inherited native backend uses 2=QQ and 1=WeChat. This is local account
        // metadata only; never copy the callback query into music credentials.
        let cookie = normalize_qq_cookie(&format!("{cookie}; login_type=2"));
        let account = verify_account(&cookie).await.map_err(|_| "QQ 音乐登录凭据验证失败，请重新扫码".to_string())?;
        if !account.logged_in {
            return Err("QQ 音乐未确认登录状态，请重新扫码或使用 Cookie 登录".to_string());
        }
        Ok(cookie)
    }
}

async fn read_json(mut response: Response) -> Result<Value, String> {
    if !response.status().is_success() {
        return Err(format!("QQ 登录服务返回 HTTP {}", response.status().as_u16()));
    }
    if response.content_length().is_some_and(|n| n > MAX_BODY as u64) {
        return Err("QQ 登录响应超出限制".to_string());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "读取 QQ 登录响应失败".to_string())? {
        if bytes.len().saturating_add(chunk.len()) > MAX_BODY {
            return Err("QQ 登录响应超出限制".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    decode_json(&bytes)
}

fn decode_json(bytes: &[u8]) -> Result<Value, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| "QQ 登录响应格式无效".to_string())?;
    if !value.is_object() { return Err("QQ 登录响应格式无效".to_string()); }
    Ok(value)
}

fn require_api_success(value: &Value) -> Result<(), String> {
    match value.get("code").and_then(Value::as_i64) {
        Some(0) => Ok(()),
        Some(code) => Err(format!("QQ 扫码服务暂不可用（状态 {code}），请刷新重试")),
        None => Err("QQ 扫码响应缺少状态".to_string()),
    }
}

fn bounded_string(value: &Value, key: &str, limit: usize) -> Result<String, String> {
    value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() <= limit)
        .map(str::to_owned).ok_or_else(|| "QQ 登录响应字段无效".to_string())
}

#[derive(Debug, PartialEq, Eq)]
enum PollStatus { Waiting, Scanned, Confirmed, Expired, Canceled }

fn parse_poll_status(value: &Value) -> Result<PollStatus, String> {
    match value.pointer("/data/status").and_then(Value::as_str) {
        Some("QR_WAITING") => Ok(PollStatus::Waiting),
        Some("QR_SCANNED") => Ok(PollStatus::Scanned),
        Some("QR_CONFIRMED") => Ok(PollStatus::Confirmed),
        Some("QR_EXPIRED") => Ok(PollStatus::Expired),
        Some("QR_CANCELED") => Ok(PollStatus::Canceled),
        _ => Err("QQ 返回未知扫码状态，请刷新二维码".to_string()),
    }
}

fn validate_qr_payload(raw: &str) -> Result<(), String> {
    let url = Url::parse(raw).map_err(|_| "QQ 二维码地址无效".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str() != Some("txz.qq.com")
        || url.path() != "/p" || !url.username().is_empty() || url.password().is_some()
        || url.port().is_some() || url.fragment().is_some() {
        return Err("QQ 返回了不支持的二维码地址".to_string());
    }
    Ok(())
}

/// Do not fetch the server-provided URL. Extract a code only from the registered callback.
fn validated_callback_code(raw: &str, expected_state: &str) -> Result<String, String> {
    let url = Url::parse(raw).map_err(|_| "QQ 登录回调地址无效".to_string())?;
    if url.scheme() != "https" || url.host_str() != Some("y.qq.com")
        || url.path() != "/portal/wx_redirect.html" || url.port().is_some()
        || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("QQ 返回了不支持的授权回调，请使用 Cookie 登录".to_string());
    }
    let states: Vec<_> = url.query_pairs().filter(|(k, _)| k == "state").map(|(_, v)| v.into_owned()).collect();
    let codes: Vec<_> = url.query_pairs().filter(|(k, _)| k == "code").map(|(_, v)| v.into_owned()).collect();
    if states.len() != 1 || states[0] != expected_state || expected_state.is_empty() {
        return Err("QQ 登录会话校验失败，请刷新二维码".to_string());
    }
    if codes.len() != 1 || codes[0].is_empty() || codes[0].len() > 4096
        || !codes[0].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("QQ 登录授权码无效，请重新扫码".to_string());
    }
    Ok(codes.into_iter().next().unwrap_or_default())
}

fn music_exchange_body(code: &str, cookie: &str) -> Value {
    let fields: Vec<_> = cookie.split(';').filter_map(|s| s.trim().split_once('=')).collect();
    let seed = ["qqmusic_key", "p_skey", "skey", "p_lskey", "lskey"].into_iter()
        .find_map(|key| fields.iter().rev().find(|(k, v)| *k == key && !v.is_empty()).map(|(_, v)| *v));
    json!({
        "comm": { "g_tk": seed.map(compute_qq_gtk).unwrap_or(5381), "platform": "yqq", "ct": 24, "cv": 0 },
        "req": { "module": "QQConnectLogin.LoginServer", "method": "QQLogin", "param": { "code": code } }
    })
}

fn require_music_exchange_success(value: &Value) -> Result<(), String> {
    if value.get("code").and_then(Value::as_i64) == Some(0)
        && value.pointer("/req/code").and_then(Value::as_i64) == Some(0) {
        Ok(())
    } else {
        Err("QQ 音乐拒绝了登录兑换，请重新扫码".to_string())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(target_os = "windows")]
fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut bytes = [0; N];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok().map_err(|_| "系统无法生成 QQ 登录随机密钥".to_string())?;
    Ok(bytes)
}

#[cfg(not(target_os = "windows"))]
fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    use std::io::Read;
    let mut bytes = [0; N];
    std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|_| "系统无法生成 QQ 登录随机密钥".to_string())?;
    Ok(bytes)
}

#[derive(Default)]
struct ScopedCookies(Vec<ScopedCookie>);

struct ScopedCookie {
    name: String, value: String, domain: String, path: String,
    host_only: bool, secure: bool, music_source: bool,
}

impl ScopedCookies {
    fn receive(&mut self, origin: &Url, headers: &header::HeaderMap) {
        for header in headers.get_all(header::SET_COOKIE) {
            if let Ok(raw) = header.to_str() { self.insert(origin, raw); }
        }
    }

    fn insert(&mut self, origin: &Url, raw: &str) {
        if raw.len() > 8192 || !raw.is_ascii() || raw.bytes().any(|b| b < 0x20 || b == 0x7f) { return; }
        let Some(host) = origin.host_str() else { return; };
        let mut parts = raw.split(';').map(str::trim);
        let Some((name, value)) = parts.next().and_then(|s| s.split_once('=')) else { return; };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
            || value.bytes().any(|b| b <= 0x20 || b == b'"' || b == b',' || b == 0x5c || b == b';') { return; }
        let mut cookie = ScopedCookie { name: name.to_owned(), value: value.to_owned(),
            domain: host.to_owned(), path: default_cookie_path(origin.path()), host_only: true, secure: false,
            music_source: matches!(host, "y.qq.com" | "u.y.qq.com" | "szu.y.qq.com" | "shu.y.qq.com") };
        let mut remove = value.is_empty();
        for part in parts {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            match key.to_ascii_lowercase().as_str() {
                "domain" => {
                    let domain = value.trim_start_matches('.').to_ascii_lowercase();
                    if domain != "qq.com" && !domain.ends_with(".qq.com") { return; }
                    if !domain_matches(host, &domain) { return; }
                    cookie.domain = domain; cookie.host_only = false;
                }
                "path" if value.starts_with('/') => cookie.path = value.to_owned(),
                "secure" => cookie.secure = true,
                "max-age" => if value.parse::<i64>().is_ok_and(|n| n <= 0) { remove = true; },
                _ => {}
            }
        }
        if cookie.name.starts_with("__Secure-") && (!cookie.secure || origin.scheme() != "https") { return; }
        if cookie.name.starts_with("__Host-") && (!cookie.secure || !cookie.host_only || cookie.path != "/") { return; }
        self.0.retain(|old| !(old.name == cookie.name && old.domain == cookie.domain && old.path == cookie.path));
        if !remove && self.0.len() < 128 { self.0.push(cookie); }
    }

    fn header_for(&self, url: &Url) -> Option<String> {
        let host = url.host_str()?;
        let mut matching: Vec<_> = self.0.iter().filter(|c| {
            (if c.host_only { host == c.domain } else { domain_matches(host, &c.domain) })
                && path_matches(url.path(), &c.path) && (!c.secure || url.scheme() == "https")
        }).collect();
        matching.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        if matching.is_empty() { None } else { Some(matching.into_iter().map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; ")) }
    }

    fn music_credentials(&self) -> String {
        self.0.iter().filter(|c| c.music_source && matches!(c.name.as_str(),
            "uin" | "p_uin" | "o_cookie" | "qm_keyst" | "qqmusic_key" | "euin" | "encrypt_uin"
            | "p_skey" | "skey" | "p_lskey" | "lskey" | "psrf_access_token_expiresAt"
            | "psrf_musickey_createtime" | "psrf_qqaccess_token" | "psrf_qqopenid" | "psrf_qqunionid"
            | "wxuin" | "wxopenid" | "wxunionid" | "wxrefresh_token"))
            .map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; ")
    }
}

fn default_cookie_path(path: &str) -> String {
    path.rsplit_once('/').map(|(parent, _)| if parent.is_empty() { "/" } else { parent }).unwrap_or("/").to_owned()
}

fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|prefix| prefix.ends_with('.'))
}

fn path_matches(request: &str, cookie: &str) -> bool {
    request == cookie || request.strip_prefix(cookie).is_some_and(|rest| cookie.ends_with('/') || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qq_qr_statuses_are_strict_and_not_login_success() {
        for (raw, expected) in [("QR_WAITING", PollStatus::Waiting), ("QR_SCANNED", PollStatus::Scanned),
            ("QR_CONFIRMED", PollStatus::Confirmed), ("QR_EXPIRED", PollStatus::Expired), ("QR_CANCELED", PollStatus::Canceled)] {
            assert_eq!(parse_poll_status(&json!({"data": {"status": raw}})).unwrap(), expected);
        }
        assert!(parse_poll_status(&json!({"data": {"status": "QR_NEW"}})).is_err());
        assert!(parse_poll_status(&json!({"data": {"status": 0}})).is_err());
        assert!(require_api_success(&json!({"code": "0"})).is_err());
        assert!(require_music_exchange_success(&json!({"code": 0, "req": {"code": 1}})).is_err());
        assert!(require_music_exchange_success(&json!({"code": 1, "req": {"code": 0}})).is_err());
        assert!(require_music_exchange_success(&json!({"code": 0, "req": {"code": 0}})).is_ok());
    }

    #[test]
    fn qq_qr_json_and_errors_do_not_execute_or_expose_payloads() {
        for raw in [b"ptuiCB('0','sensitive');".as_slice(), br#"{"code":0};run()"#, b"[]", b"null"] {
            let error = decode_json(raw).unwrap_err();
            assert!(!error.contains("sensitive") && !error.contains("run"));
        }
        let error = require_api_success(&json!({"code": 123, "message": "secret-token"})).unwrap_err();
        assert!(!error.contains("secret-token"));
    }

    #[test]
    fn qq_qr_callback_is_exact_and_binds_single_state_and_code() {
        let good = "https://y.qq.com/portal/wx_redirect.html?login_type=1&state=local-state&code=oauth_123";
        assert_eq!(validated_callback_code(good, "local-state").unwrap(), "oauth_123");
        for bad in [
            good.replace("https:", "http:"), good.replace("y.qq.com", "y.qq.com.attacker.test"),
            good.replace("y.qq.com", "user@y.qq.com"), good.replace("y.qq.com", "y.qq.com:444"),
            good.replace("wx_redirect.html", "other.html"), good.replace("local-state", "different"),
            format!("{good}&state=local-state"), format!("{good}&code=second"),
            format!("{good}#fragment"), good.replace("&state=local-state", ""), good.replace("oauth_123", "%0Asecret"),
        ] { assert!(validated_callback_code(&bad, "local-state").is_err()); }
        assert!(validated_callback_code(good, "").is_err());
    }

    #[test]
    fn qq_qr_payload_must_be_official_scan_endpoint() {
        assert!(validate_qr_payload("http://txz.qq.com/p?k=example&f=example").is_ok());
        for raw in ["javascript:alert(1)", "https://evil.test/p", "https://txz.qq.com/other",
            "https://user@txz.qq.com/p", "https://txz.qq.com:444/p", "https://txz.qq.com/p#fragment"] {
            assert!(validate_qr_payload(raw).is_err());
        }
    }

    #[test]
    fn qq_qr_cookie_transport_preserves_scope_and_music_provenance() {
        let graph = Url::parse(CREATE_URL).unwrap();
        let music = Url::parse(MUSIC_EXCHANGE_URL).unwrap();
        let mut jar = ScopedCookies::default();
        jar.insert(&graph, "host=graph-only; Path=/; Secure");
        jar.insert(&graph, "shared=parent; Domain=.qq.com; Path=/; Secure");
        jar.insert(&graph, "invalid=foreign; Domain=y.qq.com; Path=/");
        jar.insert(&graph, "invalid2=public; Domain=com; Path=/");
        jar.insert(&graph, "injected=abc\r\nsecret=yes; Path=/");
        jar.insert(&graph, "qm_keyst=graph-key; Domain=.qq.com; Path=/");
        let header = jar.header_for(&music).unwrap();
        assert!(!header.contains("graph-only") && !header.contains("invalid") && !header.contains("injected"));
        assert!(header.contains("shared=parent"));
        assert!(jar.music_credentials().is_empty());
        jar.insert(&music, "qm_keyst=music-key; Domain=.qq.com; Path=/; Secure");
        jar.insert(&music, "uin=o0012345; Domain=.qq.com; Path=/; Secure");
        jar.insert(&music, "login_type=1; Domain=.qq.com; Path=/");
        let credentials = jar.music_credentials();
        assert!(parse_qq_cookie_auth(&credentials).has_auth());
        assert_eq!(parse_qq_cookie_auth(&credentials).login_type, 2);
        assert!(!credentials.contains("shared") && !credentials.contains("login_type") && !credentials.contains("graph-key"));
        let insecure = Url::parse("http://u.y.qq.com/cgi-bin/musicu.fcg").unwrap();
        assert!(!jar.header_for(&insecure).unwrap_or_default().contains("music-key"));
        jar.insert(&music, "qm_keyst=removed; Domain=.qq.com; Path=/; Max-Age=0");
        assert!(!jar.music_credentials().contains("qm_keyst"));
    }

    #[test]
    fn qq_qr_cookies_match_paths_and_last_value_without_header_injection() {
        let url = Url::parse(MUSIC_EXCHANGE_URL).unwrap();
        let mut jar = ScopedCookies::default();
        jar.insert(&url, "token=first; Path=/cgi-bin");
        jar.insert(&url, "token=last; Path=/cgi-bin");
        jar.insert(&url, "token2=private; Path=/cgi-bin2");
        jar.insert(&url, "bad name=value; Path=/");
        jar.insert(&url, "__Host-bad=value; Domain=.qq.com; Path=/; Secure");
        assert_eq!(jar.header_for(&url).unwrap(), "token=last");
        jar.insert(&url, "token=; Path=/cgi-bin");
        assert!(jar.header_for(&url).is_none());
        assert!(!domain_matches("notqq.com", "qq.com"));
    }

    #[test]
    fn qq_qr_music_exchange_uses_official_web_contract() {
        let body = music_exchange_body("local-test-code", "skey=secondary; qqmusic_key=primary");
        assert_eq!(body["comm"]["g_tk"], compute_qq_gtk("primary"));
        assert_eq!(body["comm"]["platform"], "yqq");
        assert_eq!(body["comm"]["ct"], 24);
        assert_eq!(body["req"]["module"], "QQConnectLogin.LoginServer");
        assert_eq!(body["req"]["method"], "QQLogin");
        assert_eq!(body["req"]["param"]["code"], "local-test-code");
        assert_eq!(music_exchange_body("code", "")["comm"]["g_tk"], 5381);
        assert!(!parse_qq_cookie_auth("uin=12345").has_auth());
        assert!(!parse_qq_cookie_auth("qm_keyst=key").has_auth());
    }

    #[tokio::test]
    #[ignore = "anonymous live QQ create/poll only; no scan, login, cookie persistence, or secret output"]
    async fn qq_qr_anonymous_create_and_poll_smoke() {
        let mut session = start_qr_login().await.expect("create anonymous QQ QR session");
        assert!(session.qr_width > 0);
        assert_eq!(session.qr_modules.len(), session.qr_width * session.qr_width);
        let result = poll_qr_login(&mut session).await.expect("poll anonymous QQ QR session");
        assert!(matches!(result.code, 66 | 67));
        assert!(result.cookie.is_none());
        println!("QQ anonymous QR matrix: {}x{}; safe waiting status: {}", session.qr_width, session.qr_width, result.code);
    }
}
