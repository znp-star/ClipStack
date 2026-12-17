# P0 环境、基线与风险验证记录

日期：2026-12-17

## 环境

| 项目 | 版本 / 状态 |
|---|---|
| OS | Windows 11（桌面会话在验证期间处于锁屏状态） |
| Rust | rustc / cargo 1.100.1，`x86_64-pc-windows-msvc` stable |
| MSVC | VS Build Tools 2022，VC Tools 14.44.35207 |
| WebView2 Runtime | 159.0.4402.55 |
| Node / pnpm | 24.14.0 / 10.32.0 |
| Tauri | crate 2.13.1；CLI 2.13.1 |
| 前端 | React 19.3.1、Vite 8.4.4、TypeScript 7.0.2、Tailwind CSS 4.3.5 |

## 旧版基线（WPF 0.4.1）

| 指标 | 实测 |
|---|---|
| 安装包 `ClipStack-win-Setup.exe` | 70.96 MB |
| 便携包 `ClipStack-win-Portable.zip` | 63.78 MB |
| `artifacts/publish` 目录 | 137.0 MB |
| 运行中的旧版进程（状态未知，非空历史） | 工作集 139.0 MB / 私有 141.8 MB |
| 文档记录（PLAN.md） | 空历史空闲 30–33 MB；50×500KB 文本压力后关闭面板约 52 MB |

## P0 原型实测（Tauri 2 + React，debug 嵌入产物）

前端产物：JS 240.31 KB（gzip 74.20 KB），CSS 11.07 KB（gzip 3.29 KB）。

内存（`scripts/measure.ps1`，按进程路径与 WebView2 user-data-dir 过滤；WS = 工作集，Private = 私有字节）：

| 状态 | 主进程 | WebView2 进程组（6 个） | 合计 |
|---|---|---|---|
| 面板可见（独立嵌入 dist） | 30.3 MB WS / 5.9 MB Private | 333.8 MB WS / 154.3 MB Private | 364.1 MB WS / 160.2 MB Private |
| 隐藏，不做处理 | 30.2 MB / 6.0 MB | 280–337 MB WS / 141–157 MB Private | 310–338 MB WS / 147–163 MB Private |
| 隐藏 + `SetIsVisible(false)` + `MemoryUsageTargetLevel=Low` + `TrySuspendAsync`（13 秒后） | 30.3 MB / 5.9 MB | 291.4 MB WS / 142.4 MB Private | 321.7 MB WS / 148.3 MB Private |

结论：

- WebView2 的 6 个进程（browser / gpu-process / utility ×2 / renderer / crashpad-handler）是内存主体，主进程本身只有约 30 MB WS、6 MB Private。
- 仅隐藏原生窗口不会释放内存；`TrySuspendAsync` 在只隐藏窗口时返回 `0x8007139F`（状态无效），必须先调用 `ICoreWebView2Controller::SetIsVisible(false)`，之后挂起成功（`suspended=true`）。
- 挂起 + Low 内存目标相对可见状态大约只减少 12 MB 私有内存，私有内存仍在 148 MB 量级，远高于旧版文档中的 30–52 MB。这符合预期，已在选型阶段接受“内存尽力优化、不设硬门槛”，后续只做能落地且不伤体验的优化（单 WebView、内嵌浮层、原生托盘菜单、隐藏时释放大对象、挂起）。
- 每次调用 `hide_and_suspend` 后 `show_and_resume` 可恢复（日志 `P0 WebView2 resumed`）。

热键路径：

- 独立线程创建真实隐藏顶层窗口（`WS_POPUP`，不调用 ShowWindow）+ `RegisterHotKey`，P0 临时使用 `Ctrl+Shift+F9`（旧版正占用 `Ctrl+Shift+V`）。
- 通过向探针窗口投递 `WM_HOTKEY` 模拟触发：`WM_HOTKEY` → 主线程 `show_and_focus` 内部耗时 **10.0 ms**（包含线程切换、`window.show()`、强制前台与聚焦调用；不含合成器首帧与 WebView 恢复完成时间）。
- 挂起后热键唤出会先触发 `SetIsVisible(true)` + `Resume()`，日志确认已恢复。

窗口 / DWM：

- `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE=2)` 返回成功（`P0 backdrop: mica=true`），`DWMWA_WINDOW_CORNER_PREFERENCE=2` 已应用。
- 配置 420×520 的无边框窗口 `GetWindowRect` 为 434×528（DWM 不可见边框），与旧版 `WindowChrome` 行为一致。
- **未完成**：验证期间桌面停在 Windows 锁屏（“输入你的 PIN”），无法截图确认 Mica 透明、四边缩放拖拽、中文输入法。解锁后需补一次目视验证。

## 待办与影响

- P0 结论：Mica API 可用；WebView2 挂起可行但内存收益有限；主进程与热键链路符合预期。
- 预览浮层（原生 Win32 分层弹窗 vs 第二个透明 Tauri 窗口）因锁屏无法做视觉验证，留到解锁后补测；默认仍优先原生弹窗，若不满足进度要求则按已确认的备选切第二个透明 Tauri 窗口。
- 下一步进入 P1：在 `crates/clipstack-core` 实现模型、哈希、设置、SQLite 存储、敏感队列与过滤，并移植旧测试与固定向量。
