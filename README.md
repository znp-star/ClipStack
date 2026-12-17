# ClipStack

Windows 11 本地剪贴板管理器，以系统 **Win+V** 为参照，补齐了常用剪贴板历史的搜索、过滤、置顶、编辑、预览、托盘、设置与自动更新。

1.0.0 起桌面端已重写为 **Rust + Tauri 2 + React + TypeScript + Vite + Tailwind CSS 4**。旧的 .NET 9 / WPF 0.4.x 冻结保留在仓库中，用于回退和对照，不再新增功能。所有内容只保存在本机，不上传。

## 功能

- Win+V 式面板：全局快捷键唤出、实时搜索、分类过滤计数、`↑` / `↓` / `PageUp` / `PageDown` 选择，`Enter` 粘贴、`Esc` 关闭。
- 粘贴时自动隐藏面板、还原原窗口并回填输入框；终端类窗口回退 `Shift+Insert`。
- 自动记录文本、富文本、图片与复制到剪贴板的文件；图片转 PNG 并生成缩略图。
- 文件或图片条目悬停 / 选中时显示预览浮层：图片展开成大图，长文本展开全文。
- 置顶与折叠、编辑（改写文本内容）、删除；敏感内容只保存在内存中，从不写入磁盘。
- 过滤条：全部 / 文本 / 链接 / 图片 / 文件 / 敏感；`Ctrl+Tab` 循环切换。
- 原生 Windows 托盘菜单：打开面板、暂停监听、主题切换、清空历史、设置、检查更新、退出。
- 面板内设置页：保留天数（1–30）、敏感内容内存保留分钟（1–60）、开机自启、三态主题（跟随系统 / 浅色 / 深色）、悬停预览浮层开关、9 个快捷键录制与冲突校验（支持恢复默认）。
- 自动更新：启动 15 秒后静默检查更新（只更新托盘提示），托盘可手动检查并在面板内显示下载进度；更新包使用 minisign 签名校验。
- 无边框透明窗口 + DWM Mica 材质、圆角、窗口阴影与 DPI 适配；位置尺寸按显示器记忆。
- 开机自启（`HKCU\...\Run`，以 `--silent` 启动）、单实例与激活已有窗口、日志按天保留。
- SQLite（WAL）持久化：启动、每小时、退出前自动清理过期项，置顶条目不受保留期清理影响；同一内容重复复制只更新使用时间与次数，不产生重复条目。

## 系统要求

- Windows 11 x64；WebView2 Runtime（Windows 11 自带）。
- 运行预编译安装包不需要 .NET 或 Node。
- 源码构建：Rust stable（`rust/rust-toolchain.toml`）、MSVC Build Tools（C++ 桌面工作负载）、Node.js 24+、pnpm 10+。

## 开发与测试

```powershell
cd rust
pnpm install
pnpm tauri dev
```

