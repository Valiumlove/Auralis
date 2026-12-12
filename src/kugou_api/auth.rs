//! KuGou's first-party website QR login protocol. See the audit's poll-research.md.
//! Private login values never implement Debug/Serialize and never enter error messages.

use crate::backends::PlatformCard;
use percent_encoding::{percent_decode_str, utf8_percent_encode, NON_ALPHANUMERIC};
use qrcode::{types::Color, EcLevel, QrCode};
use reqwest::{header, Client, Response};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

const CREATE_URL: &str = "https://login-user.kugou.com/v2/qrcode";
const POLL_URL: &str = "https://login-user.kugou.com/v2/get_userinfo_qrcode";
const EXCHANGE_URL: &str = "https://loginservice.kugou.com/v1/login_by_token_get";
const QR_PREFIX: &str = "https://h5.kugou.com/apps/loginQRCode/html/index.html?appid=1014&";
const REFERER: &str = "https://login-user.kugou.com/login/?appid=1014";
// Public protocol salt embedded in the current official website SDK.
const SIGN_SALT: &str = "NVPh5oo715z5DIWAeQlhMDsWXXQV4hwt";
const MAX_BODY: usize = 1024 * 1024;
const MAX_COOKIE: usize = 32 * 1024;
const SESSION_LIFETIME: Duration = Duration::from_secs(180);

#[derive(Clone, Default)]
pub struct KugouAccountInfo {
    pub logged_in: bool,
    pub user_id: u64,
    pub nickname: String,
    pub avatar_url: Option<String>,
    pub message: String,
    pub verified_cookie: Option<String>,
}

/// Deliberately has no Debug/Serialize implementation.
pub struct KugouQrLoginSession {
    pub id: String,
    pub qr_width: usize,
    pub qr_modules: Vec<bool>,
    client: Client,
    qrcode: String,
    mid: String,
    cookies: ScopedCookies,
    created: Instant,
    terminal: bool,
    pending_avatar_url: Option<String>,
}

pub struct KugouQrPollResult {
    pub code: i64,
    pub message: String,
    pub cookie: Option<String>,
    pub account: Option<KugouAccountInfo>,
}

impl KugouQrPollResult {
    fn status(code: i64, message: &str) -> Self {
        Self { code, message: message.to_owned(), cookie: None, account: None }
    }
}

fn client() -> Result<Client, String> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build().map_err(|_| "无法初始化酷狗登录连接".to_string())
}

pub async fn start_qr_login() -> Result<KugouQrLoginSession, String> {
    let mut session = KugouQrLoginSession {
        id: hex(&random_bytes::<16>()?), qr_width: 0, qr_modules: Vec::new(),
        client: client()?, qrcode: String::new(), mid: hex(&random_bytes::<16>()?),
        cookies: ScopedCookies::default(), created: Instant::now(), terminal: false, pending_avatar_url: None,
    };
    let mut params = qr_params(&session.mid)?;
    params.insert("type".into(), "1".into());
    params.insert("qrcode_txt".into(), QR_PREFIX.into());
    let reply = request_json(&session.client, &mut session.cookies, CREATE_URL, params, false).await?;
    require_success(&reply.value)?;
    session.qrcode = bounded_string(&reply.value["data"], "qrcode", 4096)?;
    let payload = format!("{QR_PREFIX}qrcode={}", session.qrcode);
    let qr = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::L)
        .map_err(|_| "无法生成酷狗登录二维码".to_string())?;
    session.qr_width = qr.width();
    session.qr_modules = (0..session.qr_width).flat_map(|y| {
        let qr = &qr;
        (0..session.qr_width).map(move |x| qr[(x, y)] == Color::Dark)
    }).collect();
    Ok(session)
}

