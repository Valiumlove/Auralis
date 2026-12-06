# Auralis 原生音源插件架构

本文描述 `src/sources` 的实际实现与调用边界。兼容性证据、真实 LX 脚本
差异和缺失 API 另见 `source-compatibility.md`。插件不是播放引擎，不获得
账号配置、应用状态、窗口、队列或 Media Foundation / WASAPI 对象。

## 模块与数据流

```text
设置 / 音乐服务 / 音源管理
  -> SourceManager -> SourceRepository / SourceRegistry
  -> SourceValidator
  -> worker 子进程 -> QuickJS + bootstrap.js
       <-> 有界 JSON 行协议 <-> Rust 网络 broker

搜索框 -> SourceAdapter -> 插件或已有平台目录搜索
  -> AgentTrackInput -> 现有搜索结果 / 收藏 / 播放队列
  -> 插件 get_song_url -> ResolvedAudioStream
  -> broker 下载到本地缓存 -> 现有 native_player 文件播放
  -> 原有 Media Foundation 解码 / WASAPI 输出

歌词 -> SourceAdapter -> 现有 TTML / YRC / enhanced LRC 解析
  -> ParsedLyrics -> 原歌词缓存、布局、动画和时间同步

封面 -> plugin-art / plugin-cover 内部标识
  -> 原封面异步请求入口 -> broker -> 原 WIC 解码 / Direct2D 绘制
```

* `SourceManager` 是安装、选择、启停、更新、删除、调用的协调层。
* `SourceRegistry` 记录安装 ID、原始来源、版本、启用状态、摘要、活动音源。
* `SourceRepository` 负责有界读取、不可变版本文件、清单原子写入。
* `SourceValidator` 验证格式、声明、大小、安装标识与 SHA-256。静态识别不是
  安全沙箱，也不能证明混淆脚本安全。
* `SourceAdapter` 转换脚本 JSON 与现有播放器 DTO，处理能力缺失及字段校验。
* `runtime.rs` / `bootstrap.js` 提供独立脚本执行层与两种互不混淆的协议。
* `process.rs` 管理进程、期限、通信、并发数和 Windows Job Object。
* `broker.rs` 是脚本及插件媒体的公网请求入口。

UI 保留现有 Direct2D 自绘组件、主题、鼠标事件、页面和播放控件。音源管理
位于设置，没有新增主导航一级入口。第三方曲目的执行路径内部归入已有
Local 原生播放引擎类别，使用 `plugin` 播放 tag；这不表示它们是本地曲库文件。

## 统一能力及调用参数

| 能力 | 输入 | 转换结果 / 降级 |
| --- | --- | --- |
| `search` | `keyword`, `query`, `page`, `limit`，LX 另有 `platform` | `Vec<AgentTrackInput>` |
| `get_song_detail` | `id`, `platform`, `musicInfo`, `song`, `quality` | `AgentTrackInput`；未声明则保留搜索元数据 |
| `get_song_url` | 同上 | `ResolvedAudioStream`；缺失或失败则报可恢复错误，不驱动播放器 |
| `get_lyrics` | 同上 | `Option<ParsedLyrics>`；缺失/失败由原歌词流程继续查找 |
| `get_album` | `id`, `platform` | `Option<PlatformDetail>`；未声明返回空 |
| `get_artist` | `id`, `platform` | `Option<PlatformDetail>`；未声明返回空 |
| `get_cover` | 歌曲参数 | 可选安全封面标识；未声明保留已有封面 |

歌曲结果接受数组或 `songs` / `list` / `data` / `data.list` / `data.songs` /
`result.songs` / `music` 数组。基础字段接受原生 camelCase、snake_case 和常见
LX 名称。艺人可为字符串或含 `name` 的数组；专辑可为字符串或 `album.name`。
时长接受秒数或 `mm:ss` / `hh:mm:ss`。每次搜索最多映射 100 首，空标题或
缺少稳定歌曲 ID 的项目不进入队列。

播放结果接受 HTTP(S) URL 字符串，或 `{url, headers}` 对象，或相应 `data`
封装。插件不能通过播放响应指定本地文件、输出设备或播放器内部参数。音频
缓存完毕后交给原生文件播放 API，沿用原有切歌 generation 校验。

