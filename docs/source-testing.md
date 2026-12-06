# 第三方音源系统测试记录

记录日期：2026-12-05 至 2026-12-06。测试对象为当前本地 Windows 原生 Auralis；以下区分自动化、真实网络及桌面观察结果，不代表全部验收项已经通过。测试使用临时音源仓库和媒体缓存，不导出用户 Cookie、Token 或账号配置。

## 自动化与原始代码对照

执行命令（项目根目录）：

```powershell
cargo test --lib --bins --tests --no-fail-fast -- --test-threads=1
cargo test --bin Auralis test_word_lyrics_priority_no_romaji_leak_continuous_breath_and_clock_unlock -- --test-threads=1
cargo test --test source_plugins -- --test-threads=1
```

最终顺序测试日志：`target/source-tests-final.log`。

| 测试目标 | 实际结果 | 说明 |
| --- | --- | --- |
| lib | 388 通过，0 失败，9 忽略 | 包含音源运行时、适配、网络边界和实际 AppUi 播放状态回归测试 |
| Auralis bin | 91 通过，2 失败，4 忽略 | 歌词时钟与背景缓存断言失败，详见下方 |
| source_plugins | 1 通过 | 独立进程、安装许可确认、多音源独立性、持久化、更新失败回退和删除；使用测试脚本，不替代真实音源验证 |
| source_live 默认运行 | 3 忽略 | 必须显式 `--ignored` 才执行真实文件／网络测试；新增真实封面测试已单独执行通过 |

bin 失败项为 `test_word_lyrics_priority_no_romaji_leak_continuous_breath_and_clock_unlock`，当前源码 `src/main.rs:2627`：

```text
unlocked clock must advance cleanly: 0.0000044 -> 0.0018653
```

同一测试单独运行通过（日志 `target/source-clock-regression.log`）。为区分既有问题与插件回归，使用 `git archive HEAD` 导出插件修改前的原始代码至 `target/source-baseline-code/`，共享编译缓存后执行：

```powershell
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) 'target'
cargo test --manifest-path target/source-baseline-code/Cargo.toml --bin Auralis -- --test-threads=1
```

基线同样为 **92 通过、1 失败、4 忽略**，耗时 20.20 秒；相同测试在基线 `src/main.rs:2621` 报错 `unlocked clock must advance cleanly: 0.0000052 -> 0.0146902`。日志为 `target/source-bin-baseline.log`。本次没有修改该时钟断言，也没有将完整测试结果描述为全绿。

最终全测还出现 `test_audit_part3_hardening_cleanup_throttle_height_snap_and_dirty_rects` 在 `src/main.rs:12564` 的 `steady Lyrics frame with cached mesh must NOT rebake aurora` 断言失败。随后同一测试在原始 HEAD 基线和当前代码分别单独运行，均为 1 通过、0 失败（0.42／0.43 秒），日志为 `target/source-aurora-baseline.log` 与 `target/source-aurora-current.log`。尚未在完整基线测试中复现此背景断言失败，不能直接认定为已经证明的既有问题；保留本轮全测失败事实，未修改渲染代码或断言掩盖结果。

独立运行时探针另有 8 项通过，覆盖真实能力声明、歌曲／音质透传、Promise／timer、Node API 不可见、缺失 API 明确报错、请求取消、内存耗尽、无限循环中断和非法 JSON 结果。日志位于 `../AM-Light-audit/runtime-probe/runtime-test-results.txt`。

## 真实第三方音源与原生播放

参考仓库检查版本：`guoyue2010/lxmusic-` 的 `4b6ddafad26fed0b6cbe029a3cc8dcd7fd7e8cd7`；使用 `V260907/非常刀 v5.js` 原始脚本。具体格式和缺失 API 见 [兼容性说明](source-compatibility.md)。

```powershell
cargo test --test source_live lx_live_install_search_resolve_and_persist -- --ignored --nocapture
# AURALIS_TEST_LX_FILE 指向外部检出的原始脚本文件：
cargo test --test source_live lx_real_file_worker_and_persistence -- --ignored --nocapture
```

真实 URL 测试：**1 通过、0 失败，14.10 秒**。生产 SourceManager 从固定版本 HTTPS URL 安装脚本，经受限子进程初始化，实际搜索“欢乐颂 贝多芬”，解析播放地址，经生产网络 broker 下载 **2,987,781 字节**音频。现有 Media Foundation／WASAPI 播放运行两秒后，播放进度为 **1.50 秒**，无解码错误，播放队列保留插件歌曲标识。禁用、新建管理器后状态持久化、重新启用、选为活动源和删除均通过。

真实本地文件测试：**1 通过、0 失败，0.05 秒**。验证原始脚本导入、worker 初始化、禁用后的管理器重建与删除；该项不调用音源网络接口。完整工具输出记录于 `../AM-Light-audit/runtime-probe/source-live-success-record.txt`。

