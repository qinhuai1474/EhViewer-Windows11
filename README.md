# EhViewer for Windows 11

[![platform](https://img.shields.io/badge/platform-Windows%2011%20x64-blue)](#)
[![Rust](https://img.shields.io/badge/Rust-MSVC-24c8db)](#)
[![Win32](https://img.shields.io/badge/Win32-Direct2D-61dafb)](#)

> Windows 11 上的 E-Hentai 桌面客户端，参考 Ehviewer_CN_SXJ 的交互，自 v0.3.0 起采用 Rust + Win32 + Direct2D 原生实现，无需 WebView2。

## 作者碎碎念（置顶）

- 为什么做这个项目：
  因为节点不干净，进不了里站，被下载缺页搞得强迫症爆发，设置下载超时时间后亦无法解决。遂wish coding出这个项目，选windows11桌面端方便后台下载，然后优化下载超时时间防止卡死（0B/s），再给下载队列加循环，解放双手。就是这样捏。

## Windows 版特色

- **边下边读**　优先读取本地图片，缺页或解码失败时再联网。详情加载失败时也能打开已下载内容。
- **后台下载**　支持托盘常驻、按状态筛选和批量操作。单页和队列分别设置重试次数，连续 5 页失败后跳过本轮。
- **已下载提醒**　橙色边框标出已下载的画廊，仍可再次下载。可在设置中重建或清空索引。
- **画廊阅读**　支持左右翻页和纵向滚动，记住阅读进度、缩放、旋转和镜像。
- **批量整理**　按收藏作者和过滤标签整理文件夹，预览时可按识别结果或命名冲突筛选。
- **合集拆卷**　点选缩略图或输入起始页，各卷单独命名，保存到原目录旁，图片从 `00000001` 重新编号。
- **画廊合并**　按标签和文件夹名筛选画廊，调整顺序后另存为合集。默认保留原文件夹，取消勾选后会在逐页校验通过后永久删除原文件夹。
- **本地阅读**　下载页「本地」标签默认列出已完成目录下的画廊。点击「选择目录」可切换到其他目录，点击画廊直接阅读，不加入下载队列。

> 「保留原合集」默认勾选并记住上次选择。**取消勾选后，拆分校验通过会永久删除原合集。**

## 从 v0.2.5 迁移

Tauri 旧版已归档至 [legacy/tauri-v0.2.5](https://github.com/qinhuai1474/EhViewer-Windows11/tree/legacy/tauri-v0.2.5) 分支，安装包可在[历史 Releases](https://github.com/qinhuai1474/EhViewer-Windows11/releases) 中查找。

首次运行新版前，请退出旧版。新版会复制原有设置和数据库，保留只读快照，沿用原下载目录。未指定目录时使用「图片 → EhViewer」。搜索历史会单独合并去重。之后两个版本的记录各自保存，`--demo` 不参与迁移。

**图片目录共用，请勿同时运行两个版本。** 改名、移动或删除图片会影响旧版。「同时删除已下载文件」会记住上次选择。回退时退出新版，重新打开旧版即可使用原配置和队列。

确认设置和搜索历史迁移成功、无需回退后，可退出两个版本，按需清理旧版 `%LOCALAPPDATA%\com.ehviewer.windows11\EBWebView` 缓存。该目录也包含旧版登录状态和本地历史，请先备份，勿删设置文件、数据库或下载目录。

## 界面预览

| 主页 | 画廊详情 | 阅读器 | 下载 | 设置 |
| --- | --- | --- | --- | --- |
| ![主页](docs/screenshots/home.png) | ![详情](docs/screenshots/detail.png) | ![阅读器](docs/screenshots/reader.png) | ![下载](docs/screenshots/downloads.png) | ![设置](docs/screenshots/settings.png) |

## 开发与构建

需要 Windows 11 x64、Rust MSVC 工具链、Visual Studio C++ 构建工具和 Windows SDK。生成安装包还需 NSIS 3，确保 `makensis.exe` 在 PATH 中。

```powershell
cargo run --locked                 # 开发运行
cargo run --locked -- --demo       # 离线演示，使用独立数据目录
cargo test --release --locked      # 运行测试
./build.ps1                        # 在 release/ 生成 EXE 和 SHA256SUMS.txt
./build.ps1 -Installer             # 同时生成当前用户安装包和两份产物的校验值
./build.ps1 -Offline               # 可选，使用已缓存的依赖构建
```

## 下载与校验

请从 [GitHub Releases](https://github.com/qinhuai1474/EhViewer-Windows11/releases) 下载单文件 EXE 或安装包（`-setup.exe`），并下载同一版本的 `SHA256SUMS.txt`。两种文件均未签名，Windows 可能提示“未知发布者”或“无法识别的应用”。

在下载目录打开 PowerShell，将下方文件名替换为实际下载的文件名后运行。

```powershell
(Get-FileHash -LiteralPath '.\EhViewer-Windows11-x.x.x-x64.exe' -Algorithm SHA256).Hash
```

与同一版本 `SHA256SUMS.txt` 中对应文件名的值逐位核对。**不一致请勿运行。** 校验只能确认文件与清单一致，不能验证发布者身份。

## 备份与恢复

在「设置 → 备份与隐私」选择是否完整备份，再点击「导出数据」。

- **导出偏好**　JSON 仅含常规设置，不含 Cookie、代理、本机路径、收藏作者标签或历史记录。
- **完整备份**　`.ehb` 使用 Windows DPAPI 加密，含登录凭据、代理、收藏作者标签、过滤标签库、下载队列、阅读进度、已下载画廊索引及逐页旋转和镜像。请使用原设备上的原 Windows 账户恢复。
- **导入旧备份**　兼容 v0.2.5 JSON 和旧版 `.ehb`。缺少索引或方向记录时保留本机对应数据。

**完整备份请勿分享。** 图片和搜索历史不在备份内，图片请单独备份。

[功能对照与限制](docs/parity-map.md) · [安全说明](SECURITY.md) · [GPL-3.0](LICENSE)

## 免责声明

本项目仅供学习与个人使用。使用时请遵守适用法律法规及 E-Hentai 服务条款，避免高并发抓取或滥用。如涉及侵权，请及时联系下架。