pub async fn poll_qr_login(session: &mut KugouQrLoginSession) -> Result<KugouQrPollResult, String> {
    if session.terminal { return Err("酷狗扫码会话已结束，请刷新二维码".to_string()); }
    if session.created.elapsed() >= SESSION_LIFETIME {
        session.terminal = true;
        return Ok(KugouQrPollResult::status(65, "二维码已过期，请刷新"));
    }
    let mut params = qr_params(&session.mid)?;
    params.insert("qrcode".into(), session.qrcode.clone());
    let reply = request_json(&session.client, &mut session.cookies, POLL_URL, params, false).await?;
    require_success(&reply.value)?;
    match integer(&reply.value["data"]["status"]) {
        Some(1) => Ok(KugouQrPollResult::status(66, "请使用酷狗音乐手机 App 扫码")),
        Some(2) => {
            session.pending_avatar_url = account_avatar_url(&reply.value["data"]);
            Ok(KugouQrPollResult::status(67, "已扫码，请在酷狗音乐手机 App 上确认"))
        }
        Some(0) => {
            session.terminal = true;
            Ok(KugouQrPollResult::status(65, "二维码已过期，请刷新"))
        }
        Some(4) => {
            // The QR token is exchanged only once; it is never treated as a Cookie.
            session.terminal = true;
            let user_id = positive_user_id(&reply.value["data"]["userid"])?;
            let token = bounded_string(&reply.value["data"], "token", 16 * 1024)?;
            let mut account = exchange_token(&session.client, &mut session.cookies, &session.mid, "-", user_id, &token).await?;
            let cookie = account.verified_cookie.clone().ok_or_else(|| "酷狗未返回可保存的登录凭据，请重新扫码".to_string())?;
            if !account.logged_in || account.user_id != user_id {
                return Err("酷狗尚未确认账号身份，请重新扫码".to_string());
            }
            // Profile metadata is accepted only after the same QR identity was verified.
            if account.avatar_url.is_none() {
                account.avatar_url = account_avatar_url(&reply.value["data"])
                    .or_else(|| session.pending_avatar_url.take());
            }
            Ok(KugouQrPollResult { code: 0, message: "酷狗音乐登录成功".to_string(), cookie: Some(cookie), account: Some(account) })
        }
        _ => { session.terminal = true; Err("酷狗返回了尚未支持的扫码状态，请刷新重试".to_string()) }
    }
}

/// A pasted user id/nickname is never accepted as proof of authentication.
pub async fn verify_account(cookie: &str) -> Result<KugouAccountInfo, String> {
    let cookie = normalize_cookie(cookie);
    let auth = cookie_auth(&cookie).ok_or_else(|| "酷狗 Cookie 缺少完整登录凭据".to_string())?;
    let mut cookies = ScopedCookies::from_saved(&cookie);
    let mid = cookie_value(&cookie, "kg_mid").filter(|v| valid_device(v))
        .unwrap_or(hex(&random_bytes::<16>()?));
    let dfid = cookie_value(&cookie, "kg_dfid").filter(|v| valid_device(v)).unwrap_or_else(|| "-".into());
    let account = exchange_token(&client()?, &mut cookies, &mid, &dfid, auth.user_id, &auth.token).await?;
    Ok(account)
}

pub async fn fetch_user_playlists(_cookie: &str) -> Result<Vec<PlatformCard>, String> {
    Err("酷狗个人云端歌单尚未接入；当前可浏览官方推荐歌单与排行榜".to_string())
}

fn now_ms() -> Result<u64, String> {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|t| t.as_millis() as u64)
        .map_err(|_| "系统时间异常，无法进行酷狗登录".to_string())
}

fn qr_params(mid: &str) -> Result<BTreeMap<String, String>, String> {
    Ok(BTreeMap::from([
        ("appid".into(), "1014".into()), ("clientver".into(), "8131".into()),
        ("clienttime".into(), now_ms()?.to_string()), ("mid".into(), mid.into()),
        ("uuid".into(), mid.into()), ("dfid".into(), "-".into()), ("plat".into(), "4".into()),
    ]))
}

fn signature(params: &BTreeMap<String, String>) -> String {
    let mut raw = SIGN_SALT.to_owned();
    for (key, value) in params { raw.push_str(key); raw.push('='); raw.push_str(value); }
    raw.push_str(SIGN_SALT);
    crate::listen_together::md5_hex(raw.as_bytes()).to_uppercase()
}

fn signed_url(endpoint: &str, mut params: BTreeMap<String, String>) -> Result<Url, String> {
    params.entry("srcappid".into()).or_insert_with(|| "2919".into());
    params.insert("signature".into(), signature(&params));
    let mut url = Url::parse(endpoint).map_err(|_| "酷狗登录地址无效".to_string())?;
    url.query_pairs_mut().extend_pairs(params);
    Ok(url)
}

