# 播放页布局参数

播放页由 `PlayerLayout` 提供表现参数。Classic 与 ReCover 共用原生 Direct2D/DirectWrite 绘制路径及现有播放动作、歌词解析、逐字时间戳和同步机制。ReCover 使用贴边封面、渐隐背景和自动隐藏控件；Classic 保留原有布局。

## 加载、默认值和持久化

- `src/player_layout.rs` 定义 `PlayerLayout` 和 `LayoutPreset`。Classic 与 ReCover 预设 JSON 通过 `include_str!` 编译进程序，并只解析一次。
- 项目已有 `serde`、`serde_json`；播放页参数字段缺省时使用 Classic 值。
- 设置 → 外观与显示 → 播放页布局，可选择 Classic / ReCover。预设选择复用现有设置存储；旧配置字段缺失时使用 Classic。
- 已保存的旧布局标识在设置加载时静默迁移为 Classic，并写回配置文件。

## 共享参数

| 参数 | Classic | ReCover |
| --- | --- | --- |
| 封面 | 圆角卡片 | 左侧全高封面并渐隐 |
| 标题 | 封面下方左对齐 | 封面左上标签 |
| 控件 | 封面下方 | 鼠标闲置后自动隐藏 |
| 歌词列 | 原版双栏位置 | 使用 ReCover 参数位置与行距 |
| 背景 | 原专辑色背景与现有模糊开关 | 封面背景与主题适配渐隐 |

歌词行的距离模糊、过去行过渡、逐字高亮和播放器同步均由现有共享实现处理。ReCover 参数与渲染约束见 `assets/presets/player/recover.json` 及 `src/player_layout.rs`。