歌词接受字符串或含 `ttml`、`yrc`、`lxlyric`、`lyric`、`lrc`、`tlyric` 的
对象。原始逐字格式直接进入现有解析器；不会先转普通行 LRC。没有返回的
时间戳不能凭空补齐。LX 专属歌词格式若不属于已支持的解析格式，不宣称
完整支持；可用普通同步歌词作降级。

专辑和艺人详情可映射为现有 `PlatformDetail`，包含标题、说明、歌曲和封面。
这些可选能力的适配 API 不等于为每种第三方平台自动生成完整详情导航；
未声明的能力不会伪造数据。

## 两种脚本协议

原生 Auralis 音源必须调用一次 `auralis.register`。能力根据实际导出的
函数识别，函数接收一个 JSON 参数对象，可同步返回或返回 Promise。网络
函数为 `auralis.http(url, options)`，返回 `{statusCode, headers, body}`。

以下为接入自有服务的协议模板，域名与远端响应映射必须由插件作者替换，
不作为已经连通或可播放的音源分发：

```javascript
auralis.register({
  id: 'org.example.catalog',
  name: '自有授权音乐服务',
  version: '1.0.0',
  domains: ['music.example.org'],
  async search({ keyword, page, limit }) {
    const response = await auralis.http(
      'https://music.example.org/search?q=' + encodeURIComponent(keyword)
      + '&page=' + page + '&limit=' + limit
    );
    if (response.statusCode !== 200) throw new Error('目录服务请求失败');
    // 该服务约定 songs 使用 id/name/artistName/albumName/durationSec/artworkUrl。
    return { songs: response.body.songs };
  },
  async get_song_url({ id }) {
    const response = await auralis.http(
      'https://music.example.org/song/' + encodeURIComponent(id) + '/stream'
    );
    if (response.statusCode !== 200) throw new Error('播放地址请求失败');
    return { url: response.body.url };
  },
  async get_lyrics({ id }) {
    const response = await auralis.http(
      'https://music.example.org/song/' + encodeURIComponent(id) + '/lyrics'
    );
    return response.statusCode === 200 ? response.body : null;
  }
});
```

LX 音源继续使用 `lx.on(EVENT_NAMES.request, handler)` 与
`lx.send(EVENT_NAMES.inited, manifest)`。适配层依据具体平台的 actions 将
`musicUrl`、`lyric`、`pic` 及已声明的 `search` / `musicSearch` 转为统一能力，
URL 请求保留 `info.musicInfo` 与 `info.type` 语义。LX 不因能执行 JavaScript
就视为 Node.js 兼容；`require`、`process`、文件 API、第三方模块和未实现
crypto / buffer API 不可用，并返回具体错误。
`lx.version` 表示音源 API 版本 `2.0.0`，不是 Auralis 或 LX 桌面程序版本。
`lx.on` 与 `lx.send` 返回 Promise，允许脚本链式完成初始化；当前只支持
request 监听与 inited 发送，未支持的事件返回明确的 Promise 拒绝错误。

标准 URL-only LX 脚本并不提供搜索。适配层仅在该脚本的平台声明包含
`wy`、`tx`、`kg` 时复用已存在的网易云 / QQ / 酷狗目录搜索，将歌曲标识交给
所选插件解析。这条路径不向插件传递账号 Cookie，也不把目录搜索伪称为
脚本能力。不支持现有目录映射且又未导出搜索时明确报告不可搜索。

## 稳定标识与持久化

歌曲 ID 使用 `plugin:<installation-id>:<base64url-json>`，JSON 包含平台与
必要的稳定 `musicInfo` 字段。字段白名单保留歌曲 ID、艺人、专辑、时长、
LX `_types` / `types` 的质量哈希，以及 `meta.wy/qq/tx/kw/kg/mg` 的平台 ID
映射。临时播放 URL、封面 URL、Cookie、Token、请求头和任意脚本配置不复制
进歌曲 ID；整个 ID 受大小限制。

音源清单与脚本位于现有应用数据目录的 `sources` 子目录。版本脚本按
SHA-256 存储在 `revisions` 中，调用时校验摘要。更新先验证新脚本，成功后
原子切换清单；失败不改旧清单。删除音源不修改收藏、播放列表和队列中的
歌曲；再次播放已删除或禁用音源的曲目会报告不可用。

