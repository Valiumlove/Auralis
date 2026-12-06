# 第三方音源逐源诊断记录（2026-12-06）

## 范围与结论边界

本轮只增加 Debug 诊断并执行真实脚本，不补齐兼容接口、不修改脚本、不放宽网络安全策略。未修改 UI、播放器、歌词解析或平台后端；没有制作安装包、提交或推送。已有插件开发工作区并非干净状态，本文件清单不能当作整个工作区 diff。

六个样本共 21 项计划操作，20 项实际派发，并各执行一次关闭诊断的基线对照；另 1 项因前置搜索没有返回真实歌曲而未派发。20 项的返回/错误/超时分类及错误文本均与基线一致。字符串仅比较类型及长度摘要，不能证明完整 URL 一致，更不能证明可播放。本轮没有下载音频或执行播放器端到端播放测试。

歌曲元数据由现有平台接口真实搜索并经 SourceAdapter 转换，未伪造歌曲 ID。无登录 Cookie 的网易、酷狗查询得到结果，QQ 查询未得到结果；不能推断转换后的字段已经满足所有脚本的全部契约。非常刀的酷我取址使用该脚本自身搜索返回的歌曲。

## 诊断表

每源只有一个主分类：A 宿主缺接口；B 环境不符；C 源自身或远端问题；D 其他。分类描述本轮具体路径，不是对整个源永久可用性的判决。证据文件均在本地 `target/source-diagnostics/`，`runs` 和 `events` 索引从 0 开始；`seq` 为脚本诊断事件序号。

| 音源 | 主分类 | 实际证据 | 同源其他路径及限制 |
| --- | --- | --- | --- |
| 独家音源 v8 | A：宿主缺接口 | 网易与酷狗 `musicUrl` 均抛出 `Unsupported LX API: utils.crypto.md5`，参数概要为字符串、长度 13，未到 HTTP。`exclusive-v8.json` 的 runs[1]/runs[2]、events[43]、seq=44。 | inspect 能返回；初始化中也调用并捕获了 md5 错误，初始化成功不代表可取址。 |
| 墨澜 v2.3.0 | A：宿主缺接口 | 网易路径实际调用 md5（字符串、长度 132）并抛出相同缺接口错误。`molan.json` runs[1]、events[39]、seq=37。 | 同一路径还出现 404、DNS 失败、503，最终 12 秒超时，不能全部归因 md5。酷狗路径返回 197 字节字符串，未验证播放。 |
| 非常刀 v5 | C：源/远端问题 | 网易搜索请求 `api.chksz.top` 返回 404，脚本报“响应解析失败”；网易取址有 404/503，报“所有音源均失败”。`feichangdao.json` runs[2] events[22]；runs[1]。 | 酷我搜索、其真实结果取址和汽水搜索有返回。汽水歌词请求 HTTP 200 后报“无歌词”（runs[6] events[22]/[24]），无法据此确定是确实无歌词还是返回结构处理问题。本轮无动态缺 API 证据。 |
| 全豆要 V4.1 | D：重定向策略差异 | 汽水 VIP 搜索先遇 `api.vsaa.cn` HTTPS 404，HTTP 回退返回 301，宿主按现有策略拒绝：“音源请求发生重定向，已拒绝；请使用直接地址”。`quandouyao.json` runs[2] events[21]/[26]/[27]。 | 同时存在远端 404。网易路径返回 69 字节字符串，未验证播放。汽水 VIP 歌词因搜索失败未派发（runs[3]），不能称为已测失败。 |
| gdstudio v1.0.1 | C：源/远端问题 | `music-api.gdstudio.xyz` 返回 503，脚本报 `Invalid search response`。`gdstudio.json` runs[1] events[34]。 | 初始化完成；本轮取址失败无动态缺 API 证据。 |
| 聚合 API 接口 CF v3 | C：源/远端问题 | 初始化请求 `api.music.lerd.dpdns.org` 返回 429；未完成 inited，达到 12 秒期限。`aggregate-cf.json` runs[0]/runs[1] events[15]。 | 两次控制/诊断执行均未完成初始化，不能声称已进入有效 musicUrl 处理器。未绕过限流或反复重试。 |

动态缺 API 共命中 2 个源、1 个 API 名：`utils.crypto.md5`。独家 5 次 api.throw，墨澜 1 次。墨澜静态代码还涉及 AES、bufToString，但本轮没有动态触发其缺接口错误，不能把它们算作已确认根因。

## 环境探测：实际值与未知项分开

- 记录到的实际环境为 `lx.env = desktop`、`lx.version = 2.0.0`；独家、墨澜、gdstudio、CF 存在读取记录。没有确认 B 类案例。
- 墨澜通过 version 真值选择分支，并非已证实的固定版本阈值；gdstudio 的 env 非 mobile 分支用于控制台分组，不能当作拒绝运行。CF 的版本比较依赖远端更新元数据，没有确认固定期望值。
- 独家存在混淆/虚拟机代码；不能从字段读取日志反推出比较的期望常量。静态出现 require/process 也不证明动态需要 Node.js。
- 诊断能记录经代理的属性读取、has 探测和缺失成员访问，但不能透明捕获所有裸全局标识符（例如 `typeof require`），也不能自动记录任意 JavaScript 严格比较的右侧期望值。未观察到的比较结果明确保留为未知，不伪造“全覆盖”。
- 为遵守冻结函数属性的 Proxy 不变量，函数自身属性返回原值，不保证递归包装这些属性中的函数。facade 身份和 Promise 观察器也可能影响时序或未处理拒绝行为；基线一致仅支持本轮结果，不能证明所有脚本行为都不受观察影响。

## 待确认修复清单

