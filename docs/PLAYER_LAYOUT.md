# 播放页布局参数

播放页由 `PlayerLayout` 提供表现参数。Classic、ReCover 与 Fluid 共用原生 Direct2D/DirectWrite 绘制路径及现有播放动作、歌词解析、逐字时间戳和同步机制。ReCover 使用贴边封面、渐隐背景和自动隐藏控件；Fluid 使用左侧封面与右侧歌词，窄窗口回退到 Classic；Classic 保留原有布局。

## 加载、默认值和持久化

- `src/player_layout.rs` 定义 `PlayerLayout` 和 `LayoutPreset`。Classic、ReCover 与 Fluid 预设 JSON 通过 `include_str!` 编译进程序，并只解析一次。
- 项目已有 `serde`、`serde_json`；播放页参数字段缺省时使用 Classic 值。
- 设置 → 外观与显示 → 播放页布局，可选择 Classic / ReCover / Fluid。预设选择复用现有设置存储；旧配置字段缺失时使用 Classic。
- 旧版 `compact_right` 布局标识通过 serde alias 兼容到 Fluid，并在加载时写回为 `fluid`。

## 共享参数

| 参数 | Classic | ReCover | Fluid |
| --- | --- | --- | --- |
| 封面 | 圆角卡片 | 左侧全高封面并渐隐 | 左侧定位圆角方形 |
| 标题 | 封面下方左对齐 | 封面左上标签 | 封面下方左对齐 |
| 控件 | 封面下方 | 鼠标闲置后自动隐藏 | 鼠标闲置约 2.5 秒后自动隐藏 |
| 歌词列 | 原版双栏位置 | 使用 ReCover 参数位置与行距 | 窗口宽度 53% 至 92%，文字与底衬位于列内 |
| 背景 | 原专辑色背景与现有模糊开关 | 封面背景与主题适配渐隐 | 当前封面生成的律动流体，暂停时冻结 |

歌词行的距离模糊、逐字高亮和播放器同步均由现有共享实现处理。ReCover 与 Fluid 参数见各自的 `assets/presets/player/*.json` 文件及 `src/player_layout.rs`。

Fluid 左侧整组顶部由 `cover_y_ratio = 0.11` 定位，相对原位置下移窗口高度的 5%；实际整组边界限制在上下至少 3% 的留白内。背景模式与颜色参数可通过外部 JSON 在重启后调整，无需重新编译，见 [Fluid 背景参数](fluid-background.md)。
