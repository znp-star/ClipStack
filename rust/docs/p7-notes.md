# P7 1.0.0 收尾、迁移说明与发布准备

日期：2026-12-17

## 改动

- **安装目录隔离**：`rust/src-tauri/nsis/installer.nsi` 是 Tauri 2.13.1 官方 NSIS 模板的 fork，默认 `currentUser` 安装目录从 `%LOCALAPPDATA%\ClipStack` 改为 `%LOCALAPPDATA%\Programs\ClipStack`；`tauri.conf.json` 的 `bundle.windows.nsis.template` 指向它。旧 Velopack 安装与 `%LOCALAPPDATA%\ClipStack-data` 数据目录都不动，可回退。
- **CHANGELOG**：新增 `## 1.0.0 — 2026-12-17` 段落（重写、兼容、既有功能、性能、托盘/设置/更新、安装与发布）；`pack.ps1` 默认流程可按段落生成发布说明。
- **版本号**：Tauri workspace 仍为 `1.0.0`，前端 `package.json` 为 `1.0.0`；旧 WPF 0.4.x 冻结。`pack.ps1 -Tag` 默认值改为 `v<Version>`，`latest.json` 下载地址指向 `releases/download/v1.0.0/...`。
- **发布工作流** `.github/workflows/rust-release.yml`：触发改为 `v*` 正式标签或手动 `version`；先下载并保留冻结的 `v0.4.1` Velopack 静态 feed（`releases.win.json` + `*.nupkg`），再把 Rust 安装包、便携 zip、`latest.json`、发布说明与旧 feed 一起发布到新 Release。这样旧 WPF 客户端仍能访问 `releases/latest/download/releases.win.json` 和对应 nupkg。
- **旧工作流** `.github/workflows/release.yml`：移除 `push: tags: ['v*']`，改为仅 `workflow_dispatch`，避免与 Rust 发布工作流抢 `v*` 标签。
- **README**：重写为 Rust 版说明，包含功能、开发测试、打包发布（签名密钥、CI、发布标签）、从 0.4.x 安装/升级/回退、数据位置和已知限制（旧 WPF 0.4.x 需手动安装新版）。

## 验证

- `pwsh -NoProfile -File scripts/pack.ps1 -Version 1.0.0` 默认流程通过：CHANGELOG 提取成功，生成 `ClipStack_1.0.0_x64-setup.exe`（3.60 MiB）、`.sig`（440 字节）、`ClipStack-win-Portable.zip`（4.81 MB）、`latest.json`、`release-notes-1.0.0.md`。
- `latest.json` 签名与构建产物 `.sig` 一致，下载 URL 为 `https://github.com/znp-star/ClipStack/releases/download/v1.0.0/ClipStack_1.0.0_x64-setup.exe`。
- 生成的临时 NSIS 脚本确认 `$INSTDIR` 为 `$LOCALAPPDATA\Programs\${PRODUCTNAME}`，并且模板使用仓库内 `nsis/installer.nsi`。
- 未实际运行 NSIS 安装包（避免影响当前机器安装目录/旧实例）；安装/升级/卸载/回退路径由模板与配置审查确认。

## 发布前仍需人工/外部操作

- 在 GitHub 仓库配置 Secrets：`TAURI_SIGNING_PRIVATE_KEY`（本机 `%USERPROFILE%\.tauri\clipstack-updater.key` 内容，当前空密码）与可选的 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。未配置时签名打包会失败，这是预期保护。
- 打 `v1.0.0` 标签会触发 `.github/workflows/rust-release.yml`；工作流依赖 `gh` 从 `v0.4.1` 下载旧 feed（需 GitHub 上存在该旧 Release 资产）。发布前可先手动 `workflow_dispatch` 验证下载步骤，或直接推正式标签。
- 锁屏环境和共享剪贴板限制下，本机仍未做真实剪贴板回归、托盘原生菜单点击、真实自动更新下载/安装/重启闭环；这些在 CI/解锁桌面/带签名的预发布或正式版验证。
- 首次 `v1.0.0` 标签触发的 CI/Release 失败于真实剪贴板往返测试并发抢占 `OpenClipboard`；本地串行重跑 7 项全部通过。工作流已改为 `--test-threads=1` 后重新推送标签验证。
- 旧 WPF 0.4.x 不会自动升级到 Rust 1.0.0：需要在 README/Release 说明中提示手动安装；是否要做跨运行时升级引导不在本轮代码范围。
