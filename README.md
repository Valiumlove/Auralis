<div align="center">

<img src="icons/128x128.png" alt="Auralis" width="88" height="88" />

# Auralis

**一个把各家音乐装进同一个界面的 Windows 播放器**

逐字歌词 · 液态玻璃界面 · 八个音源随开随切

<p>
  <a href="https://github.com/Valiumlove/Auralis/releases">
    <img src="https://img.shields.io/github/v/release/Valiumlove/Auralis?style=flat-square&color=FA233B&label=Release" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20x64-0078D4?style=flat-square" alt="Windows 10/11 x64" />
  <img src="https://img.shields.io/badge/Engine-Rust%20%2B%20Direct2D%20%2F%20DComp-18181B?style=flat-square" alt="Rust + Direct2D / DComp" />
  <img src="https://img.shields.io/badge/i18n-%E7%AE%80%E4%BD%93%20%7C%20%E7%B9%81%E9%AB%94%20%7C%20EN%20%7C%20%E6%97%A5%E6%9C%AC%E8%AA%9E%20%7C%20%ED%95%9C%EA%B5%AD%EC%96%B4-6366F1?style=flat-square" alt="5 UI Languages" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-22C55E?style=flat-square" alt="MIT License" />
  </a>
</p>

<p>
  <strong>简体中文</strong> · <a href="README_EN.md">English</a>
</p>

<img src="docs/screenshots/home-light.png" alt="Auralis 浅色模式" width="96%" />

</div>

---

## 这是什么

Auralis 是一个 Windows 桌面音乐播放器。它想解决的问题很简单：歌分散在好几个平台，难道要开好几个客户端？

在 Auralis 里，网易云、QQ 音乐、酷狗、B 站、本地与 NAS、Spotify、Apple Music 共用同一套界面和播放队列，在设置里点一下就能换音源，歌单还能跨平台互相复制。它用 Rust 编写，界面由 Direct2D 直接绘制，没有网页套壳，所以启动快、占用低，高刷新率屏幕上拖动和滚动也跟手。

> [!WARNING]
> 当前版本为 v0.1.2，属于早期版本，功能和稳定性都还在打磨中，可能有 Bug。本项目由个人维护，不承诺更新节奏；使用前请知悉相关风险，账号凭据只保存在你本机。

---

## 界面预览

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/lyrics.png" alt="逐字歌词" width="100%" />
      <br />
      <sub><b>逐字歌词</b> · 唱到哪一行，哪一行亮起，其余虚化退后；繁简双行对照，背景跟着封面取色</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/visualizer.png" alt="音频可视化" width="100%" />
      <br />
      <sub><b>音质鉴真与可视化</b> · 声谱瀑布、FFT 频谱、声场图、示波四格同屏；图里这首还顺手验出是真无损（实测置信度 98%）</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/home.png" alt="主页" width="100%" />
      <br />
      <sub><b>主页</b> · 为你精选、热门歌单、热门专辑分区陈列，底部悬浮着液态玻璃播放条，走到哪一页都跟着</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/settings.png" alt="设置" width="100%" />
      <br />
      <sub><b>设置</b> · 八大音源一排点选，语言、音质、液态玻璃开关和窗口圆角都在这一页</sub>
    </td>
  </tr>
</table>

---

## 功能亮点

**歌词是主角**
- 逐字/逐词同步：支持 YRC、TTML、LRC 格式，唱到哪个字哪个字亮起，带柔光放大和行间平滑滚动
- 流光背景随封面颜色流动；歌词支持偏移微调、沉浸模式、本地歌词导入和翻译切换

**界面自己画**
- 液态玻璃质感：半透明、折射和高光都是实时渲染的，不是贴图
- 深浅三档主题：跟随系统 / 浅色 / 深色，切换时 200ms 平滑过渡；浅色配色用阴影和细边框分层，封面上的文字始终清晰
- 无边框窗口，圆角可调；界面语言五种（简体、繁體、English、日本語、한국어），切换下一帧生效

**声音不将就**
- WASAPI 输出，主要音源走原生解码直出，支持 Hi-Res / 无损
- 五种可视化视图：频谱鉴真、律动圆环、反应堆芯等；帧率可按页面单独设置，待机自动休眠省资源

**歌单不再各过各的**
- 不同平台的歌单可以逐首智能匹配、一键复制到另一个平台
- 听歌记录、最近播放、每日推荐等个人内容随账号同步

**音源不够，自己加**
- 支持导入 LX 兼容的第三方自定义音源（本地文件或 URL）：原生后端拿不到播放链接时，自动替补解析
- 音质按你的设置播放，源不支持该档时按源声明的可用档位播放；源可启停、更新、删除，软件本身不内置任何第三方脚本

---

## 支持的音源

在「设置 → 播放后端与音乐源」里切换：

