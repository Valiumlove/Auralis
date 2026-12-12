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
> 当前版本为 v0.1.5，属于早期版本，功能和稳定性都还在打磨中，可能有 Bug。本项目由个人维护，不承诺更新节奏；使用前请知悉相关风险，账号凭据只保存在你本机。

---

## 界面预览

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/lyrics.png" alt="逐字歌词" width="100%" />
      <br />
      <sub><b>逐字歌词</b> · 唱到哪一行，哪一行亮起，其余虚化退后；繁简双行对照，背景是这首歌的封面放大模糊后的样子</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/visualizer.png" alt="音频可视化" width="100%" />
      <br />
      <sub><b>音质鉴真与可视化</b> · 声谱瀑布、FFT 频谱、声场图、示波四格同屏；图里这首还顺手验出是真无损（实测置信度 98%）</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/lyrics-fluid.png" alt="律动流体" width="100%" />
      <br />
      <sub><b>律动流体</b> · Fluid 布局的背景由专辑封面映射生成，色彩随旋律流动；这张是亮封面配浅色模式，深色文字一样清楚</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/lyrics-fluid-2.png" alt="律动流体双语歌词" width="100%" />
      <br />
      <sub><b>律动流体 · 双语对照</b> · 英文原词带中文翻译双行并行；换一首歌，背景就换成那首封面的颜色</sub>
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
- 模糊封面背景：全屏页的背景就是这首歌自己的封面，放大、重模糊后铺满整个页面，切歌时淡入淡出，每首歌的背景都不一样
- 律动流体背景（Fluid 布局）：背景由专辑封面映射生成，色彩长在原图的位置上，随旋律起伏流动；每首歌按自己的封面归一化，深色、黑白、单色封面也不会塌成一片黑或一片灰
- 全屏自动隐藏：鼠标闲置时，播放键、进度条、歌曲信息和「···」按钮一起淡出，只剩背景和歌词；「···」菜单里有「常驻显示控件」开关，打开后控件一直留在界面上，重启后保持上次的选择
- 歌词支持偏移微调、沉浸模式、本地歌词导入和翻译切换

**界面自己画**
- 液态玻璃质感：半透明、折射和高光都是实时渲染的，不是贴图
- 深浅三档主题：跟随系统 / 浅色 / 深色，切换时 200ms 平滑过渡；浅色配色用阴影和细边框分层，封面上的文字始终清晰
- 无边框窗口，圆角可调；界面语言五种（简体、繁體、English、日本語、한국어），切换下一帧生效

**声音不将就**
- WASAPI 输出，主要音源走原生解码直出，支持 Hi-Res / 无损
- 五种可视化视图：频谱鉴真、律动圆环、反应堆芯等；帧率可按页面单独设置，待机自动休眠省资源
- 全屏歌词自适应渲染：渲染循环持续测帧时间，跑不动时自动降档，先砍背景和动效，歌词同步和可读性不动；缓存按大小设预算，不按个数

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

前往 [GitHub Releases](https://github.com/Valiumlove/Auralis/releases) 下载最新安装包（如 `Auralis-Setup-v0.1.5-x64.exe`），双击安装即可。

- 静默安装：`Auralis-Setup-v0.1.5-x64.exe --silent [--dir="C:\Path\To\Auralis"]`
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

## 项目声明

本项目基于 MIT 许可证发行，以下声明是对于 MIT 许可证的补充，如有冲突，以以下声明为准。

*词语约定：本声明中的“本项目”指 Auralis 项目；“使用者”指使用本项目的使用者；“官方音乐平台”指本项目接入的包括网易云音乐、QQ 音乐、酷狗音乐、哔哩哔哩等音乐平台的统称；“版权数据”指包括但不限于图像、音频、名字等在内的他人拥有所属版权的数据。*

### 一、数据来源

1.1 本项目各官方平台的在线数据，均通过使用者本人登录的平台账号从平台公开接口拉取（与使用者在官方平台 App 内获取的数据相同），本项目仅对数据进行展示与播放，不对数据的合法性、准确性负责。

1.2 本项目不内置任何第三方音源脚本。使用者自行导入的自定义源所返回的在线链接由源的作者提供：播放某首歌时，本项目仅将歌曲名、艺术家等信息传递给源，源返回链接后本项目即按该链接播放，无法校验其准确性与合法性，导入与使用源的风险由使用者自行承担。

1.3 本项目的本地数据（例如本地与 NAS 音乐、播放列表、听歌记录）来自使用者本地系统或使用者连接的服务，本项目不对这些数据的合法性、准确性负责。

### 二、版权数据

2.1 使用本项目的过程中可能会产生版权数据（包括但不限于下载与缓存的音频）。对于这些版权数据，本项目不拥有它们的所有权。为了避免侵权，使用者务必在 **24 小时内** 清除使用本项目的过程中所下载、缓存的版权数据。

### 三、音乐平台名称

3.1 本项目内出现的官方音乐平台名称，仅用于说明本项目的兼容对象，不表示本项目与上述平台有任何隶属、授权或合作关系，不包含恶意。如果官方音乐平台觉得不妥，可联系本项目更改或移除。

### 四、资源使用

4.1 本项目内使用的部分包括但不限于图标、图片等资源来源于互联网。如果出现侵权可联系本项目移除。

### 五、免责声明

5.1 由于使用本项目产生的包括由于本声明或由于使用或无法使用本项目而引起的任何性质的任何直接、间接、特殊、偶然或结果性损害（包括但不限于因商誉损失、停工、计算机故障或故障引起的损害赔偿，或任何及所有其他商业损害或损失）由使用者负责。

### 六、使用限制

6.1 本项目完全免费，且开源发布于 GitHub 面向全世界人用作对技术的学习交流。本项目不对项目内的技术可能存在违反当地法律法规的行为作保证。

6.2 **禁止在违反当地法律法规的情况下使用本项目。** 对于使用者在明知或不知当地法律法规不允许的情况下使用本项目所造成的任何违法违规行为由使用者承担，本项目不承担由此造成的任何直接、间接、特殊、偶然或结果性责任。

### 七、版权保护

7.1 音乐平台不易，请尊重版权，支持正版。

### 八、非商业性质

8.1 本项目仅用于对技术可行性的探索及研究，不接受任何商业（包括但不限于广告等）合作及捐赠。

### 九、接受声明

9.1 若你使用了本项目，即代表你接受本声明。

若对此有疑问，请通过 GitHub Issues 联系。

## 开源许可

本项目采用 [MIT License](LICENSE)。第三方组件与字体的许可信息见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