struct Reply { value: Value, fresh_kugoo: Option<String> }

async fn request_json(client: &Client, cookies: &mut ScopedCookies, endpoint: &str,
    params: BTreeMap<String, String>, post: bool) -> Result<Reply, String> {
    let url = signed_url(endpoint, params)?;
    let mut request = if post { client.post(url.clone()) } else { client.get(url.clone()) };
    request = request.header(header::REFERER, REFERER);
    if post { request = request.header(header::ORIGIN, "https://login-user.kugou.com"); }
    if let Some(cookie) = cookies.header_for(&url) { request = request.header(header::COOKIE, cookie); }
    let response = request.send().await.map_err(|_| "酷狗登录连接失败，请稍后重试".to_string())?;
    let challenge = response.headers().contains_key("ssa-code");
    let fresh_kugoo = cookies.receive(&url, response.headers());
    let value = read_json(response).await?;
    if challenge && integer(&value["status"]) != Some(1) {
        return Err("酷狗要求在官方页面完成人机验证，当前原生登录暂无法继续".to_string());
    }
    Ok(Reply { value, fresh_kugoo })
}

async fn read_json(mut response: Response) -> Result<Value, String> {
    if !response.status().is_success() {
        return Err(format!("酷狗登录服务返回 HTTP {}", response.status().as_u16()));
    }
    if response.content_length().is_some_and(|n| n > MAX_BODY as u64) {
        return Err("酷狗登录响应超出限制".to_string());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "读取酷狗登录响应失败".to_string())? {
        if bytes.len().saturating_add(chunk.len()) > MAX_BODY { return Err("酷狗登录响应超出限制".to_string()); }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| "酷狗登录响应格式已变化".to_string())?;
    if !value.is_object() { return Err("酷狗登录响应格式无效".to_string()); }
    Ok(value)
}

fn integer(value: &Value) -> Option<i64> { value.as_i64().or_else(|| value.as_str()?.parse().ok()) }
fn positive_user_id(value: &Value) -> Result<u64, String> {
    integer(value).filter(|id| *id > 0).map(|id| id as u64).ok_or_else(|| "酷狗返回的账号标识无效".to_string())
}
fn bounded_string(value: &Value, key: &str, max: usize) -> Result<String, String> {
    value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control))
        .map(str::to_owned).ok_or_else(|| "酷狗登录响应字段无效".to_string())
}
fn require_success(value: &Value) -> Result<(), String> {
    if integer(&value["status"]) == Some(1) { Ok(()) } else {
        let code = integer(&value["error_code"]).unwrap_or(-1);
        Err(format!("酷狗登录服务未接受请求（状态 {code}），请重新登录"))
    }
}

fn account_avatar_url(data: &Value) -> Option<String> {
    let raw = data.get("pic").and_then(Value::as_str)?.trim();
    if raw.is_empty() || raw.len() > 8192 || raw.chars().any(char::is_control) { return None; }
    let normalized = if raw.starts_with("//") { format!("https:{raw}") }
        else if let Some(rest) = raw.strip_prefix("http://") { format!("https://{rest}") }
        else { raw.to_owned() };
    let url = Url::parse(&normalized).ok()?;
    if url.scheme() != "https" || url.host_str().is_none()
        || !url.username().is_empty() || url.password().is_some() { return None; }
    Some(normalized)
}