媒体位于应用本地缓存 `source_media`，与安装清单分离。封面使用含安装 ID
的 `plugin-art` 内部标识，或者以完整歌曲 ID 表示的 `plugin-cover` 延迟查询
标识。在可见封面需要时才发起请求；不会在搜索时逐首预下载。新的封面请求
会检查音源是否仍安装并启用，随后通过 broker 下载，交给原 WIC 路径解码。

选中音源仅覆盖明确的搜索入口，原平台后端不被重写。取消选择后继续使用
原平台搜索。搜索缓存包含安装 ID 与版本摘要；设置中的选择/更新/禁用/删除
会取消进行中的搜索并增加请求序号，防止过期结果覆盖新状态。

## 执行与网络边界

* 所有脚本调用在 worker 子进程执行，UI 通过后台任务等待结果。
* 每次调用使用新的 QuickJS 上下文，不持久化脚本全局变量、计时器或内部
  缓存；安装和启用状态独立持久化。当前没有可信 Rust 插件动态加载。
* 每个隔离 worker 的操作在独立的 `source-js` 线程中执行，为该线程显式
  预留 8 MiB 操作系统栈，QuickJS 使用其中有界的 4 MiB 栈预算。真实混淆
  脚本的嵌套虚拟机调用在原 512 KiB 与诊断用 1 MiB JS 栈下触发过栈溢出；
  不依赖 UI 线程或进程主线程的默认栈大小。JS 堆仍为 32 MiB，脚本期限
  仍为 12 秒；父进程还有独立截止时间与强制结束机制。最多 3 个脚本
  worker；IPC、请求数、响应大小、计时器数均有限制。Windows Job Object
  仍限制单进程、192 MiB 进程内存及 12 秒 CPU 时间，并管理子进程生命周期；
  不把它描述为完整的 Windows 权限沙箱。
* broker 只接受公网 HTTP(S) 标准端口，拒绝内嵌凭据、本机、LAN、链路本地
  与特殊地址。DNS 解析后检查并固定请求地址，禁用系统代理凭据。
* 脚本文本/JSON 请求有短超时及大小上限，脚本请求重定向被明确拒绝。
* 插件音频和封面也必须经过 broker；媒体的每次重定向重新校验、重新
  固定 DNS，跨主机跳转不转发原请求头。最多 6 个媒体下载、5 跳，音频
  上限 256 MiB，封面 8 MiB；音频 90 秒、封面 12 秒为包括 DNS、所有
  重定向及正文读取的同一总时间预算，缓存按大小清理。旧播放代数不会
  覆盖新播放；已发起的下载仍可能占用资源直至结束或达到总超时。
* 本机解析器只返回 198.18/15 fake-IP 时，可经固定公网端点的 TLS DoH
  重新取得公开地址，并继续检查及固定目的 IP；不会允许访问 fake-IP、
  LAN 或放开系统代理。普通脚本请求的父进程期限不表示同步主机网络
  调用可以瞬间中止，实际返回还受当前短网络超时约束。
* 引擎不导出文件系统、原生 FFI、Node 模块或播放器核心对象。安装前的
  风险提示是显式确认第三方代码及网络访问，不是安全背书。
* 安装/更新使用直接 HTTPS 脚本 URL，不接受含查询凭据或 fragment 的地址。
  本地导入要求有效 UTF-8 普通文件且不超过 2 MiB。

## 测试边界

`SourceAdapter::search_with_manager` 和 `resolve_track_with_manager` 接受显式
管理器，以便端到端验证使用临时注册表，不修改用户的真实音源配置。适配器
单元测试覆盖实际 LX 返回形状、嵌套平台元数据、敏感字段排除、原生 DTO、
时长、详情、安全 URL/请求头、逐字 LRC，以及已有平台 ID 的播放路由。

单元测试不证明远端服务持续可用。真实脚本导入、远端搜索、播放 URL、
音频解码、歌词/封面、应用重启和五个平台回归应在测试记录中逐项列出
实际通过、失败或未测，不可用编译成功代替。
