# CompactRight 原生背景实现说明

本说明覆盖 `src/d2d_renderer/player_cover_blur.rs` 中的 CoverBlur 管线。播放页仍使用现有 Direct2D、DirectComposition 和封面解码缓存；没有引入网络请求、图像解码器、UI 框架或依赖。Classic 不进入该背景管线。

## 绘制管线与参数

1. 使用现有 `artwork_canonical_stem()` 取得专辑封面键；优先复用 `hero_cache`，其次复用 `thumb_cache` 中已解码的 GPU 位图。
2. 保持长宽比、居中裁剪后，将封面绘制到 **96 × 96 px**、96 DPI 的 GPU 目标位图。
3. 通过 Direct2D ColorMatrix 实现 Rec.709 饱和度 **×1.15**，随后 RGB 亮度 **×0.55**，保持 alpha 不变。亮度没有借用玻璃效果对比度参数，以免其内部下限把 0.55 截断。
4. 通过独立的 Direct2D GaussianBlur 效果进行高斯模糊，标准差 **10 px**，采用 HARD 边界与 BALANCED 优化。结果烘焙到 96 px 位图。
5. 将烘焙结果按视口长宽比居中裁剪并放大铺满，不拉伸封面。
6. 在歌词区域中心绘制低透明度径向柔光；柔光随专辑色一起过渡。

参数集中在 `COVER_BLUR_THUMB_SIZE`、`COVER_BLUR_SIGMA`、`COVER_BLUR_BRIGHTNESS`、`COVER_BLUR_SATURATION`、`COVER_BLUR_CROSSFADE` 与 `LYRIC_GLOW_ALPHA` 常量中。色彩变换针对封面背景，不修改播放、封面下载、歌词解析或主题 token。

## 四专辑缓存与切换

- 处理后的背景使用独立 `IndexLru` 缓存，容量固定为 **4 张专辑**；访问缓存时更新最近使用顺序。
- 缓存保存 96 px 处理结果，不保存窗口尺寸的背景副本；调整窗口大小和 DPI 时复用原结果。绘制时才计算新的 aspect-fill 裁剪。
- 首次有封面时立即显示；后续专辑变化采用 **400 ms** 线性交叉淡化。旧背景保持不透明，新背景从 0 渐变到 1，因此不会在淡化中间露出底色。
- 淡化尚未结束又切换专辑时，将当前可见混合结果快照为 96 px 位图，并从该结果开始下一次淡化，避免跳回前一端点。
- 新封面尚未下载或解码完成时继续显示最近有效背景；没有可用背景时返回 `false`，由播放页的暗色调色板兜底，不叠加原动态光球。
- 径向柔光颜色使用相同进度插值；切换时递增已有 `mesh_aurora_bake_seq`，使原播放页玻璃背景缓存及时失效。
- 当前背景和过渡起点各持有必要的 COM 引用，故“四张”指可重用专辑缓存容量；淡化过程中允许额外的当前/旧背景或中途快照引用。

## 生命周期与渲染状态

- 缓存、当前/旧位图及专用效果统一存放在 `D2DRenderer::player_cover_blur`。
- `release_lyrics_gpu_surfaces()` 同时重置 CoverBlur 状态，供现有显存回收路径使用；完整 renderer 重建时所有相关设备资源随之释放。
- 每次烘焙后主动解除 GaussianBlur 与 ColorMatrix 的输入绑定，避免效果对象额外固定原始封面。
- 离屏绘制保存并恢复实际活动目标、DPI、变换与脏区域 clip；不得在播放页自己的内容 layer/clip 尚未退出时调用。
- `will_player_cover_blur_change()` 用于帧开始时的脏区域决策；淡化完成时仍请求最后一帧来清除过渡状态。
- `player_cover_blur_is_animating()` 供暂停状态下的重绘调度使用，暂停歌曲不应冻结背景淡化。
- 时间取自既有 `test_sandbox::mesh_bake_now()`，便于测试固定 0/200/400 ms，正式运行仍使用正常时钟。