| 音源 | 说明 |
| :--- | :--- |
| **网易云音乐** | 扫码或 Cookie 登录；每日推荐、私人 FM、心动模式、一起听、听歌排行 |
| **QQ 音乐** | 扫码或 Cookie 登录；每日 30 首、巅峰榜、电台，个人歌单分页同步 |
| **酷狗音乐** | 扫码或 Cookie 登录；推荐、榜单、歌单与搜索 |
| **本地与 NAS** | 本地文件夹、SMB 共享、WebDAV、Subsonic / Navidrome |
| **B 站音频** | 扫码登录；音乐区推荐、观看历史、稍后再看、多 P 合集，仅播放音频 |
| **Spotify** | 推荐、歌单、专辑、艺人页与实时歌词 |
| **Apple Music 原生** | 配合微软商店版 Apple Music 使用，支持无损；内置故障诊断 |
| **外置 SMTC 接管** | 接管其他播放器的系统媒体会话，套用 Auralis 的歌词与可视化 |
| **自定义音源** | 在「设置 → 音乐服务 · 音源管理」导入 LX 兼容的第三方音源脚本，作为原生后端的备用解析；软件不内置任何脚本 |

> 多源上传至 Apple Music 资料库、Spotify 等功能仍在完善中，可能有 Bug 或限流，欢迎反馈。

---

## 下载与安装

前往 [GitHub Releases](https://github.com/Valiumlove/Auralis/releases) 下载最新安装包（如 `Auralis-Setup-v0.1.2-x64.exe`），双击安装即可。

- 静默安装：`Auralis-Setup-v0.1.2-x64.exe --silent [--dir="C:\Path\To\Auralis"]`
- 卸载：Windows「已安装的应用」，或安装目录下的 `Uninstall-Auralis.exe`

**环境要求**：Windows 10 / 11（64 位）；支持 Direct3D 11 的显卡（无硬件加速时自动软件回退）。

---

## 使用前准备

**直接用其他音源**：装好打开就能用，网易云、QQ、酷狗、B 站都不需要额外软件，登录账号即可。

**用 Apple Music 原生音源**，需要先：
1. 在 Microsoft Store 安装官方 Apple Music（Windows 版）并登录有订阅的 Apple ID
2. 在原版客户端里随便播放一首歌，确认能正常出声
3. 回到 Auralis，在设置里选 Apple Music 原生后端

**如果原版 Apple Music 点歌秒切、没声音**（常见于用过某些 iOS 签名工具的电脑）：打开 Auralis「设置 → 播放故障诊断与 DRM 修复」，可以一键检测并修复，不需要管理员权限。

**账号接入方式**（都在设置的对应音源页里）：
- 网易云：扫码登录，或粘贴 Cookie
- QQ 音乐：扫码登录，或粘贴浏览器 Cookie（需含 `uin` 与 `qm_keyst`）
- 酷狗：扫码登录，或粘贴 Cookie

所有凭据和缓存只存放在你本机的用户目录，不会上传，仓库和安装包里也不包含任何个人数据。

---

## 从源码构建

需要 Rust 工具链（MSVC 或 GNU 均可；GNU 需 MinGW-w64 并确保 `windres` 在 PATH 中）。

```powershell
cargo test --locked --release --lib --bin Auralis -- --test-threads=1
cargo build --locked --release --bin Auralis
cargo build --locked --release --manifest-path installer\Cargo.toml --bin Auralis-Setup
```

主程序输出为 `target/release/Auralis.exe`，安装器输出为 `installer/target/release/Auralis-Setup.exe`。

---

## 交流与反馈

- **Telegram 交流群**：[AuralisPlayer](https://t.me/AuralisPlayer)
- **问题反馈 / 功能建议**：[GitHub Issues](https://github.com/Valiumlove/Auralis/issues)

---

## 使用须知

- 本软件仅供个人学习与技术研究，请勿用于商业用途。
- 本软件不内置、不托管、不分发任何音乐内容和第三方音源脚本；你听到的内容来自你自己登录的平台账号，版权归各平台及权利方所有。
- 使用本软件需要你自己的平台账号（包括你已购买的会员权益）；请遵守各平台的服务条款，账号的使用方式与后果由你自行负责。
- 自定义音源脚本由你自行导入，其内容、可用性与合规性由脚本作者和你本人负责，与本软件无关。
- 本页出现的网易云音乐、QQ 音乐、酷狗音乐、哔哩哔哩、Spotify、Apple Music 等名称，均为其各自权利方的商标，仅用于说明本软件的兼容对象，不表示本软件与上述平台有任何隶属、授权或合作关系。
- 如权利方认为本项目涉及侵权，请通过 GitHub Issues 联系我，核实后我会第一时间处理。

## 开源许可

本项目采用 [MIT License](LICENSE)。第三方组件与字体的许可信息见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
