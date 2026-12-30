# EhViewer for Windows 11

[![platform](https://img.shields.io/badge/platform-Windows%2011%20x64-blue)](#)
[![Tauri](https://img.shields.io/badge/Tauri-v2-24c8db)](#)
[![React](https://img.shields.io/badge/React-19-61dafb)](#)

> Windows 11 上的 E-Hentai 桌面客户端，参考 Ehviewer_CN_SXJ 的交互，以 Tauri、Rust 和 React 独立实现。

## 作者碎碎念（置顶）

- 为什么做这个项目：
  因为节点不干净，进不了里站，被下载缺页搞得强迫症爆发，设置下载超时时间后亦无法解决。遂wish coding出这个项目，选windows11桌面端方便后台下载，然后优化下载超时时间防止卡死（0B/s），再给下载队列加循环，解放双手。就是这样捏。

- 尝试摆脱Tauri + WebView2依赖中

## Windows 版特色

- **边下边读**　优先读取下载记录对应的本地图片，缺页或解码失败时再联网。快速翻页时保留上一帧，纵向滚动可按全书页码跳转。
- **后台下载**　支持托盘常驻、按状态筛选和批量操作。单页和队列可分别设置重试次数，连续 5 页重试耗尽后跳过本轮。续传只补缺页，已完成任务也可「校验补缺」。
- **已下载提醒**　按画廊编号显示「已下载」，仍可再次下载。可在设置中重建或清空索引。
- **日文标题**　在详情页勾选「显示日文标题」，主页和热门页也会优先显示日文标题，重启后保留。
- **高级筛选**　按分类、评分、页数和种子状态筛选，翻页保留条件，重置时保留关键词。
- **批量整理**　按标签归档，按作者识别结果或命名冲突筛选预览，点击整行取消或恢复选择。开启「整体扫描重命名」可重新整理已改名和队列外的画廊。改名移出队列后，阅读器不再自动查找本地图片。
- **合集拆卷**　在「设置 → 画廊重命名、拆分与合并 → 拆分」中点选缩略图或输入起始页。各卷单独命名，保存到原目录旁，图片从 `00000001` 重新编号。
- **画廊合并**　在「拆分」旁点击「合并」，选择同一标签下的画廊或分卷，调整顺序后另存为合集，保留原文件夹。

> 「保留原合集」默认勾选并记住上次选择。**取消勾选后，拆分校验通过会永久删除原合集。**

## 界面预览

| 主页 | 详情 + 侧栏 | 阅读器 | 下载 | 设置 |
| --- | --- | --- | --- | --- |
| ![主页](docs/screenshots/home.png) | ![详情](docs/screenshots/detail.png) | ![阅读器](docs/screenshots/reader.png) | ![下载](docs/screenshots/downloads.png) | ![设置](docs/screenshots/settings.png) |

## 开发与构建

需要 Windows 11 x64、WebView2、Node.js 22.6+、pnpm 和 Rust MSVC 工具链。

```bash
pnpm install
pnpm tauri dev       # 开发运行
pnpm build:release   # 生成 EXE、NSIS 安装包和 SHA256SUMS.txt
pnpm build:release -Variant local   # 可选，输出到 release/local，保留主目录产物
```

## 下载与校验

请从 [GitHub Releases](https://github.com/qinhuai1474/EhViewer-Windows11/releases) 下载。当前 EXE 和安装包均未签名，Windows 可能提示“未知发布者”或“无法识别的应用”。

在下载目录打开 PowerShell，将下方文件名替换为实际下载的文件名后运行。

```powershell
(Get-FileHash -LiteralPath '.\EhViewer-Windows11-x.x.x-x64.exe' -Algorithm SHA256).Hash
```

与同一版本 `SHA256SUMS.txt` 中对应文件名的值逐位核对。**不一致请勿运行。** 校验只能确认文件与清单一致，不能验证发布者身份。

**完整备份含明文凭据，请勿分享。** 仅迁移偏好时请使用默认导出选项。

[功能对照与限制](docs/parity-map.md) · [安全说明](SECURITY.md) · [GPL-3.0](LICENSE)

## 免责声明

本项目仅供学习与个人使用。使用时请遵守适用法律法规及 E-Hentai 服务条款，避免高并发抓取或滥用。如涉及侵权，请及时联系下架。