## 验证入口

模块包含以下纯逻辑单元测试；实际运行结果以本次整体构建、测试记录和原生绘制截图为准：

- 400 ms 淡化进度、完成钳制及时间回退。
- 亮度/饱和度矩阵与 alpha 不变。
- LRU 仅保留最近四张专辑。
- 正方形与纵向封面的 aspect-fill 裁剪无拉伸。

调试构建提供 `player_cover_blur_debug_state() -> (usize, f32, bool)`，分别报告缓存项数、淡化进度与旧背景是否存在。原生验收应覆盖首次封面、A→B 在 0/200/400 ms 的画面、中途再换专辑、第五张封面淘汰、暂停状态下过渡、缩放后复用缓存以及显存释放后重建，并检查 EndDraw 错误。

## 本轮实现文件

- `src/player_layout.rs`、`src/player_layout/geometry.rs`：共享模型、900 DIP 门槛、距离曲线和底栏几何参数。
- `assets/presets/player/classic.json`、`compact_right.json`：内嵌预设；Classic 保留原值。
- `src/lyrics_view.rs`：共享封面/标题/歌词/控制绘制、底栏命中区、响应式回退、局部文字颜色和暂停重绘。
- `src/lyrics.rs`：共用布局参数的动画目标与回归测试，不改歌词解析。
- `src/d2d_renderer.rs`、`src/d2d_renderer/player_cover_blur.rs`：封面背景、缓存及局部歌词位图颜色。
- `src/app_ui.rs`：设置、持久化和同帧有效布局解析；`src/lib.rs` 导出布局模块。
- `docs/PLAYER_LAYOUT.md`、本文：参数、实现和验证说明。

## 实际验收记录

本轮最终 `cargo build` 成功且无编译告警，默认并行 `cargo test` 合计 **554 passed / 0 failed / 19 ignored**。`cargo clippy --all-targets` 成功，既有告警 **635 → 635，新增 0**。没有新增依赖，没有修改版本或发布到远程。

原生 Direct2D 测试以合成封面和测试歌词运行，不读取用户账号；截图不是参考图临摹或网页模拟：

| 检查 | 实测结果 |
| --- | --- |
| Classic 对照原始提交 | 24/24 张 RGB 逐像素一致 |
| 899 DIP 自动回退对照显式 Classic | 6/6 张 RGB 逐像素一致 |
| CompactRight 中旧 center_axis 偏好开/关 | 6/6 张 RGB 逐像素一致，偏好本身保留 |
| 三尺寸 × 深浅 × 歌词/队列/加载 | 18 场景控件命中通过 |
| 同一实例 1400 → 899 → 900 DIP | CompactRight → Classic → CompactRight，EndDraw 错误 0 |
| 0 / 200 / 400 ms | 实际进度 0 / 0.5 / 1；完成时释放过渡起点引用 |
| 暂停状态 | 淡化期间继续重绘，完成后停止 |
| 连续六专辑 | 缓存增长 3 / 4 / 4 / 4，没有超过四张 |

原生验证还发现并修复了本轮接入问题：ColorMatrix 必须传 `MATRIX_5X4`，GaussianBlur 枚举必须传 `ENUM`，原错误类型实测均返回 `0x80070057`；暗封面上的浅色主题模糊歌词缓存必须与矢量字使用相同文字颜色；CompactRight 的全部列内几何统一忽略旧中线布局偏好。Classic 的颜色、几何与绘制结果保持原样。

证据目录：`target/compact-right-audit/`。包含 `build.log`、`test.log`、`clippy.jsonl`、`clippy-comparison.json`、`pixel-comparison.json`、`effect-property-probe.txt`、`compact-right-preview.png`，以及 `current/` 中的 `action-report.json`、`cover-timeline.json`、`cover-lru.json`、`responsive-resize.json`。正常动画和减弱动态效果分别拍摄；固定场景结果不扩大声称为所有平台、所有实时交互已人工验收。
