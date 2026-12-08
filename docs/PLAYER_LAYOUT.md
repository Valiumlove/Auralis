# 播放页布局参数与 CompactRight

播放页由 `PlayerLayout` 提供表现参数。Classic 和 CompactRight 共用原生 Direct2D/DirectWrite 绘制路径及现有播放动作、歌词解析、逐字时间戳和同步机制。CompactRight 增加居中封面元数据、右对齐歌词、底部通栏播放条及专辑封面模糊背景；Classic 保留原有表现。末尾单独区分上一阶段验证证据与本轮待验收内容。

## 加载、默认值和持久化

- `src/player_layout.rs` 定义 `PlayerLayout` 和 `LayoutPreset`。
- `assets/presets/player/classic.json`、`compact_right.json` 通过 `include_str!` 编译进程序，各自使用 `OnceLock` 只解析一次，不在绘制循环内读取文件或解析 JSON。
- 项目已有 `serde`、`serde_json`，本次没有修改依赖。
- 顶层和嵌套对象缺省字段使用 Classic 值；透明度和模糊曲线各自保留自己的默认值。`{}` 等于 Classic，`cover_shape: {}` 也是卡片。类型错误、错误枚举值和非法 JSON 会返回反序列化错误。
- `LayoutPreset::available()` 包含 `Classic`、`CompactRight`。`ReCover` 仍未实现，配置中读到它时使用 Classic；未知配置预设标识也回退 Classic。
- 设置 → 外观与显示 → 播放页布局，可选择 Classic / CompactRight，并显示当前预设的 `description`。`player_layout_preset` 复用现有设置存储；旧配置缺字段时恢复 Classic。
- CompactRight 的 `min_viewport_width` 为 900 个逻辑像素。宽度严格小于 900 时，`for_viewport_width()` / `layout_for_width()` 返回 Classic；恢复到 900 或以上时重新使用 CompactRight。回退只改变当前生效布局，不重写用户保存的预设选择。
- 不提供自定义 JSON 文件导入界面；反序列化是后续预设扩展的基础，并非对任意外部参数有效性和安全性的保证。

## Classic 参数与原值

| 参数 | Classic | 现有消费者 |
| --- | --- | --- |
| `cover_width_ratio` | 0.46 | 放大封面模式左列宽度 |
| `cover_corner_radius` | 16 DIP（沿用缩放与上下限） | 封面与动态封面的圆角 |
| `lyric_x_start_ratio` | 0.46 | 放大模式歌词/队列起始列 |
| `lyric_font_scale` / `lyric_font_weight` | 1 / 700 | DirectWrite 主歌词、背景人声布局 |
| `lyric_align` | left | 默认歌词对齐；原有 RTL/对唱右对齐规则优先 |
| `active_line_anchor` | 0.24 | 歌词弹簧布局、测量后回填、加载圆点锚点 |
| `blur_by_distance.values` | [1.35, 1.85, 3.15, 4.45, 5.65] | 距活动锚点 0、1、2、3、≥4 行的模糊目标；活动/悬停/手动滚动例外沿用 |
| `opacity_by_distance.values` | [0.46, 0.34, 0.26, 0.20, 0.14] | 深色主题非活动行透明度；保留浅色主题可读性和悬停/滚动例外 |
| 两条曲线的 `past_multiplier` | 1 | 已唱行额外系数，中性值不改变原效果 |
| `geometry` | 原函数逐项常量 | 视口缩放、列、封面/元数据/控制区尺寸、歌词字号/行距/边界等；完整值见内嵌 JSON |

Classic 的 `left_enlarged`、`center_axis`、隐藏歌词居中、显示队列、翻译、主题、减弱动态效果和背景模糊设置继续沿用。参数迁移保留原算式、缩放和钳制顺序，不重做已有弹簧动力学。真正更换布局参数时在渲染线程清理歌词位图缓存；重复选择同一布局不重置页面或动画状态。

## CompactRight 参数

CompactRight JSON 只覆盖与 Classic 不同的字段，其他参数仍使用 Classic 默认值。

