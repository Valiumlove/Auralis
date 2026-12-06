# 音源 P1/P2 修复与真实播放验收（2026-12-06）

## 范围

本记录接续 `source-diagnostics-2026-12-06.md` 的修复前诊断。实施范围为 MD5、受控重定向，以及重跑中实际触发的 utils 缺口。没有修改第三方原脚本，没有修改 UI、播放器核心、歌词引擎或原平台接口。本轮没有提交、推送、制作安装包或覆盖用户正在运行的 Release。原工作区已有大量插件开发改动，不能将整个工作区 diff 全算成本轮修改。

## 契约与实现

核对的 LX desktop 源码版本为 `lyswhut/lx-music-desktop@84b463818107c13933505d937519f3554225f537`，文件 `src/main/modules/userApi/renderer/preload.js`。本地固定副本为 `target/lx-preload-pinned.js`，SHA256 为 `bff900403fcdd2a3ee3886d044a501ef1a109568af725752cf7ee963d83134bc`。

- MD5 契约是 Node `createHash('md5').update(input).digest('hex')`。字符串按 UTF-8，孤立代理项按替换字符；TypedArray/DataView 按原始字节和真实视图偏移处理；返回小写 32 位十六进制。裸 ArrayBuffer、普通数组、数字等不伪装为有效 crypto 输入。复用已有 Rust MD5。9 个独立 Node 预期摘要覆盖空串、ASCII、中文/emoji、孤立代理项、NUL、子视图和多字节 TypedArray，另测类型及 1 MiB 边界。
- 修好 MD5 后，墨澜真实网易请求依次触发 `utils.crypto.aesEncrypt`、`utils.buffer.bufToString` 缺口。中间证据保存在 `target/source-diagnostics/after-p1-p2/molan.json` 与 `molan-after-aes.json`；二者本轮一并补齐。
- AES 对应 LX 的 `createCipheriv` + update/final + Buffer.concat。只实现实际触发的 **aes-128-ecb**，16 字节 key、空/null IV、PKCS#7、返回 Uint8Array，复用现有 AES 实现并验证 5 个 Node 密文向量。其他 AES 模式明确报不支持，不声称兼容所有 crypto。
- bufToString 对应 `Buffer.from(input, 'binary').toString(format)`：支持 hex/base64/base64url/utf8/latin1/binary/ascii/utf16le 及对应别名，测试字符串 binary 编码、无效 UTF-8、TypedArray 元素转换、DataView 空结果、子视图、ArrayBuffer、JSON Buffer 和空输入。没有添加未被触发的 buffer.from、RSA、randomBytes 或完整 Node 环境。
- 输入仍有 1 MiB 限制，原生回调捕获后从全局移除。第三方代码仍在受限 worker/Job 中执行，未获得主程序内部对象、文件系统、process、require 或播放器权限。

## 受控重定向

`reqwest` 继续使用 `Policy::none()`，由 broker 手动处理 301/302/303/307/308。最多跟随 5 跳，第 6 次拒绝；每跳重新检查 URL、声明域名、标准端口和公网 IP，并固定已校验 DNS。

跨源（协议/主机/端口任一变化）移除全部脚本请求头，包括自定义凭证和 Referer，后续跳转不恢复。POST 的 301/302、非 HEAD 的 303 转 GET 并丢弃正文；同源 307/308 保留方法/正文；跨源带正文或非 GET/HEAD 的转发拒绝。DNS、所有跳及响应读取共用 8 秒总期限。安装/更新脚本仍要求 HTTPS 直接地址，不跟随重定向；媒体下载策略未放宽。

4 项确定性测试覆盖 5/6 跳边界、目标地址/权限重新校验、跨源凭证/正文、301/303/307/308 方法语义及共享总期限。真实全豆要请求已经走过 301，落地仍是 404；不会把重定向兼容等同于修复远端接口。

## 用户截图：独家 v8 为什么仍然报错

当前标准 LX 源未提供 search 能力时，宿主用原平台目录搜索，按 `wy → tx → kg` 拼接结果，左下角的酷狗选择不会筛选此混合列表。截图顶端《我记得 / 赵雷》与后面的同名酷狗歌曲不是同一个底层平台条目；歌曲 ID 内保留真实平台。播放栏目前只显示插件名称，确实容易产生误解。

同一真实网易目录条目（ID `1974443814`）的最新无诊断对照和诊断执行均报 `unknow error`，HTTP 为初始化 200、取址 502；MD5 已返回正常摘要，此路径没有再记录到 utils 缺失/抛错。证据为 `target/source-diagnostics/final-p1-p2/exclusive-v8.json` 的 runs[1]。这是本次取址请求的远端失败证据，不证明远端为何返回 502，也不表示整个源或所有歌曲永久不可用。

同源酷狗条目（hash `8CE80CF10A01F37354D63E49C1B60B60`）本次取址返回，且完成下述真实播放。本轮不把 kg 成功泛化为 wy 成功。不自动换平台、不造 URL、不吞掉远端错误，也没有为此擅自修改搜索筛选/平台标签/错误提示等 utils 以外行为。

## 六源修复前后对照

最新二进制执行 `target/source-diagnostics/run_final_p1_p2.py` 完成，进程退出 0 仅表示诊断批次运行完成，不表示所有源通过。原始报告在 `target/source-diagnostics/final-p1-p2/`，脱敏摘要为 `target/source-diagnostics/final-p1-p2-summary.txt`。每源每项操作先无诊断、再带诊断；本次所有实际派发操作的结果类型和错误一致，但不比较完整 URL。原脚本 SHA256 与历史基线相同。