按“已证实命中源数”排序；移除阻塞不等于已证明恢复播放。以下均未实施。

| 优先级 | 建议 | 已证实影响 | 不能承诺的部分 |
| --- | --- | --- | --- |
| P1 | 验证 LX md5 输入输出契约，复用现有 Rust MD5 实现，通过受控 worker API 提供；补字符串/字节与 UTF-8 向量测试。 | 独家 v8、墨澜，2 个源实际调用缺失接口。 | 墨澜仍可能被远端错误阻断；MD5 修好后可能才暴露后续缺口。 |
| P2 | 评估受控的重定向兼容，仅在逐跳域名/IP/端口校验、DNS 固定、次数限制和跨主机去凭证下实现。 | 全豆要汽水 VIP 搜索，1 个源的一条路径。 | 已有 404 不会因此消失；不能直接打开任意重定向或取消 SSRF 防护。 |
| 外部处理 | 由音源提供方修复/更新失效端点，分别处理 404、503、429。 | gdstudio 503 涉及墨澜、非常刀、全豆要、gdstudio 共 4 个样本；CF 初始化遇 429。 | 宿主不能修复远端服务器；不能把“共享服务失败”计为补一个宿主 API 能救活 4 个源。 |
| 后续诊断 | MD5 完成后再沿真实执行路径检查 AES/buffer；检查被吞掉的内层错误与初始化失败能否明确收敛。 | AES/buffer 目前只有静态依赖证据。 | 不提前声称必须补齐，不伪造版本号，不用延长超时掩盖根因。 |

## 本轮诊断实现文件

新增：

- `src/sources/diagnostics.js`：LX/auralis 接口、utils 函数和属性代理，调用参数摘要、返回/抛错、异步结果、环境字段、inited 协议字段及缺失成员记录。
- `src/sources/diagnostics.rs`：Debug CLI、本地有界证据收集、无诊断基线和请求批次执行。
- `tests/source_diagnostics.rs`：诊断回归测试及显式选择执行的真实目录元数据采集。
- 本记录 `docs/source-diagnostics-2026-12-06.md`。

仅增加 Debug 钩子：`src/main.rs`、`src/sources/mod.rs`、`runtime.rs`、`process.rs`、`broker.rs`。所有诊断入口/包含由 `cfg(debug_assertions)` 保护；Release 不包含诊断脚本或 CLI。未补 `bootstrap.js` 中的 md5/AES/buffer，HTTP 请求的重定向拒绝策略不变。

JS 日志限 512 条、每条 2 KiB、总计 256 KiB，父进程另有独立上限。原有独立 worker、Windows Job、内存和执行期限保留。记录 HTTP 域名与实际状态码，不主动保存 Cookie、请求头或完整播放地址。inited 只记录协议白名单字段和附加键名，不复制任意配置值。异常文本及脚本 console 仍可能包含脚本自行输出的敏感内容，因此原始日志仅留在被忽略的 `target/`，不提交、不上传；本文为脱敏摘要。

异常记录保留未改写的错误文本片段，但受每条长度和总量限制，不能承诺无限长错误全文或全部事件均被记录。

## 复现与验证

Debug 命令：

```powershell
cargo build --locked --bin Auralis
target/debug/Auralis.exe --auralis-source-diagnose <source.js> <plan.json> <report.json>
```

每次操作使用新受限 worker，先执行无诊断基线，再执行带诊断请求。真实样本的计划和报告保存在 `target/source-diagnostics/`。测试会发送音源自身网络请求；仅对获准测试的脚本运行，日志保持本地。

| 检查 | 实际结果 |
| --- | --- |
| `cargo build --locked --bin Auralis` | Debug 构建通过。 |
| `cargo test --locked --test source_diagnostics -- --test-threads=1` | 4 通过、0 失败、1 个真实网络 fixture 测试默认忽略。 |
| 显式执行 `prepare_source_diagnostic_fixtures` | 1 通过；获取真实平台目录元数据，不播放。 |
| `cargo test --locked --lib sources:: -- --test-threads=1` | 24 通过、0 失败。 |
| `cargo test --locked --test source_plugins -- --test-threads=1` | 2 通过、0 失败。 |
| `cargo check --release --locked --bin Auralis` | 通过。 |
| `cargo build --release --locked --lib` | 通过；Release rlib 中未发现五项诊断专用标记，包括 CLI、诊断 bootstrap 和事件标记。 |

未宣称全仓测试通过；本轮未重新构建完整 Release 可执行文件或安装包。测试证明诊断可用及本轮观察结果，不能当作六个音源已修复或端到端播放验收通过。

## 原脚本身份校验

运行时未修改样本。完整 SHA256 用于对应原始文件，避免同名不同版本混淆。

| 报告名 | 原脚本 SHA256 |
| --- | --- |
| exclusive-v8.json | `4FAA246E52A78D8E3A26989A05F49BE1CBB83C703FC0BE797E9F1D438CDB27A3` |
| molan.json | `AECCCDDC29EE41CF6A480CD268209204F370D1536ECF6983F474428A71739270` |
| feichangdao.json | `413C140F68F33D929B46E656B1C1072EC7BB37EA889B1928F4E8C9BC8EA5BA71` |
| quandouyao.json | `C5ABD5EF0EE3625438B0D5B58CE6F21FB3AF19D052DCEF7CAF13A87A079C7BCF` |
| gdstudio.json | `843AC1D26E9F5B3C9BE4E86E18BB389FB051296E26E410CFCC91FFBE19E4612B` |
| aggregate-cf.json | `47648623F242FA8BCCC8965D33666AC36147F63B68BD7776BB082E44E1C2D6F8` |
