use super::*;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceRegistry {
    pub schema: u32, pub active: Option<String>, pub sources: Vec<InstalledSource>,
    #[serde(default)] pub configs: BTreeMap<String,Value>,
    #[serde(default)] pub auto_fallback_settings: super::auto_fallback::AutoFallbackSettings,
}
impl Default for SourceRegistry {
    fn default() -> Self { Self { schema: 1, active: None, sources: vec![], configs:BTreeMap::new(),
        auto_fallback_settings: super::auto_fallback::AutoFallbackSettings::default() } }
}
pub struct SourceRepository { root: PathBuf }
impl SourceRepository {
    pub fn new(root: PathBuf) -> Result<Self,String> {
        fs::create_dir_all(root.join("revisions")).map_err(|_| "无法创建音源存储目录".to_string())?;
        Ok(Self { root })
    }
    pub fn root(&self) -> &Path { &self.root }
    fn load(&self) -> Result<SourceRegistry,String> {
        let path = self.root.join("registry.json");
        if !path.exists() { return Ok(SourceRegistry::default()); }
        let bytes = read_limited(&path, MAX_MESSAGE_BYTES)?;
        let registry: SourceRegistry = serde_json::from_slice(&bytes).map_err(|_| "音源安装清单损坏；未覆盖原文件".to_string())?;
        if registry.schema != 1 || registry.sources.len() > MAX_SOURCES { return Err("不支持的音源清单版本或过多音源".into()); }
        for source in &registry.sources {
            SourceValidator::id(&source.id)?;
            SourceValidator::metadata(&source.metadata)?;
            Self::validate_revision(&source.revision)?;
        }
        Ok(registry)
    }
    fn save(&self, registry: &SourceRegistry) -> Result<(),String> {
        self.atomic_write(&self.root.join("registry.json"), &serde_json::to_vec_pretty(registry).map_err(|e| e.to_string())?)
    }
    fn validate_revision(revision: &str) -> Result<(),String> {
        if revision.len() == 64 && revision.bytes().all(|b| b.is_ascii_hexdigit()) { Ok(()) }
        else { Err("非法音源版本摘要".into()) }
    }
    fn script_path(&self, revision: &str) -> Result<PathBuf,String> {
        Self::validate_revision(revision)?;
        Ok(self.root.join("revisions").join(format!("{revision}.js")))
    }
    fn read_script(&self, record: &InstalledSource) -> Result<String,String> {
        let bytes = read_limited(&self.script_path(&record.revision)?, MAX_SCRIPT_BYTES)?;
        if SourceValidator::digest(&bytes) != record.revision { return Err("音源脚本完整性校验失败，请重新安装".into()); }
        String::from_utf8(bytes).map_err(|_| "音源不是 UTF-8 脚本".into())
    }
    fn atomic_write(&self, path: &Path, bytes: &[u8]) -> Result<(),String> {
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let write = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&temp)?;
            file.write_all(bytes)?; file.sync_all()?; fs::rename(&temp,path)?; Ok(())
        })();
        if write.is_err() { let _ = fs::remove_file(temp); return Err("音源原子写入失败；原版本保留".into()); }
        Ok(())
    }
}
pub(super) fn read_limited(path: &Path, limit: usize) -> Result<Vec<u8>,String> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|_| "无法打开音源文件".to_string())?;
    if !file.metadata().map_err(|e|e.to_string())?.is_file() { return Err("音源必须是普通文件".into()); }
    let mut bytes = Vec::new();
    file.take((limit + 1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len() > limit { return Err("音源文件超过大小限制".into()); }
    Ok(bytes)
}
pub struct SourceManager { repository: SourceRepository, state: Mutex<SourceRegistry>, operations: Mutex<()> }
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }
impl SourceManager {
    pub fn new(root: PathBuf) -> Result<Self,String> {
        let repository = SourceRepository::new(root)?; let registry = repository.load()?;
        Ok(Self { repository, state: Mutex::new(registry), operations: Mutex::new(()) })
    }
    pub fn global() -> Result<Arc<Self>,String> {
        if crate::test_sandbox::is_active() {
            // The bin test target links a normal library, so cfg(test) alone is
            // insufficient. Every test thread gets its own installed sources.
            thread_local! {
                static TEST_INSTANCE: std::cell::OnceCell<Result<Arc<SourceManager>, String>> = const { std::cell::OnceCell::new() };
            }
            return TEST_INSTANCE.with(|instance| instance.get_or_init(|| {
                let base = crate::test_sandbox::data_env("APPDATA").ok_or("找不到测试数据目录")?;
                Self::new(PathBuf::from(base).join("AMLight").join("sources")).map(Arc::new)
            }).clone());
        }
        static INSTANCE: OnceLock<Result<Arc<SourceManager>,String>> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let base = crate::test_sandbox::data_env("APPDATA").or_else(||crate::test_sandbox::data_env("LOCALAPPDATA")).ok_or("找不到应用数据目录")?;
            Self::new(PathBuf::from(base).join("AMLight").join("sources")).map(Arc::new)
        }).clone()
    }
    pub fn list(&self) -> Result<Vec<InstalledSource>,String> { Ok(self.state.lock().map_err(|_|"音源清单锁不可用")?.sources.clone()) }
    pub fn get(&self,id:&str) -> Result<InstalledSource,String> {
        self.list()?.into_iter().find(|s|s.id==id).ok_or_else(||"音源未安装或已删除".into())
    }
    pub fn active(&self) -> Result<Option<String>,String> {
        let s = self.state.lock().map_err(|_|"音源清单锁不可用")?;
        Ok(s.active.as_ref().filter(|id|s.sources.iter().any(|r|&r.id==*id && r.enabled)).cloned())
    }
    pub fn config(&self,id:&str)->Result<Value,String>{
        self.get(id)?;
        Ok(self.state.lock().map_err(|_|"音源清单锁不可用")?.configs.get(id).cloned().unwrap_or(json!({})))
    }
    pub fn auto_fallback_settings(&self) -> Result<super::auto_fallback::AutoFallbackSettings,String> {
        Ok(self.state.lock().map_err(|_|"音源清单锁不可用")?.auto_fallback_settings.clone())
    }
    pub fn set_auto_fallback_settings(&self, settings: super::auto_fallback::AutoFallbackSettings) -> Result<(),String> {
        if settings.enabled_backends.iter().any(|backend| !matches!(backend.as_str(),"netease"|"qqmusic"|"kugou"))
            || settings.enabled_backends.len()>3
            || settings.source_priority.len()>MAX_SOURCES
            || settings.source_priority.iter().any(|id|SourceValidator::id(id).is_err())
            || !matches!(settings.preferred_quality.as_str(),"128k"|"320k"|"flac"|"flac24bit") {
            return Err("自动换源设置无效".into());
        }
        self.mutate(|registry| {
            registry.auto_fallback_settings=settings;
            Ok(())
        })
    }
    /// Only this source's explicitly provided configuration is passed to it.
    /// Platform account settings are never read or copied here.
    pub fn set_config(&self,id:&str,config:Value)->Result<(),String>{
        self.get(id)?;
        if !config.is_object() || serde_json::to_vec(&config).map_err(|e|e.to_string())?.len()>16*1024{return Err("音源配置必须是 16 KiB 以内的对象".into());}
        self.mutate(|r|{if !r.sources.iter().any(|s|s.id==id){return Err("音源已删除".into());}r.configs.insert(id.to_owned(),config);Ok(())})
    }
    fn mutate(&self, f: impl FnOnce(&mut SourceRegistry)->Result<(),String>) -> Result<(),String> {
        let mut guard = self.state.lock().map_err(|_|"音源清单锁不可用")?;
        let mut next = guard.clone(); f(&mut next)?; self.repository.save(&next)?; *guard=next; Ok(())
    }
    pub fn set_enabled(&self,id:&str, enabled:bool) -> Result<(),String> {
        let _op = self.operations.lock().map_err(|_|"音源操作锁不可用")?;
        self.mutate(|r| {
            let record = r.sources.iter_mut().find(|s|s.id==id).ok_or("音源不存在")?; record.enabled=enabled;
            if !enabled && r.active.as_deref()==Some(id) { r.active=None; } Ok(())
        })
    }
    pub fn set_active(&self,id:Option<&str>) -> Result<(),String> {
        self.mutate(|r| {
            if let Some(id)=id { if !r.sources.iter().any(|s|s.id==id && s.enabled) { return Err("只能选择已启用音源".into()); } }
            r.active=id.map(str::to_owned); Ok(())
        })
    }
    pub fn install_file(&self,path:&Path, approved:bool) -> Result<InstalledSource,String> {
        if !approved { return Err("必须先确认第三方代码与网络访问提示".into()); }
        let bytes=read_limited(path,MAX_SCRIPT_BYTES)?;
        let script=String::from_utf8(bytes).map_err(|_|"只接受 UTF-8 JavaScript 音源文件")?;
        self.install(script,None,None)
    }
    pub fn install_url(&self,url:&str, approved:bool) -> Result<InstalledSource,String> {
        if !approved { return Err("必须先确认第三方代码与网络访问提示".into()); }
        let url=broker::validate_install_url(url)?;
        let script=broker::download_script(&url)?;
        self.install(script,Some(url),None)
    }
    pub fn replace_file(&self,id:&str,path:&Path,approved:bool)->Result<(),String>{
        if !approved{return Err("必须先确认第三方代码与网络访问提示".into());}
        let prior=self.get(id)?;
        if prior.origin.is_some(){return Err("URL 音源只允许从原安装地址更新".into());}
        let script=String::from_utf8(read_limited(path,MAX_SCRIPT_BYTES)?).map_err(|_|"音源不是 UTF-8 脚本")?;
        self.install(script,None,Some((id,prior.revision.as_str()))).map(|_|())
    }
    fn install(&self, script:String, origin:Option<String>, replacing:Option<(&str,&str)>) -> Result<InstalledSource,String> {
        let _op=self.operations.lock().map_err(|_|"音源操作锁不可用")?;
        let kind=SourceValidator::script(&script)?;
        let kind_str=match kind { SourceKind::Auralis=>"auralis", SourceKind::LxMusic=>"lx" };
        let output=process::invoke(json!({"script":script,"kind":kind_str,"operation":"inspect","params":{}}),&[])?;
        let mut meta_value=output.get("metadata").cloned().unwrap_or(output);
        if let Some(obj)=meta_value.as_object_mut() { obj.insert("kind".into(),json!(kind_str)); }
        let metadata: SourceMetadata=serde_json::from_value(meta_value).map_err(|e|format!("音源声明格式不兼容：{e}"))?;
        SourceValidator::metadata(&metadata)?;
        let seed=origin.clone().unwrap_or_else(||format!("{kind_str}:{}:{}", metadata.id,metadata.name));
        let id=replacing.map(|(id,_)|id.to_owned()).unwrap_or_else(||SourceValidator::digest(seed.as_bytes())[..24].to_string());
        let prior=self.list()?.into_iter().find(|s|s.id==id);
        if let Some((_,revision))=replacing{if prior.as_ref().is_none_or(|s|s.revision!=revision){return Err("音源已删除或版本已改变，取消过期更新".into());}}
        if prior.is_some() && replacing.is_none() { return Err("该音源已安装，请使用更新或先删除".into()); }
        if let Some(old)=&prior {
            if old.metadata.kind!=metadata.kind || (!old.metadata.id.is_empty() && old.metadata.id!=metadata.id) { return Err("更新的插件身份或格式发生变化；旧版本保留".into()); }
            // A new network grant is a new installation requiring user review.
            if old.metadata.domains != metadata.domains { return Err("更新请求了不同的网络权限，请检查后重新导入；旧版本保留".into()); }
        }
        let revision=SourceValidator::digest(script.as_bytes());
        let record=InstalledSource {id:id.clone(),metadata,enabled:prior.as_ref().map(|s|s.enabled).unwrap_or(true),origin,last_error:None,revision:revision.clone(),installed_at:prior.as_ref().map(|s|s.installed_at).unwrap_or_else(now),updated_at:now()};
        self.repository.atomic_write(&self.repository.script_path(&revision)?,script.as_bytes())?;
        self.mutate(|r| {
            if let Some(index)=r.sources.iter().position(|s|s.id==id) { r.sources[index]=record.clone(); }
            else { if r.sources.len()>=MAX_SOURCES { return Err("音源安装数量达到 64 个上限".into()); } r.sources.push(record.clone()); } Ok(())
        })?;
        Ok(record)
    }
    pub fn update(&self,id:&str) -> Result<(),String> {
        let old=self.get(id)?; let url=old.origin.ok_or("本地文件音源请使用文件选择器更新；不会访问隐含更新地址")?;
        let script=broker::download_script(&url)?; self.install(script,Some(url),Some((id,&old.revision))).map(|_|())
    }
    pub fn remove(&self,id:&str) -> Result<(),String> {
        let _op=self.operations.lock().map_err(|_|"音源操作锁不可用")?;
        self.mutate(|r| { if !r.sources.iter().any(|s|s.id==id) { return Err("音源不存在".into()); } r.sources.retain(|s|s.id!=id); r.configs.remove(id); if r.active.as_deref()==Some(id){r.active=None;} Ok(()) })?;
        // Only orphaned immutable scripts, never favorites or playlist files.
        let live=self.list()?;
        if let Ok(files)=fs::read_dir(self.repository.root.join("revisions")){for file in files.flatten(){
            let path=file.path();
            if path.extension().is_some_and(|e|e=="js"){if let Some(revision)=path.file_stem().and_then(|s|s.to_str()){
                if SourceRepository::validate_revision(revision).is_ok() && !live.iter().any(|s|s.revision==revision){let _=fs::remove_file(path);}
            }}
        }}
        Ok(())
    }
    pub fn call(&self,id:&str,capability:SourceCapability,params:Value) -> Result<Value,String> {
        self.call_inner(id,capability,params,None,None)
    }
    pub fn call_with_timeout(&self,id:&str,capability:SourceCapability,params:Value,timeout:Duration) -> Result<Value,String> {
        if timeout.is_zero(){return Err("音源操作超时".into());}
        self.call_inner(id,capability,params,Some(timeout),None)
    }
    pub fn call_with_timeout_and_cancel(&self,id:&str,capability:SourceCapability,params:Value,timeout:Duration,cancelled:Arc<std::sync::atomic::AtomicBool>) -> Result<Value,String> {
        if timeout.is_zero(){return Err("音源操作超时".into());}
        if cancelled.load(std::sync::atomic::Ordering::Relaxed){return Err("自动换源请求已取消".into());}
        self.call_inner(id,capability,params,Some(timeout),Some(cancelled))
    }
    fn call_inner(&self,id:&str,capability:SourceCapability,mut params:Value,timeout:Option<Duration>,cancelled:Option<Arc<std::sync::atomic::AtomicBool>>) -> Result<Value,String> {
        let record=self.get(id)?; if !record.enabled { return Err("音源已禁用".into()); }
        if !record.metadata.capabilities.contains(&capability) { return Err(format!("此音源未声明 {} 能力",capability.as_str())); }
        if !params.is_object(){return Err("音源调用参数必须是对象".into());}
        if timeout.is_some() {
            let platform=params.get("platform").and_then(Value::as_str).ok_or("换源调用需要平台标识")?;
            let declaration=record.metadata.platforms.get(platform).ok_or("音源未声明当前平台，已跳过")?;
            if record.metadata.kind==SourceKind::Auralis
                && !declaration.actions.iter().any(|action| action==capability.as_str()) {
                return Err(format!("平台 {platform} 未声明 {} 能力",capability.as_str()));
            }
        }
        if record.metadata.kind==SourceKind::LxMusic {
            let platform=params.get("platform").and_then(Value::as_str).ok_or("LX 调用需要平台标识")?;
            let declaration=record.metadata.platforms.get(platform).ok_or("LX 音源未声明该平台")?;
            let actions=&declaration.actions;
            let supported=match capability {
                SourceCapability::GetSongUrl=>actions.iter().any(|a|a=="musicUrl"),
                SourceCapability::GetLyrics=>actions.iter().any(|a|a=="lyric"),
                SourceCapability::GetCover=>actions.iter().any(|a|a=="pic"),
                SourceCapability::Search=>actions.iter().any(|a|a=="search"||a=="musicSearch"),
                _=>actions.iter().any(|a|a==capability.as_str()),
            };
            if !supported{return Err(format!("平台 {platform} 未声明 {} 能力",capability.as_str()));}
            if capability == SourceCapability::GetSongUrl {
                let requested = params.get("quality").or_else(|| params.get("type"))
                    .and_then(Value::as_str).and_then(SourceQuality::from_lx).unwrap_or(SourceQuality::K128);
                params["quality"] = json!(declaration.select_quality(requested).as_str());
            }
        }
        params["config"]=self.config(id)?;
        let script=self.repository.read_script(&record)?;
        let kind=match record.metadata.kind {SourceKind::Auralis=>"auralis",SourceKind::LxMusic=>"lx"};
        let request=json!({"script":script,"kind":kind,"operation":capability.as_str(),"params":params});
        let output=match timeout {
            Some(timeout)=>match cancelled {
                Some(cancelled)=>process::invoke_with_timeout_and_cancel(request,&record.metadata.domains,timeout,cancelled)?,
                None=>process::invoke_with_timeout(request,&record.metadata.domains,timeout)?,
            },
            None=>process::invoke(request,&record.metadata.domains)?,
        };
        let current=self.get(id)?; if !current.enabled || current.revision!=record.revision { return Err("音源状态已改变，请重试".into()); }
        Ok(output)
    }
    pub fn test(&self,id:&str) -> Result<String,String> {
        let record=self.get(id)?;
        if !record.enabled{return Ok("音源已禁用，未执行脚本或网络功能".into());}
        let script=self.repository.read_script(&record)?;
        let kind=match record.metadata.kind {SourceKind::Auralis=>"auralis",SourceKind::LxMusic=>"lx"};
        process::invoke(json!({"script":script,"kind":kind,"operation":"inspect","params":{}}),&record.metadata.domains)?;
        if record.metadata.capabilities.contains(&SourceCapability::Search){
            let platforms:Vec<String>=if record.metadata.kind==SourceKind::LxMusic {record.metadata.platforms.iter().filter(|(_,p)|p.actions.iter().any(|a|a=="search"||a=="musicSearch")).map(|(id,_)|id.clone()).collect()}else{vec!["native".into()]};
            let mut failed=Vec::new();
            for platform in platforms{match self.call(id,SourceCapability::Search,json!({"platform":platform,"keyword":"Auralis","query":"Auralis","page":1,"limit":1})){
                Ok(_)=>return Ok(format!("初始化和 {platform} 搜索调用通过；播放、歌词需用具体歌曲另行验证")),
                Err(_)=>failed.push(platform),
            }}
            return Err(format!("初始化通过；搜索调用失败：{}（不会重复刷新）",failed.join(", ")));
        }
        Ok(format!("脚本初始化与声明验证通过（{}）；此音源无搜索能力，播放地址需用具体歌曲验证",record.metadata.version))
    }
}

#[cfg(test)]
mod isolation_tests {
    use super::*;

    #[test]
    fn global_source_registry_is_private_to_each_test_thread() {
        let manager = SourceManager::global().unwrap();
        assert!(manager.list().unwrap().is_empty());
        manager.mutate(|registry| {
            registry.configs.insert("fixture".into(), json!({"private":true}));
            Ok(())
        }).unwrap();
        assert!(Arc::ptr_eq(&manager, &SourceManager::global().unwrap()));
        let mine = manager.repository.root().to_path_buf();
        let other = std::thread::spawn(|| {
            let manager = SourceManager::global().unwrap();
            assert!(manager.list().unwrap().is_empty());
            assert!(manager.state.lock().unwrap().configs.is_empty());
            manager.repository.root().to_path_buf()
        }).join().unwrap();
        assert_ne!(mine, other);
        assert!(mine.starts_with(std::env::temp_dir()));
    }
}