| 参数 | CompactRight |
| --- | --- |
| `cover_mode` / `cover_shape` | `card` / `{ "kind": "card" }`，圆角卡片 |
| `title_mode` | `below_center`，歌名居中粗体，歌手居中次级色 |
| `controls_mode` | `bottom_bar`，底部通栏扁平播放条，进度条位于其上沿 |
| `lyric_align` | `right` |
| `active_line_anchor` | 0.55；锚点约束 0–10000 DIP，避免受 Classic 的 380 DIP 上限截断 |
| `background_mode` | `cover_blur` |
| `min_viewport_width` | 900 DIP |
| `use_theme_inactive_opacity` | false，深浅主题均按本预设距离曲线计算透明度；Classic 为 true |

`DistanceCurve` 保留旧版 `values` 采样表，并增加可选 `linear: { start, step, min, max }`。没有 `linear` 时使用 Classic 的原离散表；指定 `linear` 时使用 `(start + distance × step).clamp(min, max)`，不把第 4 行以后的距离截断成同一个采样值。

设 `d` 为与当前活动锚点的行距绝对值：

- 模糊：`min(d × 1.2, 6)`；过去行再乘 `1.3`。
- 不透明度：`max(1 − d × 0.18, 0.25)`；过去行再乘 `0.85`。
- 倍率在基础曲线钳制之后应用，因此过去行最大目标模糊为 `7.8`，最低目标不透明度为 `0.2125`。
- 活动歌词、正在唱的附属背景人声、悬停及手动滚动的清晰度例外仍由现有逻辑处理；距离参数不改变行选择或逐字时钟。
- 参数常量为 `COMPACT_RIGHT_ACTIVE_LINE_ANCHOR`、`COMPACT_RIGHT_BLUR_PER_LINE`、`COMPACT_RIGHT_BLUR_MAX`、`COMPACT_RIGHT_OPACITY_PER_LINE`、`COMPACT_RIGHT_OPACITY_MIN`、`COMPACT_RIGHT_PAST_BLUR_MULTIPLIER`、`COMPACT_RIGHT_PAST_OPACITY_MULTIPLIER`；响应阈值为 `COMPACT_RIGHT_MIN_WIDTH`。

底部播放条的尺寸、间距和进度条高度由 `PlayerGeometry` 的 `bottom_bar_*` 字段提供；按钮继续发送原有播放、切歌、随机、循环、音量和进度操作，不另建播放管线。

## CoverBlur 背景

`src/d2d_renderer/player_cover_blur.rs` 提供 CompactRight 的独立背景缓存；Classic 不进入该路径。

- 使用已有原生封面位图，缩小到约 96 px 的小表面，应用 Direct2D 高斯模糊和色彩矩阵后，再按宽高比裁切、放大铺满视口。
- 亮度乘 `0.55`，饱和度乘 `1.15`。歌词区域后方叠加低强度径向柔光。
- 最近 4 张封面使用现有 `IndexLru` 缓存，按规范化封面标识复用，不逐帧重新解码或重建模糊表面。
- 专辑封面改变时进行 400 ms 交叉淡化；暂停期间也请求过渡重绘及最终收尾帧。
- 暗化封面上的前景文字和图标使用浅色，避免应用处于浅色主题时出现黑字落在暗背景上；不改写全局主题设置。
- GPU 表面释放时同步清理这组背景资源；无可用封面时使用播放页回退背景。
- 实现常量包括 `COVER_BLUR_THUMB_SIZE = 96`、`COVER_BLUR_CACHE_CAPACITY = 4`、`COVER_BLUR_SIGMA = 10`、`COVER_BLUR_BRIGHTNESS = 0.55`、`COVER_BLUR_SATURATION = 1.15`、`COVER_BLUR_CROSSFADE = 400 ms`。

## 为后续阶段预留的格式

以下格式可反序列化、序列化并保存在布局对象中，但尚不能仅靠手工改 JSON 启用对应新视觉行为：

- `ReCover` 预设。
- `cover_mode: full_bleed_left`；Classic 与 CompactRight 目前均为卡片。
- `title_mode: overlay_top_left_chip`；`below_left` 与 `below_center` 已分别用于 Classic 与 CompactRight。
- `controls_mode: auto_hide`；`under_cover` 与 `bottom_bar` 已分别用于 Classic 与 CompactRight。
- `background_mode: cover_blur_fade`；CompactRight 当前使用 `cover_blur`。Classic 继续使用原专辑色背景和既有模糊开关。
- `past_line_opacity_transition`、`past_line_blur_transition`: `{ "secs": 0, "delay": 0 }`。0 表示不叠加延迟或新补间，仍使用现有弹簧。非零延迟/时长的效果留待后续阶段。
- `word_glow`: `offset: [0, 0]`、`opacity: 1`、`blur: 1`、`apply_to_unsung: false`，以现有逐字动态发光为基础的中性参数；未唱词发光留待后续阶段。
- `cover_shape`: `{ "kind": "card" }`；也可解析 `{ "kind": "record", "spin_secs": 20, ... }`。Record 参数包括 `spin_when_paused`、`brightness`、`size_vh`、`offset_vh`、`shadow`、`shadow_blur`。本阶段未绘制唱片，也没有添加旋转动画。
- `description`: 设置中预设说明。