async fn exchange_token(client: &Client, cookies: &mut ScopedCookies, mid: &str, dfid: &str,
    user_id: u64, token: &str) -> Result<KugouAccountInfo, String> {
    let ms = now_ms()?;
    let alphabet = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let random = random_bytes::<16>()?;
    let password: String = random.iter().map(|b| alphabet[*b as usize % alphabet.len()] as char).collect();
    let params_cipher = encrypt_aes(&password, json!({ "token": token }).to_string().as_bytes())?;
    let pk = encrypt_rsa(json!({ "clienttime_ms": ms, "key": password }).to_string().as_bytes())?;
    let params = BTreeMap::from([
        ("appid".into(), "1014".into()), ("clientver".into(), "1000".into()),
        ("clienttime".into(), (ms / 1000).to_string()), ("clienttime_ms".into(), ms.to_string()),
        ("mid".into(), mid.into()), ("uuid".into(), mid.into()), ("dfid".into(), dfid.into()),
        ("dev".into(), "web".into()), ("plat".into(), "4".into()),
        ("userid".into(), user_id.to_string()), ("pk".into(), pk), ("params".into(), params_cipher),
    ]);
    let reply = request_json(client, cookies, EXCHANGE_URL, params, true).await?;
    require_success(&reply.value)?;
    // Only freshly returned server data counts as identity evidence.
    let fresh_auth = reply.fresh_kugoo.as_deref().and_then(|value| cookie_auth(&format!("KuGoo={value}")));
    let returned_id = reply.value.pointer("/data/userid").and_then(integer).filter(|id| *id > 0).map(|id| id as u64);
    if fresh_auth.as_ref().is_some_and(|auth| auth.user_id != user_id)
        || returned_id.is_some_and(|id| id != user_id) {
        return Err("酷狗返回的账号身份不一致，请重新登录".to_string());
    }
    if fresh_auth.is_none() && returned_id != Some(user_id) {
        return Err("酷狗未返回可验证的账号身份，暂不能确认登录成功".to_string());
    }
    let nickname = reply.value.pointer("/data/nickname").and_then(Value::as_str)
        .filter(|s| s.len() <= 1024 && !s.chars().any(char::is_control)).map(str::to_owned)
        .or_else(|| fresh_auth.map(|auth| auth.nickname)).filter(|s| !s.is_empty()).unwrap_or_else(|| "酷狗用户".into());
    let verified_cookie = cookies.saved_credentials(mid);
    if cookie_auth(&verified_cookie).is_none_or(|auth| auth.user_id != user_id) {
        return Err("酷狗未返回可保存的完整登录凭据，请重新扫码".to_string());
    }
    Ok(KugouAccountInfo { logged_in: true, user_id, nickname,
        avatar_url: account_avatar_url(&reply.value["data"]),
        message: "酷狗账号已通过服务器验证；个人云端歌单暂未接入".into(),
        verified_cookie: Some(verified_cookie) })
}

/// Accept a Cookie header or the official composite KuGoo value; reject header injection.
pub fn normalize_cookie(raw: &str) -> String {
    if raw.len() > MAX_COOKIE || raw.bytes().any(|b| b.is_ascii_control() || !b.is_ascii()) { return String::new(); }
    let mut raw = raw.trim();
    if raw.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("cookie:")) { raw = raw[7..].trim(); }
    if !raw.contains(';') && raw.starts_with("KugooID=") && raw.contains("&t=") {
        return format!("KuGoo={}", utf8_percent_encode(raw, NON_ALPHANUMERIC));
    }
    let mut pairs = BTreeMap::new();
    for part in raw.split(';') {
        let Some((name, value)) = part.trim().split_once('=') else { continue; };
        let name = name.trim(); let value = value.trim();
        if valid_cookie_name(name) && valid_cookie_value(value)
            && !matches!(name.to_ascii_lowercase().as_str(), "domain" | "path" | "expires" | "max-age" | "samesite") {
            pairs.insert(name.to_owned(), value.to_owned());
        }
    }
    pairs.into_iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; ")
}

