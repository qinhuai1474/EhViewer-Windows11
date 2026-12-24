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

## Windows 版扩展与实现边界

| 功能 | 当前行为 | 代码入口 |
| --- | --- | --- |
| 本地优先阅读 | 通过下载记录定位目录，检查画廊标记或原目录名前缀。支持部分下载，读取或解码失败时回退网络。 | [ehimg.rs](../src-tauri/src/ehimg.rs) · [api.ts](../src/lib/api.ts) |
| 单页快速翻页 | 保留距离当前页最近的最多 60 页。短暂等待时保留旧帧，约 200 毫秒后仍未就绪才切换到加载提示。首次打开和加载失败单独处理。 | [ReaderPage.tsx](../src/pages/viewer/ReaderPage.tsx) |
| 图片地址预解析 | 单画廊最多额外调度一页，传输并发保持 1–10，默认 3。重试重新解析地址，等待传输名额不占用网络超时。 | [queen.rs](../src-tauri/src/download/queen.rs) |
| 续传扫描 | 每次任务启动遍历一次目录，按文件名和扩展名收集已下载页码。同页多个格式只计一次，忽略临时文件和子目录。扫描不解码图片。 | [spider.rs](../src-tauri/src/download/spider.rs) |
| 自定义拆卷 | 从下载根目录下各标签选择带标记的画廊，独立于重命名扫描路径。起始页从 1 递增，每卷单独命名，按八位数字重新编号。 | [SplitGallery.tsx](../src/pages/SplitGallery.tsx) · [split.rs](../src-tauri/src/split.rs) |

分卷与原目录同级，只复制图片，不生成下载记录或画廊标记。「保留原合集」首次默认勾选，选择保存在本机。取消后，程序先检查目录内容并逐页比对副本，再删除原图和标记。删除中断时原目录可能只剩部分文件。

## 下载间隔与网络诊断

- 「下载间隔」默认 5 秒，用于画廊任务之间及失败重新排队后的等待。设为 0 可取消这段等待。单页重试仍按指数退避。
- 网络诊断的 HTTPS 探测访问表站首页。即使返回 HTTP 200，也无法确认里站权限或具体画廊详情是否正常。
- 客户端能识别 HTTP 429、509 和部分验证页。`no gid/token script` 仅表示未匹配到预期脚本，单凭此错误无法判定限流。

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