## 验证方式

单元测试覆盖内嵌预设与显式默认值一致、顶层/嵌套字段缺省、曲线分开默认、Record 格式、配置磁盘往返、未知预设回退、原锚点/行距/模糊目标逐位比较，以及 JSON 参数改变表现目标但不改变歌词选择。配置测试使用临时目录或现有测试沙箱。

视觉验收使用改动前提交 `6c472e00b4a6db8199893f310806c8417f99b376` 编译并另存的库，和改动后库运行同一原生 Direct2D 捕获框架；固定歌曲位置、封面、歌词、背景时钟和视口，等待现有封面淡入完成后比较解码 RGB 像素。所有捕获产物位于 Git 忽略的 `target/player-layout-audit/`，不携带真实账号和播放列表。最终结果见同目录报告及任务交付说明。

### 上一阶段 Classic 迁移的历史结果（2026-12-07）

以下是 CompactRight 开发前的验收记录，不能当作本轮新增功能已通过测试的证据：

- `cargo build`：通过，没有编译告警。
- `cargo test`（默认并行）：544 passed、0 failed、19 ignored；比改动前增加 10 项通过的测试，原忽略项保留。
- `cargo clippy --all-targets`：通过；与 v0.1.2 的诊断记录按告警代码、消息、文件及次数比较，635 → 635，新增 0。
- 24/24 张原生截图 RGB 逐像素一致，变化像素 0、最大通道差 0，Direct2D EndDraw 错误 0。覆盖深/浅主题 × 两种窗口尺寸 × 歌词/队列/居中/原有紧凑/中心轴/加载圆点。
- 图像结果仅证明这些固定时间、固定动画状态下的原生输出一致；不扩大声称已经人工验收所有实时动画、交互或在线平台。
- 仅在真正更换布局参数时延迟清理渲染器歌词位图缓存，避免未来字重/对齐更改复用旧位图；重复选择 Classic 不重置页面和动画状态。

日志为 `build-final.log`、`test.log`、`clippy-summary.log`、`clippy-comparison.json`；图像证据为 `classic-comparison.json`、`classic-before-after.png` 和 `baseline/`、`current/`，均位于 `target/player-layout-audit/`。

### 本轮 CompactRight 验收状态

本轮新增的单元测试包括距离 0–12 行的曲线和过去行系数逐 bit 对照、900 DIP 阈值及选择保留、不同视口高度下的 0.55 锚点，以及歌词选择不变。新增测试的存在不代表它们已经执行通过。

本轮最终结果：`cargo build` 通过且无编译告警；`cargo test` 默认并行合计 554 passed、0 failed、19 ignored；`cargo clippy --all-targets` 通过，与上阶段按告警代码、消息、文件及次数比较为 635 → 635，新增 0。原有忽略项没有改为通过。

最新库的原生输出中，Classic 24/24 张与原始提交逐像素一致；899 DIP 回退 6/6 张与显式 Classic 逐像素一致；CompactRight 的旧 center_axis 设置开关 6/6 张逐像素一致。三个有效宽度、深浅主题、歌词/队列/加载共 18 个场景的底部控件点击命中通过。同一页面和 renderer 在 1400 → 899 → 900 DIP 来回调整时正确回退和恢复，EndDraw 错误为 0。

背景在 0/200/400 ms 的实际淡化进度分别为 0/0.5/1，暂停时仍持续重绘至完成。连续六张封面访问时缓存未超过四张。正常动效与减弱动效分别拍摄，浅色主题下暗封面背景上的矢量歌词和模糊位图都使用浅色文字；玻璃关闭后的顶部按钮仍跟随自身背景颜色。完整本轮证据在 `target/compact-right-audit/`，实现说明见 `COMPACT_RIGHT.md`。这些固定场景不等于已人工验证所有在线平台和所有实时交互。