- 前端：`pnpm typecheck`、`pnpm test`（Vitest + Testing Library）、`pnpm build`。
- Rust：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`。
- 真实剪贴板往返测试默认忽略（会改写共享剪贴板，请在干净桌面 / CI 运行；测试共享同一个系统剪贴板，需加 `--test-threads=1` 串行）：
  `cargo test -p clipstack-core --test clipboard_roundtrip -- --ignored --test-threads=1`。
- 开发模式 `CLIPSTACK_DEV=1` 会跳过开机自启和单实例检查；`CLIPSTACK_DATA_DIR` 可指定临时数据目录，避免影响日常数据。

## 打包与发布

```powershell
# 需要 CHANGELOG.md 中存在对应版本的 `## <version>` 段落
pwsh ./rust/scripts/pack.ps1 -Version 1.0.0
```

- 签名密钥：用 `pnpm tauri signer generate -w "$env:USERPROFILE\.tauri\clipstack-updater.key"` 生成；**公钥**必须与 `rust/src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey` 一致。`pack.ps1` 会读取 `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PATH`，或回退到本机 `%USERPROFILE%\.tauri\clipstack-updater.key`。
- 产物在 `rust/artifacts/releases/`：`ClipStack_<version>_x64-setup.exe`、对应 `.sig`、`ClipStack-win-Portable.zip`、`latest.json` 与 `release-notes-<version>.md`。
- 安装目录为 `%LOCALAPPDATA%\Programs\ClipStack`（Rust 版自定义 NSIS 模板，避免覆盖旧 Velopack 的 `%LOCALAPPDATA%\ClipStack`）。
- CI：`.github/workflows/rust-ci.yml`（前端检查 + Rust 检查与测试 + 真实剪贴板往返）。
- 发布：`.github/workflows/rust-release.yml` 由 `v*` 标签触发。需要在 GitHub 仓库配置 Secrets：`TAURI_SIGNING_PRIVATE_KEY`（必填，当前本地密钥为空密码）和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`（可为空）。工作流会检查版本、运行测试、打包、把 `latest.json` 与安装包发布为正式 Release，并从 `v0.4.1` 复制冻结的 `releases.win.json` 与旧 `*.nupkg` 到新 Release，保证旧 WPF 客户端仍能读取 Velopack 静态 feed。
- 旧 WPF 线：`.github/workflows/release.yml` 已改为仅手动触发；`0.4.x` 冻结，不再随 `v*` 标签发布。

## 从 0.4.x 迁移与回退

- **数据目录不变**：`%LOCALAPPDATA%\ClipStack-data\`（`clipstack.db`、`settings.json`、`images\`、`logs\`、`thumbnails\`）。SQLite 结构与 `settings.json` 字段保持兼容，新版本直接沿用已有历史、置顶、敏感设置与快捷键；首次启动若发现更早版本遗留在旧安装目录里的数据，会安全搬迁到 `ClipStack-data`。
- **升级**：退出正在运行的 0.4.x 旧版，安装 Rust 版 1.0.0 即可；旧安装目录 `%LOCALAPPDATA%\ClipStack` 保持不动。确认新版正常后，可在「设置 → 应用」里手动卸载旧版 ClipStack（如卸载器询问是否删除数据，选择保留数据）。
- **回退**：退出 1.0.0，在「设置 → 应用」卸载 ClipStack（不要删除 `ClipStack-data`），再从 GitHub Releases 重新安装 `v0.4.1` 的安装包。数据格式兼容，无需转换。若回退后开机没有自动启动，打开旧版设置重新保存一次「开机自启」，或在注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 检查 `ClipStack` 指向的路径。

## 数据位置

| 路径（位于 `%LOCALAPPDATA%\ClipStack-data\`） | 内容 |
|---|---|
| `clipstack.db` | SQLite 数据库（条目、来源、时间、置顶状态） |
| `settings.json` | 保留天数、敏感 TTL、主题、自启、预览开关、快捷键等 |
| `images\` | 图片条目的原始字节（内容哈希命名） |
| `thumbnails\` | 列表 / 预览缩略图缓存（可删除，按需重建） |
| `logs\` | 按天日志（保留 7 天） |

日志只记录内容哈希前缀与长度，不记录剪贴板正文。

## 已知限制

- 仅支持 Windows 11 x64；Mica 需要 Windows 11。
- 粘贴图片时同时写入 `PNG` 与 `CF_DIB`，旧应用 / Electron 只识别 DIB 也能粘贴；文件条目只复制路径列表，不复制文件内容。
- 远程桌面、权限更高的管理员窗口、UAC 提权窗口前无法自动粘贴或可能只粘贴文本。
- 旧 WPF 0.4.x 停止功能更新；0.4.1 客户端不会自动升级到 Rust 1.0.0，需要手动安装新版。

## 文档

- 重构与分阶段验证记录：`rust/docs/p0-report.md`、`rust/docs/p2-notes.md` ~ `rust/docs/p7-notes.md`。
- 旧 WPF 版设计与历史计划：`PLAN.md`（已归档，不再更新）。

## 许可

[MIT](LICENSE)
