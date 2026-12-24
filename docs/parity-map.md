# EhViewer for Windows 11 —— 设置项与功能对位（parity map）

对照 Android 版 Ehviewer_CN_SXJ，记录 Windows 11 客户端的功能与差异。以下为代码实现情况，桌面端到端验收仍在进行。

## 桌面端已实现的设置

| 分组 | 设置 | 桌面实现 | 说明 |
| --- | --- | --- | --- |
| EH | 站点切换 | `site`（E/EX select） | 切换后经 `apply_settings` 更新 HTTP 客户端 Referer/Origin |
| EH | 身份 Cookie | `session_cookies` | Windows DPAPI 加密后写入设置文件。加密失败时保存报错，不写入明文 Cookie |
| EH | uconfig | `config: EhConfig` | 沿用 SXJ 序列化顺序生成 cookie |
| EH | 标签翻译 | `tag_translation_enabled` / `import_tag_translation` | 默认关闭。导入 EhTagDatabase 二进制文件并开启后，列表和详情页按词库翻译 |
| 阅读 | 方向 / 缩放 / 起始位置 | `reading_direction` / `zoom_mode` / `reading_start_position` | 立即生效并持久化 |
| 下载 | 目录 / 线程数 / 原图 | `download_dir` / `download_threads` / `download_always_original` | 线程数 clamp 1–10；目录留空用 `图片/EhViewer` |
| 隐私 | 数据导出与导入 | `export_data` / `import_data` | 默认仅迁移偏好，完整备份需主动勾选。导入规则见[安全说明](../SECURITY.md) |
| 高级 | 网络与缓存 | `proxy_url`、`custom_host`、`doh_url`、`use_builtin_hosts`、`image_cache_size_mb` | 支持代理、自定义 Host、DoH 和内置 IP。磁盘缓存超限时优先淘汰最旧文件 |

## 浏览与下载管理

- 热门页支持手动刷新，搜索历史可逐条删除。阅读器支持缩略图跳转、旋转和进度续读。
- 下载列表默认每页 9 条，支持调整分页、归档已完成项目，以及批量启动、停止、改标签和删除。
- 新下载按 `<下载根目录>/<标签>/<gid>-<标题>` 存放，未指定标签时使用「默认」子目录。
- 「设置 → 画廊重命名」递归扫描指定目录，只处理带 `.ehviewer` 标记且名称符合规则的画廊目录。可配置过滤词，预览后确认改为 `[作者] 标题`。下载中的项目跳过，重名时追加序号。
- 改名成功后，队内项目移出队列，队外项目只改目录名。两者都保留图片。实现见 [naming.rs](../src-tauri/src/download/naming.rs)。

## 仅 Android 相关 —— 适配或省略（及理由）

| SXJ 设置/行为 | 桌面处理 | 理由 |
| --- | --- | --- |
| 屏幕旋转 / 横竖屏锁定 | **省略** | Windows 11 桌面无传感器旋转；窗口由用户自由调整 |
| 保持屏幕常亮 | **省略** | 由 Windows 电源策略控制 |
| 时钟 / 电量 / 页码间隔浮层 | **省略** | 系统任务栏已提供时间/电量；页码沿用阅读器顶部显示 |
| 音量键翻页 | **适配** 为键盘 `PageUp` / `PageDown` / 方向键 | 桌面键盘（阅读器已有键盘翻页） |
| 蜂窝网络下载警告 | **省略** | 桌面一般为有线/Wi-Fi，无需流量提醒 |
| 媒体扫描（相册可见） | **省略** | 桌面端不主动触发 Android 媒体扫描 |
| 图案锁 / 应用锁 | **省略** | 依赖 Windows 账户权限。DPAPI 仅保护设置中的会话 Cookie，下载文件和备份需单独保管 |
| WiFi 传输 / 局域网共享 | **省略** | 桌面版不提供跨设备传输 |
| 其它 Android 偏好（如通知栏进度） | **适配** 为 Tauri 事件 `download-progress` / `download-changed` | 由桌面 UI 订阅刷新 |

## 尚未实现

阅读器暂不支持按时间间隔自动翻页。
