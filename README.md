# EhViewer for Windows 11

[![platform](https://img.shields.io/badge/platform-Windows%2011%20x64-blue)](#)
[![Tauri](https://img.shields.io/badge/Tauri-v2-24c8db)](#)
[![React](https://img.shields.io/badge/React-19-61dafb)](#)

> 基于 Tauri v2、Rust、React 和 TypeScript 实现的 E-Hentai Windows 11 桌面客户端。以 Ehviewer_CN_SXJ 的 Android 行为为参考，保留核心功能并适配桌面交互。

## 作者碎碎念（置顶）

- 为什么做这个项目：
  因为节点不干净，进不了里站，被下载缺页搞得强迫症爆发，设置下载超时时间后亦无法解决。遂chat coding出这个项目，选windows11桌面端方便后台下载，然后优化下载超时时间防止卡死（0B/s），再给下载队列加循环，解放双手。就是这样捏。

## 界面预览

| 主页 | 详情 + 侧栏 | 阅读器 | 下载 | 设置 |
| --- | --- | --- | --- | --- |
| ![主页](docs/screenshots/home.png) | ![详情](docs/screenshots/detail.png) | ![阅读器](docs/screenshots/reader.png) | ![下载](docs/screenshots/downloads.png) | ![设置](docs/screenshots/settings.png) |

## 功能

- **浏览与阅读**：主页、热门、搜索、分类、详情、缩略图预览和在线阅读器；支持搜索记录单项删除与热门页刷新。
- **标签翻译**：在设置中导入 EhTagDatabase 二进制文件并开启翻译，列表和详情页会显示匹配到的译名。
- **阅读器**：横向或纵向阅读、缩放、快捷键、全屏、进度续读、预加载、缩略图跳转和页面旋转。
- **后台下载**：并发下载、断点续传、超时/509 重试、手动暂停后重启保持暂停、等待中和未完成的运行任务重启还原和实时进度。
- **下载管理**：可配置分页（默认 9 条）、按标签分目录、已完成归档、批量操作，以及队内/队外 `[作者] 标题` 目录重命名。
- **网络适配**：系统 DNS、DoH、内置 IP、代理、自定义 Host、镜像白名单和网络诊断。
- **桌面集成**：单实例、托盘常驻、Windows DPAPI Cookie 加密和设置持久化。

## 整理下载与迁移设置

- 在「设置 → 画廊重命名」中选择扫描目录，先核对预览，再确认改名。成功改名的队内项目会移出队列，队外项目只改目录名。两种操作都保留图片。
- 只迁移偏好时，保持默认导出选项即可。导入后会保留目标设备的登录信息、网络配置中的私密字段、本地路径、下载记录和阅读进度。
- **完整备份含明文凭据，请勿分享。** 完整恢复前请先暂停所有下载，核对预览中的新旧记录数量。确认后，备份中的下载列表会替换现有记录，即使列表为空。备份不包含图片文件。旧版备份也应按完整备份处理，详见 [安全说明](SECURITY.md)。

## 快速开始

环境要求：Windows 11（含 WebView2）、Node.js ≥ 22、pnpm、Rust MSVC 工具链。

```bash
pnpm install
pnpm tauri dev
```

## 测试与打包

```bash
# 续读与站点测试（Node.js 22.6+）
node --experimental-strip-types --test tests/session.test.mjs

# 后端单元测试（串行）
cd src-tauri
cargo test --lib -- --test-threads=1
cd ..

# TypeScript 检查与前端构建
pnpm build

# 构建 NSIS 安装包并检查主程序中的本地路径
pnpm build:release
```

安装包输出到 `src-tauri/target/release/bundle/nsis/`。可在 `src-tauri` 下执行 `cargo test`，同时运行并行单元测试和本地模拟服务器集成测试。

## 网络说明

可在设置中运行网络诊断，查看解析结果和连接情况。客户端支持系统 DNS、DoH、内置 IP、代理、自定义 Host 和镜像白名单。分享诊断结果前请移除私人地址及凭据。

## 开发状态

Phase 0–6 功能主体已完成，目前处于发布验收阶段。安全导出、Cookie 加密失败关闭和隐私化 release 构建已接入；剩余工作集中在真实站点端到端测试、最新安装包验收、代码签名和 UI 细节收尾。

## 文档与许可

- 功能对位说明：[`docs/parity-map.md`](docs/parity-map.md)
- 安全说明：[`SECURITY.md`](SECURITY.md)
- License：[GPL-3.0](LICENSE)

本项目仅以 Ehviewer_CN_SXJ 的行为为参考进行桌面重实现，未移植其源码。

## 免责声明

本项目仅供学习与个人使用。使用时请遵守适用法律法规及 E-Hentai 服务条款，避免高并发抓取或滥用。如涉及侵权，请及时联系下架。