保留实际失败记录，不能把初始化成功等同于全面可用：

- 本机 DNS 曾返回 `198.18.0.0/15` fake-IP，生产 broker 拒绝；增加仍校验并固定公开 IP 的公共 DNS 兼容路径后通过，没有放开特殊地址限制。
- CHKSZ 搜索返回 HTTP 404；gdstudio 部分请求返回 HTTP 403。
- “晴天”的已解析媒体地址返回 HTTP 410；之后其他三首媒体范围请求返回 HTTP 206，并检查到 MP3／FLAC／ISO 媒体头；最终完整播放采用上述成功曲目。
- 非常刀 `qs` 搜索返回歌曲和封面元数据，但 H5 歌词响应触发脚本“无歌词”错误；全豆要 `qsvip` 歌词 HTTPS／HTTP 接口均返回 HTTP 404。**未验证真实歌词及真实逐字时间戳的端到端显示。**
- 需要 `lx.utils.crypto.md5`、`aesEncrypt` 或 `lx.utils.buffer.bufToString` 等未实现 API 的脚本明确失败，不列为兼容；音源未声明的搜索能力不虚报为支持。

## 桌面界面观察

原始版本／当前版本主页及设置页的截图保存在 `target/source-evidence/`：

- `baseline-home.jpg`、`plugin-home.jpg`：主页对照。
- `baseline-settings.jpg`、`plugin-settings-empty.jpg`：设置与音源入口对照。
- `plugin-install-warning.jpg`：安装前安全提示。

已观察本地文件选择器与安装提示的取消操作。通过实际管理器在独立测试配置安装原始脚本后，桌面列表显示真实名称、版本和能力；展开详情、点击测试（初始化及 kw 搜索通过）、禁用、Release 重启后禁用保留、重新启用和选中搜索源均通过。没有修改用户真实账号或歌单。

Release 界面搜索“欢乐颂 贝多芬”返回 33 首真实歌曲，第 4／5 项显示从插件返回并经过生产 broker、WIC 与原绘制路径的封面；截图为 `release-plugin-search-covers.jpg`。其他证据：`plugin-settings-installed.jpg`、`plugin-details.jpg`、`plugin-test-passed.jpg`、`plugin-disabled.jpg`、`release-restart-disabled.jpg`。

首次 Release 界面播放发现 `plugin` backend 状态被 UI 的原生引擎白名单过滤，媒体已下载但播放按钮状态未更新。已补齐四处状态接收／受控引擎判断，并增加实际调用 `AppUi::on_playback_state_changed` 的回归测试。最终 Release 界面已复测：首曲进入 Playing，底栏显示暂停按钮，进度推进；点击暂停正确停止，原生队列保留 33 首歌曲；下一首切到第二首并再次进入 Playing，进度推进。证据为 `release-plugin-playing.jpg`、`release-plugin-paused.jpg`、`release-plugin-next-playing.jpg`。

较早一次切第二首停在暂停状态且未生成第二首缓存；随后用同一音源独立探针解析、缓存前两首均成功（2,987,781／1,800,166 字节），最终 Release 重试成功。未据此认定所有远端歌曲均稳定可用，也没有修改播放器核心来掩盖该次失败。

根据桌面反馈，修正了插件来源误显示为“本地与 NAS”的标签：播放仍复用原有 Local 原生引擎，但底栏与队列按实际安装 ID 显示“第三方音源 · 非常刀”。真实本地曲目保持原标签；音源名称从后台加载的 UI 快照读取，绘制路径不访问磁盘或执行脚本。追加定点测试 `cargo test --locked --lib source_ -- --test-threads=1`：12 通过、0 失败，包含新增来源隔离显示测试，日志 `target/source-ui-label-tests.log`；全测的 388 项计数对应显示标签补丁之前，不能将两个计数直接相加。截图 `release-plugin-source-label.jpg`、`release-plugin-queue-source-label.jpg`。静态截图不能证明全部动画、交互或所有窗口尺寸没有退化。

## 真实封面补验

```powershell
cargo test --locked --test source_live lx_live_search_and_cover -- --ignored --nocapture
```

结果：1 通过、0 失败，4.84 秒。生产管理器从相同固定版本 URL 安装真实脚本，实际调用 qs 搜索“晴天”，取回并适配封面地址，经生产 broker 下载 **236,058 字节 PNG**，校验文件签名。日志为 `target/source-live-cover-test.log`。先前隔离 UI 探针得到相同字节数，保存在 `target/source-evidence/live-source-cover.img`。测试使用独立安装库与缓存，网络测试中的 LOCALAPPDATA 修改通过互斥锁串行且测试后恢复。

## 尚未完成的验收

