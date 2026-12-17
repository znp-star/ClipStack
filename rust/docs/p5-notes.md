# P5 设置、托盘、自动更新与发布链路记录

日期：2026-12-17

## 设置页（面板内浮层）

- 后端 `save_settings` 校验保留天数（1–30）、敏感 TTL（1–60）、主题三态、9 个快捷键；快捷键校验复用 `clipstack_core::settings::validate_hotkey`（空/格式错、修饰键单独、全局动作无修饰键、动作间重复）。
- 全局快捷键（唤出面板）改变时先尝试 `RegisterHotKey`；失败时把旧键重新注册并返回占用提示，前端把该错误标在「唤出面板」行；成功后写入 `settings.json` 并即时生效。
- 保存后的即时动作：敏感队列 TTL、过期清理（保留期变短立即清）、开机自启（`HKCU\...\Run` 写 `"exe" --silent`，开发模式跳过）、主题应用（DWM + `theme://changed` 广播到主窗口与预览窗口）、预览浮层开关（前端立刻收起已显示的预览）、托盘勾选项/提示刷新；`settings://changed` 通知前端刷新状态。
- 前端 `SettingsOverlay`：与旧设置窗口一致的分区（历史 / 敏感内容 / 启动 / 外观 / 面板 / 快捷键）；输入框范围校验、主题单选、开机自启与预览开关、9 个快捷键录制（Esc 取消、单独 Backspace 清空、Win 组合键给出系统占用提示、忽略单独修饰键）、重复项双行标红、恢复默认快捷键、保存/取消、Esc 关闭、焦点回到搜索框。
- `settings://open` 事件由托盘「设置…」触发；面板隐藏时先唤出面板再打开浮层（本版设置页以浮层实现，不再新开系统窗口）。

## 托盘（原生 Windows 菜单）

- Tauri 内置 `TrayIcon`/`menu` 创建通知区图标与原生菜单，左键/双击呼出面板；右键菜单结构：打开面板、暂停监听（勾选）、主题（分组标题 + 跟随系统/浅色/深色勾选）、清空历史…（原生是/否确认，默认否）、设置…、检查更新…/安装更新 vX…、退出。
- 菜单勾选与 tooltip 随状态同步：「监听中 / 已暂停监听 / 可更新到 x」；清空历史确认后清理数据库与内存敏感队列并通知可见面板刷新；退出时停止监听、注销热键、清空敏感队列、移除托盘图标后退出。
- 启动时托盘初始化失败只记日志，不阻塞快捷键与剪贴板监听。

## 自动更新（tauri-plugin-updater）

- 更新源为 GitHub Releases 静态 `latest.json`（`releases/latest/download/latest.json`），不经过 GitHub REST API；配置了 minisign 公钥与 passive 安装模式。
- 启动 15 秒后静默检查：有新版本只更新托盘提示与菜单项文案并写日志，不弹窗；检查失败仅写日志。
- 托盘手动触发：开发/`target\...` 构建提示「这一份不是通过安装包装的，没法自更新」；检查失败给出失败原因；已是最新给出当前版本；发现新版本先原生确认，同意后下载并显示面板内进度浮层（0–100%），下载失败/安装失败给出原因；下载完成后停止监听、注销热键、清空敏感队列、移除托盘，再交给安装程序并重启。
- `update://status` 事件与 `get_update_status` 命令向面板同步阶段（`unsupported/checking/available/upToDate/downloading/installing/error`），面板显示下载进度/安装提示/错误关闭按钮。
- 更新签名密钥：已生成一对 minisign 密钥并把**公钥**写入 `src-tauri/tauri.conf.json`；私钥在本机 `%USERPROFILE%\.tauri\clipstack-updater.key`（未进仓库）。发布前需把私钥内容配置为 GitHub Secret `TAURI_SIGNING_PRIVATE_KEY`（无密码时 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 留空）；若重新生成密钥，必须同步替换配置中的 `plugins.updater.pubkey`。

## 打包与 CI

- `rust/scripts/pack.ps1`：校验 SemVer 与 CHANGELOG 对应版本段落 → 设置签名私钥 → `pnpm tauri build --bundles nsis` → 收集 `ClipStack_<version>_x64-setup.exe` 与 `.sig` → 生成 `ClipStack-win-Portable.zip`、`release-notes-<version>.md`、`latest.json`（含签名与下载 URL）。
- `.github/workflows/rust-ci.yml`（路径 `rust/**` 触发）：Windows runner 上跑前端 typecheck/test/build、`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test --workspace`，并在干净 runner 上执行默认被忽略的真实剪贴板往返测试。
- `.github/workflows/rust-release.yml`：`rust-v*` 标签或手动触发，测试后运行打包脚本并上传安装包/便携包/latest.json 为 GitHub 预发布；避免与旧 .NET `release.yml` 的 `v*` 标签冲突，正式切到 `v*` 留到 P7。

## 实测

- 本机 `pnpm tauri build --debug --bundles nsis` 成功：NSIS 安装包 5.97 MiB，并生成 `.exe.sig` updater 签名，证明 `createUpdaterArtifacts` 与公钥/签名链路可用（发布版体积预计更小，P6 实测）。
- 锁屏桌面 CDP 实测设置浮层：打开、保留天数/敏感 TTL 输入、主题单选、保存后 `settings.json` 更新（RetentionDays=3、SensitiveTtlMinutes=15、Theme=system）且界面主题即时切换；越界输入被拦下并显示范围错误；快捷键录制把「粘贴」改为 F3 生效于草稿；把「置顶」改成 Ctrl+Enter 触发「与『粘贴为纯文本』重复」双行标红并阻止保存；恢复默认后保存成功；Panel 快捷键在设置浮层打开时不触发。
- 托盘图标创建成功（日志 `Tray icon added`）；锁定桌面无法右键打开原生菜单，托盘各菜单动作与原生清空确认仍待解锁桌面或 P6 实测。
- 更新 `check_update` 在开发构建返回 `unsupported`（非安装版提示），不弹进度浮层；真实签名更新的下载/安装/重启闭环需在发布签名配置后的预发布版本中验证。
- 前端测试 16 项通过（新增设置快捷键校验与录制 7 项）；Rust 编译与检测见提交前执行结果。

## 未完成事项与迁移注意

- **安装目录冲突**：Tauri NSIS 默认 `currentUser` 安装到 `%LOCALAPPDATA%\ClipStack`，与旧 Velopack 安装目录同名。发布 1.0.0 前需在 P7 改为自定义 NSIS 模板安装到 `%LOCALAPPDATA%\Programs\ClipStack`（或安装器检测旧 Velopack 安装并提示卸载）；数据目录 `ClipStack-data\` 不受影响。
- **更新密钥配置**：GitHub 仓库需添加 `TAURI_SIGNING_PRIVATE_KEY`（以及可选密码）secret；正式发布时把 `rust-v*` 触发器切到 `v*` 并同时附带冻结的 legacy Velopack feed（P7）。
- **真实更新闭环** 与 **托盘原生菜单手测** 待解锁桌面/P7 发布验证；发布版安装包体积、内存与启动数据在 P6 实测。
