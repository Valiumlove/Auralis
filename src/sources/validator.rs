use super::*;
use sha2::{Digest, Sha256};

pub struct SourceValidator;
impl SourceValidator {
    pub fn script(script: &str) -> Result<SourceKind, String> {
        if script.is_empty() || script.len() > MAX_SCRIPT_BYTES || script.contains('\0') {
            return Err("音源文件为空、超过 2 MiB 或包含无效字符".into());
        }
        // These checks improve error messages, not the isolation boundary. No
        // module loader, Node globals, OS, filesystem, FFI or eval host are exposed.
        if script.contains("auralis.register") { Ok(SourceKind::Auralis) }
        else if (script.contains("lx") && (script.contains("inited") || script.contains("EVENT_NAMES")))
            || Self::has_source_header(script) { Ok(SourceKind::LxMusic) }
        else { Err("无法识别：需要 Auralis register 插件或 LX Music lx 事件音源脚本".into()) }
    }
    // Obfuscated LX scripts can hide every event/global name. A metadata header
    // only makes the file a candidate: the isolated worker must still execute
    // it and receive a valid LX initialization before installation is committed.
    fn has_source_header(script: &str) -> bool {
        let text = script.trim_start_matches('\u{feff}').trim_start();
        let Some(comment) = text.strip_prefix("/*").and_then(|s| s.split_once("*/").map(|(head, _)| head)) else { return false; };
        let mut name = false;
        let mut version = false;
        for line in comment.lines().take(80) {
            let line = line.trim().trim_start_matches('*').trim();
            name |= line.strip_prefix("@name ").is_some_and(|v| !v.trim().is_empty());
            version |= line.strip_prefix("@version ").is_some_and(|v| !v.trim().is_empty());
        }
        name && version
    }
    pub fn metadata(meta: &SourceMetadata) -> Result<(), String> {
        if meta.name.trim().is_empty() || meta.name.len() > 256 || meta.version.len() > 64
            || meta.description.len() > 4096 || meta.platforms.len() > 24
            || meta.capabilities.len() > 7 || meta.domains.len() > 64 {
            return Err("音源声明不合法或超出限制".into());
        }
        for domain in &meta.domains {
            if domain.is_empty() || domain.len() > 253 || !domain.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-') {
                return Err("域名权限必须是完整主机名，不支持通配符或路径".into());
            }
        }
        for (id,platform) in &meta.platforms {
            if id.is_empty()||id.len()>32||!id.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'||c==b'-')
                ||platform.actions.len()>32||platform.qualitys.len()>32
                ||platform.actions.iter().chain(platform.qualitys.iter()).any(|v|v.len()>64){
                return Err("平台能力声明超过限制或标识不合法".into());
            }
        }
        Ok(())
    }
    pub fn id(id: &str) -> Result<(), String> {
        if id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()) { Ok(()) }
        else { Err("非法音源安装 ID".into()) }
    }
    pub fn digest(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obfuscated_lx_header_is_a_candidate_not_a_rejection() {
        let script = "/*!\n * @name Obfuscated source\n * @version 8\n */\n(function(){})();";
        assert_eq!(SourceValidator::script(script).unwrap(), SourceKind::LxMusic);
        assert_eq!(SourceValidator::script(&format!("\u{feff}{script}")).unwrap(), SourceKind::LxMusic);
        assert!(SourceValidator::script("not a plugin").is_err());
        assert!(SourceValidator::script("/* @name Missing version */").is_err());
        assert!(SourceValidator::script("const text = '@name X @version 8';").is_err());
        assert_eq!(SourceValidator::script("auralis.register({name:'Native'})").unwrap(), SourceKind::Auralis);
    }
}