fn valid_cookie_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 256 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}
fn valid_cookie_value(value: &str) -> bool {
    value.len() <= 16 * 1024 && value.bytes().all(|b| b >= 0x21 && b <= 0x7e && ![0x22, 0x5c, 0x2c, 0x3b].contains(&b))
}
fn valid_device(value: &str) -> bool { !value.is_empty() && value.len() <= 256 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_=".contains(&b)) }
fn cookie_value(cookie: &str, wanted: &str) -> Option<String> {
    cookie.split(';').find_map(|part| {
        let (name, value) = part.trim().split_once('=')?;
        (name == wanted).then(|| value.to_owned())
    })
}

struct CookieAuth { user_id: u64, token: String, nickname: String }
fn cookie_auth(cookie: &str) -> Option<CookieAuth> {
    let raw = cookie_value(cookie, "KuGoo")?;
    let decoded = percent_decode_str(&raw).decode_utf8().ok()?;
    let fields: BTreeMap<_, _> = decoded.split('&').filter_map(|item| item.split_once('=')).collect();
    let user_id = fields.get("KugooID")?.parse::<u64>().ok().filter(|id| *id > 0)?;
    let token = fields.get("t")?.to_string();
    if token.is_empty() || token.len() > 16 * 1024 || token.chars().any(char::is_control) { return None; }
    let nickname = fields.get("NickName").and_then(|s| decode_cookie_nickname(s)).unwrap_or_default();
    Some(CookieAuth { user_id, token, nickname })
}

// The official website stores legacy JavaScript escape() text in NickName,
// including UTF-16 %uXXXX units. Decode those units as data without eval.
fn decode_cookie_nickname(raw: &str) -> Option<String> {
    let decoded = percent_decode_str(raw).decode_utf8_lossy();
    let bytes = decoded.as_bytes();
    let mut units = Vec::with_capacity(decoded.len());
    let mut offset = 0;
    while offset < bytes.len() {
        if bytes[offset..].starts_with(b"%u") && offset + 6 <= bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[offset + 2..offset + 6]) {
                if let Ok(unit) = u16::from_str_radix(hex, 16) {
                    units.push(unit); offset += 6; continue;
                }
            }
        }
        let ch = decoded[offset..].chars().next()?;
        let mut encoded = [0; 2];
        units.extend_from_slice(ch.encode_utf16(&mut encoded));
        offset += ch.len_utf8();
    }
    String::from_utf16(&units).ok().filter(|s| s.len() <= 1024 && !s.chars().any(char::is_control))
}

#[derive(Default)]
struct ScopedCookies { entries: Vec<ScopedCookie> }
struct ScopedCookie { name: String, value: String, domain: String, path: String, host_only: bool, secure: bool }
impl ScopedCookies {
    fn from_saved(raw: &str) -> Self {
        let entries = raw.split(';').filter_map(|part| part.trim().split_once('='))
            .map(|(name, value)| ScopedCookie { name: name.into(), value: value.into(), domain: "kugou.com".into(), path: "/".into(), host_only: false, secure: true }).collect();
        Self { entries }
    }
    fn receive(&mut self, url: &Url, headers: &header::HeaderMap) -> Option<String> {
        let host = url.host_str().unwrap_or_default();
        let mut fresh_kugoo = None;
        for header in headers.get_all(header::SET_COOKIE) {
            let Ok(raw) = header.to_str() else { continue; };
            if raw.len() > MAX_COOKIE { continue; }
            let mut parts = raw.split(';');
            let Some((name, value)) = parts.next().and_then(|part| part.trim().split_once('=')) else { continue; };
            if !valid_cookie_name(name) || !valid_cookie_value(value) { continue; }
            let mut cookie = ScopedCookie { name: name.into(), value: value.into(), domain: host.into(),
                path: "/".into(), host_only: true, secure: false };
            let mut remove = value.is_empty();
            let mut valid = true;
            for part in parts {
                let (key, val) = part.trim().split_once('=').unwrap_or((part.trim(), ""));
                match key.to_ascii_lowercase().as_str() {
                    "domain" => {
                        let domain = val.trim().trim_start_matches('.').to_ascii_lowercase();
                        if !(domain == "kugou.com" || domain.ends_with(".kugou.com")) || !domain_matches(host, &domain) { valid = false; }
                        cookie.domain = domain; cookie.host_only = false;
                    }
                    "path" if val.starts_with('/') => cookie.path = val.into(),
                    "secure" => cookie.secure = true,
                    "max-age" => if val.trim().parse::<i64>().is_ok_and(|n| n <= 0) { remove = true; },
                    _ => {}
                }
            }
            if !valid { continue; }
            self.entries.retain(|c| !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path));
            if !remove && self.entries.len() < 128 {
                if cookie.name == "KuGoo" { fresh_kugoo = Some(cookie.value.clone()); }
                self.entries.push(cookie);
            }
        }
        fresh_kugoo
    }
    fn header_for(&self, url: &Url) -> Option<String> {
        let host = url.host_str()?;
        if !(host == "kugou.com" || host.ends_with(".kugou.com")) { return None; }
        let mut entries: Vec<_> = self.entries.iter().filter(|c| {
            (if c.host_only { host == c.domain } else { domain_matches(host, &c.domain) })
                && (!c.secure || url.scheme() == "https") && path_matches(url.path(), &c.path)
        }).collect();
        entries.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        let raw = entries.into_iter().map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; ");
        (!raw.is_empty() && raw.len() <= MAX_COOKIE).then_some(raw)
    }
    fn saved_credentials(&self, mid: &str) -> String {
        let kugoo = self.entries.iter().rev().find(|c| c.name == "KuGoo").map(|c| c.value.as_str()).unwrap_or_default();
        if kugoo.is_empty() { return String::new(); }
        let mut raw = format!("KuGoo={kugoo}; kg_mid={mid}");
        if let Some(dfid) = self.entries.iter().rev().find(|c| c.name == "kg_dfid") {
            raw.push_str("; kg_dfid="); raw.push_str(&dfid.value);
        }
        normalize_cookie(&raw)
    }
}
fn domain_matches(host: &str, domain: &str) -> bool { host == domain || host.strip_suffix(domain).is_some_and(|prefix| prefix.ends_with('.')) }
fn path_matches(path: &str, cookie_path: &str) -> bool {
    path == cookie_path || path.strip_prefix(cookie_path).is_some_and(|tail| cookie_path.ends_with('/') || tail.starts_with('/'))
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
#[cfg(target_os = "windows")]
fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut bytes = [0; N];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()
        .map_err(|_| "无法生成安全的酷狗登录会话".to_string())?;
    Ok(bytes)
}
#[cfg(not(target_os = "windows"))]
fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    use std::io::Read;
    let mut bytes = [0; N];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|_| "无法生成安全的酷狗登录会话".to_string())?;
    Ok(bytes)
}