尚未完成原有五个平台逐一真实账号登录／播放回归、所有真实音源能力组合、多音源完整桌面操作、真实逐字歌词及完整动画比较。单个真实音源搜索、下载、封面和播放通过，不代表所有第三方脚本或其远端服务均可用。

## 最终 Windows Release

```powershell
cargo build --release --locked --bin Auralis
```

构建成功，最终一次耗时 2 分 52 秒，日志 `target/source-release-final.log`。产物 `target/release/Auralis.exe`，11,670,016 字节，SHA-256：

```text
0A58A8942CD50FE449ADCEE5CF1DD29AB5072DA57780A28822531C63984276AC
```

桌面最终复测使用同哈希副本 `target/source-final-preview/Auralis.exe` 与独立 `target/source-ui-profile`，未使用真实用户账号配置。最终构建包含播放状态接收修复和来源标签修复；未生成安装器或推送远端。

## 独家音源 v8 导入修复复测（2026-12-06）

本节记录上述 Release 之后的增量修复及新构建。测试文件为用户提供、未经修改的 `独家音源-v8 (2).js`，64,094 字节，SHA-256：

```text
4FAA246E52A78D8E3A26989A05F49BE1CBB83C703FC0BE797E9F1D438CDB27A3
```

先前仅修正静态格式识别，未解决实际初始化。定位发现其混淆 VM／thunk 调用在原 QuickJS **512 KiB** 栈限制下发生 `Maximum call stack size exceeded`；脚本捕获异常后未发送 `inited`，因此界面最终显示 12 秒初始化超时。受控对照中 1 MiB 栈仍失败，4 MiB 栈成功。正式修复为在 **8 MiB 独立操作系统线程栈**内运行 worker 的 JavaScript 执行段，并设置 **4 MiB QuickJS 栈限制**；原有 **32 MiB JavaScript 堆、12 秒执行期限、Job Object 及网络／IPC 限制保留**。没有延长超时或关闭隔离。

同时修正 LX 事件 API 的 Promise 返回约定与 `lx.version = 2.0.0`。临时诊断追踪及 Promise rejection tracker 已移除，没有为该脚本增加 Node.js 或文件访问能力。

最终源码验证结果：

| 验证 | 结果 | 日志 |
| --- | --- | --- |
| `cargo test --locked --test source_live lx_real_file_worker_and_persistence -- --ignored --nocapture`（环境变量指定上述真实文件） | 1 通过、0 失败，0.17 秒；真实隔离初始化、声明识别、禁用后重建管理器保留状态及删除通过 | `target/source-v8-real-import-fixed.log` |
| `cargo test --locked --lib sources:: -- --test-threads=1` | 22 通过、0 失败，12.29 秒 | `target/source-v8-unit-tests.log` |
| `cargo test --locked --test source_plugins -- --test-threads=1` | 2 通过、0 失败，0.45 秒 | `target/source-v8-integration-tests.log` |
| `cargo build --release --locked --bin Auralis` | 成功，2 分 39 秒 | `target/source-v8-release-build.log` |

新增回归覆盖 Promise 链、API 版本、180 层有界 thunk 嵌套和无界递归隔离；最初使用的任意 700 层嵌套新测试超过 4 MiB 栈预算而失败，随后将正常有界场景校准为 180 层，最终结果如上。上述计数仅为本轮定点测试，不代表全仓测试全部通过。

实际原生桌面流程已在最终源码的 Debug 程序中完成：本地文件选择、安装提示确认、显示“已安装 独家音源 8”、列表显示 LX 兼容且已启用，点击测试后显示“脚本初始化与声明检测通过（8）；此音源无搜索能力，播放地址需用具体歌曲验证”。未切换当前搜索平台。完整原始截图保存在忽略的 `target/source-evidence/v8-import-test-full.png`，包含用户界面个人信息，不应直接公开。

随后关闭 Debug，实际启动上述 SHA-256 对应的 Release 程序，确认进程路径为 `target/release/Auralis.exe` 且响应正常。进入设置后“独家音源”版本 8 及已启用状态仍保留，再次点击“测试”得到相同初始化通过提示。Release 保持打开在音源管理页。实测截图已裁去账号及侧栏个人信息，保存为 `target/source-evidence/v8-import-and-test-fixed.png`；未切换搜索源或改动现有账号。

该脚本声明 `get_song_url`，平台标识包括 `kg`、`kw`、`local`、`mg`、`tx`、`wy`，未声明搜索能力。本轮已验证导入与初始化，**未验证该音源具体歌曲的远端播放地址、实际播放、歌词或封面**；这些平台标识也不代表新增六个播放器后端。

本轮 Release 产物 `target/release/Auralis.exe` 为 **11,673,088 字节**，SHA-256：

```text
AF16338E9EF9A66D44BB6942EB15434C705C974F7ED8810BA9732E987175F7E3
```

未生成安装器、提交或推送远端。
