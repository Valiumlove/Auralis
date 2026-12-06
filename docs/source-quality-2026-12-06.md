# 自定义音源音质声明、派发与显示（2026-12-06）

## 实施内容

1. 沿用原有安装/更新时执行脚本真实 `inited` 的流程，将各平台原始 `qualitys` 保存到 `SourceMetadata.platforms`，随注册表持久化。通过真实 worker 测试验证安装、关闭并重建管理器、更新源后再重启均保留声明；没有新增另一套配置。
2. 生产播放路径读取设置页现有通用“音频质量”选项，映射为 LX 档位。每次播放使用同一份档位快照完成取址与缓存，下一首或重新播放时采用新设置，不强制打断正在播放的歌曲。
3. `SourceManager::call(GetSongUrl)` 按歌曲实际所属平台的声明选择音质：所选档位存在则保持；不存在则使用该平台声明的最高已知档。等级顺序固定 `128k < 320k < flac < flac24bit`，不依赖声明数组的顺序，也不借用其他平台的上限。通过 LX worker 实际收到的 `info.type` 与 `info.quality` 断言验证。
4. 源列表每行新增各可播放平台的最高声明音质，例如“酷狗 最高 无损”“QQ音乐 最高 Hi-Res 无损”。沿用 Direct2D 原有字体、主题和卡片/按钮，增加必要的文字行高和换行空间。搜索专属平台不冒充可播放平台；空声明或仅有未知档位明确显示“音质未声明”。
5. 音频缓存键新增实际选择的声明档位，避免同源同曲切换到无损后复用此前 128k 缓存。未改解码、播放器、歌词解析或其他平台后端。

## 当前设置映射与边界

| 现有通用音频质量设置 | 请求档位 |
| --- | --- |
| 高质量 AAC | `320k` |
| 无损 | `flac` |
| Hi-Res | `flac24bit` |

通用设置目前只有上述三档，本轮不增设第四个控件；`128k` 通过源声明最高档回退或显式音源接口选择。例如源仅声明 `128k`，请求 Hi-Res 也会传 `128k`。若请求档位未声明，按本次要求使用其最高支持档，而非数组首项。网易/QQ原平台各自的独立音质设置不被改写。

对历史上未声明任何可识别 `qualitys` 的脚本，保留请求档位继续交给脚本处理，避免仅因旧格式就使其失效；不会把这类源标成已支持无损。不实现未知音质名称的推测映射，也不承诺远端一定兑现声明；列表标的是声明上限，实际文件仍可能取决于具体歌曲和服务器。

## 验证

- Debug `cargo build --locked --bin Auralis` 通过（`target/source-quality-build.log`）。
- 源模块单元测试 37 通过，0 失败（`target/source-quality-unit-tests.log`）。
- 管理器/真实受限 worker 集成测试 3 通过，0 失败（`target/source-quality-worker-tests.log`）。新测试覆盖四档、平台独立、乱序声明、无128档、未知/空声明、非取址动作不改参、更新与重启持久化。使用确定性测试脚本校验协议，不将其冒充真实音源可用性验证。
- 原生管理页测试 10 通过，0 失败（`target/source-quality-ui-tests.log`），其中新增文字/窄宽布局两项。
- 全套串行回归：507 通过，2 失败，19 忽略；新增7项通过，无新增失败。两项失败仍为原基线 `test_v0212_am_playlist_pagination_and_fast_search_overhaul` 的 search typed 断言、`test_word_lyrics_priority_no_romaji_leak_continuous_breath_and_clock_unlock` 的时钟断言。全套退出101，不能称全套通过（`target/source-quality-regression.log`）。
- `cargo check --release --locked --bin Auralis` 通过（`target/source-quality-release-check.log`）。未制作安装包或发布。

### 原脚本真实取址和播放

显式运行 `lx_repaired_source_real_native_output`，使用未经修改的独家 v8（SHA256 `4faa246e52a78d8e3a26989a05f49be1cbb83c703fc0be797e9f1d438cdb27a3`）、真实酷狗目录《我记得 / 赵雷》、独立 target 测试配置，不使用用户 Cookie。

请求 `flac`；保存的平台声明为 `[128k,320k,flac,flac24bit]`，选择结果仍为 `flac`。下载文件 35,754,766 字节，校验文件头为 `fLaC`，读取 STREAMINFO 确认为双声道、16-bit、44,100Hz。复用原生播放管线，观测6.0899秒，播放头推进5.60998秒，本测试进程WASAPI峰值0.0107528，43个非零且未静音路由样本，无解码错误、无meter错误，队列身份匹配。显式测试1通过。未作人耳物理扬声器确认。

记录：`target/source-quality-live-playback.log`、`target/source-diagnostics/playback-quality-flac-acceptance.json`。原先128k验收JSON未覆盖。这里证明本次 FLAC 实际下载和输出；未把它泛化为其他歌曲或所有档位均可用。

### UI 实际检查

在与最新Debug二进制内容一致的独立测试副本中检查设置页，使用隔离配置中的真实已安装音源声明绘制；不更改用户账号和个人配置。源列表清楚显示各平台最高音质，按钮位于摘要下方；从常规窗口拖至最小窗口宽度，未见音质文字/按钮重叠。更极端宽度由纯布局测试覆盖，未声称超出应用最小宽度的真实窗口也已操作。

![常规设置页](screenshots/source-quality-settings-2026-12-06.png)

![最小窗口宽度](screenshots/source-quality-settings-min-width-2026-12-06.png)

## 本轮文件

- 新增 `src/sources/quality.rs`：共享档位、最高档选择、通用设置映射和测试。
- `src/sources/mod.rs`：导出共享档位。
- `src/sources/repository.rs`：LX 取址派发统一应用平台声明策略。
- `src/sources/adapter.rs`：显式音质取址/缓存入口及质量隔离缓存键。
- `src/app_ui.rs`：读取通用音质设置快照，传入现有第三方播放路径。
- `src/app_ui/source_management.rs`：每平台最高音质显示及必要动态行高。
- `tests/source_plugins.rs`：跨进程协议和声明持久化测试。
- `tests/source_live.rs`：可选 `AURALIS_TEST_QUALITY`，按档位隔离真实播放报告并校验实际管线。
- 本文及两张截图。

没有修改README、版权、许可证、音乐后端或沙箱权限。原工作区包含此前未提交的插件实现，本清单仅描述本轮增量。没有提交、推送或发布；原始网络日志/媒体/脚本继续留在Git忽略的target中。