#[cfg(target_os = "windows")]
mod crypto {
    use windows::core::PCWSTR;
    use windows::Win32::Security::Cryptography::*;
    struct Algorithm(BCRYPT_ALG_HANDLE);
    impl Drop for Algorithm { fn drop(&mut self) { unsafe { let _ = BCryptCloseAlgorithmProvider(self.0, 0); } } }
    struct Key(BCRYPT_KEY_HANDLE);
    impl Drop for Key { fn drop(&mut self) { unsafe { let _ = BCryptDestroyKey(self.0); } } }
    fn algorithm(name: PCWSTR) -> Result<Algorithm, String> {
        let mut handle = BCRYPT_ALG_HANDLE::default();
        unsafe { BCryptOpenAlgorithmProvider(&mut handle, name, PCWSTR::null(), Default::default()) }.ok().map_err(|_| error())?;
        Ok(Algorithm(handle))
    }
    fn error() -> String { "无法完成酷狗官方登录凭据加密".to_string() }
    pub(super) fn aes(password: &str, plaintext: &[u8]) -> Result<String, String> {
        let algorithm = algorithm(BCRYPT_AES_ALGORITHM)?;
        let mode: Vec<u8> = "ChainingModeCBC\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        unsafe { BCryptSetProperty(algorithm.0.into(), BCRYPT_CHAINING_MODE, &mode, 0) }.ok().map_err(|_| error())?;
        // The SDK uses the 32 ASCII hex digits as an AES-256 key, not decoded MD5 bytes.
        let secret = crate::listen_together::md5_hex(password.as_bytes());
        let mut handle = BCRYPT_KEY_HANDLE::default();
        unsafe { BCryptGenerateSymmetricKey(algorithm.0, &mut handle, None, secret.as_bytes(), 0) }.ok().map_err(|_| error())?;
        let key = Key(handle);
        let mut iv = secret.as_bytes()[16..].to_vec();
        let mut output = vec![0u8; plaintext.len() + 16];
        let mut written = 0;
        unsafe { BCryptEncrypt(key.0, Some(plaintext), None, Some(&mut iv), Some(&mut output), &mut written, BCRYPT_BLOCK_PADDING) }.ok().map_err(|_| error())?;
        output.truncate(written as usize);
        Ok(super::hex(&output))
    }
    pub(super) fn rsa(plaintext: &[u8]) -> Result<String, String> {
        const MODULUS: &str = "B1B1EC76A1BBDBF0D18E8CD9A87E53FA3881E2F004C67C9DDA2CA677DBEFA3D61DF8463FE12D84FF4B4699E02C9D41CAB917F5A8FB9E35580C4BDF97763A0420A476295D763EE10174E6F9EBF7DF8A77BA5B20CDA4EE705DEF5BBA3C88567B9656E52C9CD5CD95CA735FF2D25F762B133273EEEB7B4F3EA8B6DA29040F3B67CD";
        if !plaintext.is_ascii() || plaintext.len() > 128 { return Err(error()); }
        let algorithm = algorithm(BCRYPT_RSA_ALGORITHM)?;
        let mut blob = Vec::new();
        for n in [0x31415352u32, 1024, 3, 128, 0, 0] { blob.extend_from_slice(&n.to_le_bytes()); }
        blob.extend_from_slice(&[1, 0, 1]);
        for i in (0..MODULUS.len()).step_by(2) {
            blob.push(u8::from_str_radix(&MODULUS[i..i + 2], 16).map_err(|_| error())?);
        }
        let mut handle = BCRYPT_KEY_HANDLE::default();
        unsafe { BCryptImportKeyPair(algorithm.0, None, BCRYPT_RSAPUBLIC_BLOB, &mut handle, &blob, 0) }.ok().map_err(|_| error())?;
        let key = Key(handle);
        // Official NoPadding places the ASCII text first, then pads on the right.
        let mut input = [0u8; 128]; input[..plaintext.len()].copy_from_slice(plaintext);
        let mut output = [0u8; 128]; let mut written = 0;
        unsafe { BCryptEncrypt(key.0, Some(&input), None, None, Some(&mut output), &mut written, BCRYPT_PAD_NONE) }.ok().map_err(|_| error())?;
        let result = super::hex(&output[..written as usize]);
        // The SDK formats 16-bit limbs, retaining zeros within each limb.
        Ok(result.trim_start_matches("0000").to_owned())
    }
}
#[cfg(target_os = "windows")]
fn encrypt_aes(password: &str, plaintext: &[u8]) -> Result<String, String> { crypto::aes(password, plaintext) }
#[cfg(target_os = "windows")]
fn encrypt_rsa(plaintext: &[u8]) -> Result<String, String> { crypto::rsa(plaintext) }
#[cfg(not(target_os = "windows"))]
fn encrypt_aes(_password: &str, _plaintext: &[u8]) -> Result<String, String> { Err("当前平台尚未接入酷狗官方登录加密".into()) }
#[cfg(not(target_os = "windows"))]
fn encrypt_rsa(_plaintext: &[u8]) -> Result<String, String> { Err("当前平台尚未接入酷狗官方登录加密".into()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_avatar_reads_official_pic_and_rejects_non_web_urls() {
        assert_eq!(account_avatar_url(&json!({"pic":"http://imge.kugou.com/avatar.jpg"})).as_deref(),
            Some("https://imge.kugou.com/avatar.jpg"));
        assert_eq!(account_avatar_url(&json!({"pic":" //imge.kugou.com/avatar.jpg "})).as_deref(),
            Some("https://imge.kugou.com/avatar.jpg"));
        for pic in ["", "file:///C:/avatar.jpg", "javascript:alert(1)", "https:///", "https://user:secret@example.com/avatar.jpg"] {
            assert!(account_avatar_url(&json!({"pic":pic})).is_none());
        }
        assert!(account_avatar_url(&json!({"nickname":"test"})).is_none());
    }
    #[test]
    fn cookie_input_rejects_header_injection_and_requires_credentials() {
        assert!(normalize_cookie("KuGoo=x\r\nHost: example.com").is_empty());
        assert!(cookie_auth(&normalize_cookie("KuGoo=KugooID%3D123%26NickName%3Dtest")).is_none());
        let raw = normalize_cookie("Cookie: KuGoo=KugooID%3D123%26t%3DTEST_ONLY_INVALID%26NickName%3Dtest; kg_mid=abcd");
        let auth = cookie_auth(&raw).unwrap();
        assert_eq!(auth.user_id, 123); assert_eq!(auth.nickname, "test");
    }
    #[test]
    fn official_cookie_nickname_decodes_legacy_utf16_and_rejects_controls() {
        let cookie = "KuGoo=KugooID%3D123%26t%3DTEST_ONLY_INVALID%26NickName%3D%25u4E2D%25u6587%25uD83D%25uDE03";
        assert_eq!(cookie_auth(cookie).unwrap().nickname, "中文😃");
        assert_eq!(decode_cookie_nickname("Alice%20B").as_deref(), Some("Alice B"));
        assert!(decode_cookie_nickname("safe%u000Ainjected").is_none());
        assert!(decode_cookie_nickname("unpaired%uD83D").is_none());
        assert!(decode_cookie_nickname(&"%u4E2D".repeat(342)).is_none());
    }
    #[test]
    fn server_cookie_scope_excludes_unrelated_hosts_and_paths() {
        let origin = Url::parse(EXCHANGE_URL).unwrap();
        let mut cookies = ScopedCookies::default();
        let mut headers = header::HeaderMap::new();
        headers.append(header::SET_COOKIE, header::HeaderValue::from_static("KuGoo=TEST_ONLY_INVALID; Domain=.kugou.com; Path=/; Secure"));
        headers.append(header::SET_COOKIE, header::HeaderValue::from_static("evil=x; Domain=example.com; Path=/"));
        headers.append(header::SET_COOKIE, header::HeaderValue::from_static("private=x; Path=/private"));
        cookies.receive(&origin, &headers);
        assert_eq!(cookies.header_for(&Url::parse(POLL_URL).unwrap()).as_deref(), Some("KuGoo=TEST_ONLY_INVALID"));
        assert!(cookies.header_for(&Url::parse("https://notkugou.com/").unwrap()).is_none());
        assert!(cookies.header_for(&Url::parse("http://m.kugou.com/").unwrap()).is_none());
    }
    #[test]
    fn signature_uses_raw_text_then_url_encoding() {
        let params = BTreeMap::from([("appid".into(), "1014".into()), ("qrcode_txt".into(), QR_PREFIX.into())]);
        // Independently computed with the official SDK's faultylabs.MD5.
        assert_eq!(signature(&params), "7BAA30E330937D0FDB8D2287FABA0A53");
    }
    #[test]
    #[cfg(target_os = "windows")]
    fn credential_encryption_matches_official_sdk_vectors() {
        assert_eq!(encrypt_aes("0123456789ABCDEF", br#"{"token":"TEST_ONLY_NOT_A_CREDENTIAL"}"#).unwrap(),
            "b537804540374499cce83b0955ba3e5f54775079e7ba623aad83793bd3f0fff02afe2aaa85718262660c99d90a6f142a");
        assert_eq!(encrypt_rsa(br#"{"clienttime_ms":1730000000000,"key":"0123456789ABCDEF"}"#).unwrap(),
            "1776a6e0fce069c59745ceaa5ddf32b2297f30f5f46f6b6779d4a932eb3d01a0ad16f84ceea8d87c07539f692c7ba904b150eef9524fdb95be3b6e6a7e293bade4fdafc180aeedca41a4910a338eb5405c729f22611310c82b6ff445b881e08173953534a9145fa764fdab46c6d682388bf751728361f7a0d3d105ce0e93bcdc");
    }
    #[tokio::test]
    #[ignore = "Contacts official KuGou servers anonymously; never prints login material"]
    async fn kugou_anonymous_native_qr_create_and_single_poll() {
        let mut session = start_qr_login().await.expect("official anonymous QR create must succeed");
        assert!(session.qr_width > 0 && session.qr_width <= 177);
        assert_eq!(session.qr_modules.len(), session.qr_width * session.qr_width);
        assert!(session.qr_modules.iter().any(|dark| *dark));
        assert!(session.qr_modules.iter().any(|dark| !*dark));
        let result = poll_qr_login(&mut session).await.expect("official anonymous QR poll must succeed");
        assert!(matches!(result.code, 65 | 66 | 67));
        assert!(result.cookie.is_none()); assert!(result.account.is_none());
    }
    #[tokio::test]
    #[ignore = "Contacts official KuGou auth endpoint using an explicitly invalid synthetic token"]
    async fn kugou_official_server_rejects_synthetic_cookie() {
        let cookie = normalize_cookie("KugooID=1&t=TEST_ONLY_INVALID_NOT_A_CREDENTIAL&NickName=TEST_ONLY");
        assert!(verify_account(&cookie).await.is_err());
    }
}