| 源 | 修复前阻塞 | 修复后实际结果 | 当前主分类及验收边界 |
| --- | --- | --- | --- |
| 独家 v8 | 网易/酷狗 musicUrl 均缺 md5 | 网易 HTTP 200→502，仍 `unknow error`；酷狗 200→200，返回 277 字节字符串，并通过原生音频输出与 UI 验收 | C：网易远端 502；仅酷狗本曲目证明可播 |
| 墨澜 v2.3.0 | 网易缺 md5，同时存在远端错误/超时；酷狗曾有字符串返回 | 动态补齐后续 AES、bufToString；网易经 404,200,404,404,200 后 12 秒超时；酷狗 200,404,404,404,200 后返回 197 字节字符串 | D：网易仍超时，最终原因未证明；酷狗仅取址返回，未独立播放验收 |
| 非常刀 v5 | 网易 404/503；酷我有返回；汽水歌词报无歌词 | 网易仍“所有音源均失败”，搜索 404；酷我真实搜索 1 首并返回 222 字节地址；汽水真实搜索 1 首，歌词 HTTP 200 后报无歌词 | C：已证实远端失败；歌词无结果的具体内容原因未知 |
| 全豆要 V4.1 | 汽水 VIP 的 301 被策略拒绝，且已有 404 | 网易本轮 HTTP 200 返回 69 字节地址；汽水 VIP 404→301→404，落地 hop=1；其歌词因无真实搜索结果未派发 | C：重定向阻塞已去除，远端落地仍 404；未称其恢复可用 |
| gdstudio v1.0.1 | HTTP 503，Invalid search response | HTTP 503，仍 Invalid search response | C：远端 503 |
| CF v3 | HTTP 429，未 inited，超时 | 初始化与取址执行仍遇 429、未完成初始化后 12 秒超时 | C：远端限流；没有绕过限流或构造成功 |

本次六源已派发路径没有记录到新的 utils throw/missing/undefined 属性访问；不等于所有歌曲/动作均已覆盖。没有确认 B（环境不符）案例。上述 C/D 描述本轮具体失败路径，不能当作源永久状态。

## 真实播放证据

使用未经修改的独家 v8，SHA256 `4faa246e52a78d8e3a26989a05f49be1cbb83c703fc0be797e9f1d438cdb27a3`，真实酷狗目录《我记得 / 赵雷》，在 target 内独立配置/缓存下测试，不使用真实账号 Cookie。

生产路径为 SourceAdapter → 受控网络 broker/缓存 → 原生 Media Foundation/WASAPI。下载实际 MP3 共 5,279,438 字节；观测 12.01085 秒，播放头推进至 11.54998 秒；当前测试进程 WASAPI session 峰值 0.01026706，共 100 个非零、未静音且路由音量非零样本；无 decoder error、无 meter error，队列身份匹配。日志 `target/source-p1p2-playback-final.log`，结构化证据 `target/source-diagnostics/playback-acceptance.json`。这证明进入真实音频输出通路，不等同于人耳确认物理扬声器；`human_listening_confirmed` 明确为 false。

随后在最新 Debug 副本的原生 UI 中实际点击混合列表第 16 条酷狗结果，显示暂停按钮，进入原版歌词视图，显示封面、同步歌词及 **1:18** 播放进度。该副本与 `target/debug/Auralis.exe` SHA256 相同，使用隔离配置；用户原有 Release 进程未被替换。截图：

![独家 v8 酷狗歌曲真实播放](screenshots/source-v8-kg-playback-2026-12-06.png)

早期两次验收尝试遇到测试夹具路径/重复安装问题；测试夹具修正后通过，播放器核心未修改。首次失败未保留足够底层错误，不能将具体 decoder 根因作确定结论。

## 最终回归

`cargo test --locked --no-fail-fast -- --test-threads=1`：500 通过、2 失败、19 忽略。lib 为 403/0/9，bin 为 91/2/4，diagnostics 为 4/0/1，plugins 为 2/0/0，默认 live/e2e 测试共 5 项忽略。另显式执行上述真实输出验收 1 通过。

两项失败与修复前日志 `target/source-tests-sequential.log` 一致：`test_v0212_am_playlist_pagination_and_fast_search_overhaul` 的 `ui.last_search_typed.is_none()`，以及 `test_word_lyrics_priority_no_romaji_leak_continuous_breath_and_clock_unlock` 的时钟时间断言。最终日志为 `target/source-p1p2-final-regression.log`，退出 101；没有新增失败，但不能声称全套通过。未顺手修改这些无关模块。

`cargo build --locked --bin Auralis` 通过，日志 `target/source-p1p2-final-build.log`。`cargo check --release --locked --bin Auralis` 通过，日志 `target/source-p1p2-release-check.log`。本轮没有重新发布 Release 可执行文件或安装包。诊断模块/入口仍由 `cfg(debug_assertions)` 限定，未改成正式版功能。

## 本轮文件范围与证据保护

- `src/sources/bootstrap.js`、`src/sources/runtime.rs`：utils 契约实现及向量/边界测试。
- `src/sources/broker.rs`：受控重定向及回归测试。
- `tests/source_diagnostics.rs`：将缺接口测试改为专用不存在的占位名，避免继续把已实现 md5 当作缺接口。
- `tests/source_live.rs`：可显式运行的真实播放、隔离 profile 和当前进程 WASAPI 输出验收。
- `Cargo.toml`：仅 Windows dev-dependency 增加音频 endpoint API feature，供测试读取 meter；未新增生产 UI/脚本框架。
- 本报告及 `docs/screenshots/source-v8-kg-playback-2026-12-06.png`。

原始脚本、请求计划/结果和日志都保留在被 Git 忽略的 target 内；不分享完整播放 URL、脚本密钥、请求签名或账号配置。测试观察可能影响脚本时序；每次有关闭诊断的对照，但不能承诺不同时间的远端响应相同。
