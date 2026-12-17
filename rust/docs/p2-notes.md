# P2 Win32 能力层记录

日期：2026-12-17

## 已完成模块（`crates/clipstack-core`）

| 模块 | 内容 |
|---|---|
| `images::png` / `images::dib` | PNG 识别与 RGBA 编码；DIB 24/32 位、BI_RGB/BI_BITFIELDS、上下行序转换；BGRA32 → 自底向上 32bpp DIB；40MP 上限 |
| `clipboard::formats` | 系统格式常量与惰性注册格式（IgnoreNext、HTML、RTF、PNG、三种 opt-out 格式） |
| `clipboard::drop_files` | CF_HDROP 字节布局（UTF-16、双空终止）与图片扩展名判断 |
| `clipboard::reader` | OpenClipboard 10×15ms 重试、自身写入跳过标记、源生产者 opt-out 判定、文本/HTML/RTF/HDROP/PNG/DIB 读取、10MB 上限、LPSTR 解码 |
| `clipboard::writer` | 清空并写入 PNG+DIB、CF_HDROP 与单 PNG 文件附带像素、Unicode 文本（带 NUL）、IgnoreNext 回环标记 |
| `clipboard::monitor` | 独立线程 + 隐藏顶层窗口 + `AddClipboardFormatListener` + 消息循环；自身进程来源归空；后台回调交付 `ClipPayload` |
| `interop::message_window` | 隐藏顶层消息窗口（`WS_POPUP` + `WS_EX_TOOLWINDOW`），通过 `GWLP_USERDATA` 绑定闭包；窗口销毁后释放闭包 |
| `interop::window_info` | 前台窗口、进程名、标题、类名、Shell 表面识别、进程可查询性、强制前台（AttachThreadInput 回退） |
| `interop::paste` | 写入剪贴板、目标校验、远程桌面/权限/激活失败降级、终端 Shift+Insert、60ms 等待、SendInput 模拟按键 |
| `interop::focus_restore` | 通过 UI Automation 捕获目标进程内当前焦点控件并在粘贴前恢复焦点 |
| `interop::hotkey` | 隐藏消息窗口 + `RegisterHotKey`（MOD_NOREPEAT）+ 冲突返回 false + 释放时注销 |
| `interop::single_instance` | 命名互斥量 `Local\ClipStack.SingleInstance` + 激活事件 + 监听线程；名称与 WPF 版一致 |
| `interop::autostart` | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 写入 `"<exe>" --silent`，读取与删除 |
| `interop::monitors` | 显示器工作区与 DPI（MonitorFromWindow + GetMonitorInfoW + GetDpiForMonitor） |
| `interop::dwm` | 圆角、暗色框、Mica（DwmaSystemBackdropType + ExtendFrame）、系统 accent |

## 验证

- `cargo clippy --workspace --all-targets -- -D warnings` 通过。
- `cargo test -p clipstack-core`：93 项通过（含 DIB/PNG、DROPFILES、Hotkey 解析、单实例互斥、热键注册回环等）。
- 真实剪贴板往返测试已写入 `crates/clipstack-core/tests/clipboard_roundtrip.rs`，共 7 项，默认 `#[ignore]`：会改写系统剪贴板，且当前旧版 ClipStack 正在运行并监听剪贴板，为避免污染用户历史暂未在本机执行，待在干净环境/CI 用 `-- --ignored` 运行。

## 与计划的差异与待办

- 托盘：不单独在 `clipstack-core` 重复实现 `Shell_NotifyIcon`，P3/P5 直接使用 Tauri 2 内置 TrayIcon（底层同为原生托盘图标与原生 Windows 菜单），减少一条重复维护的 Win32 路径。
- `src-tauri` 的 P0 原型（热键探针、DWM 副本、WebView2 挂起实验）将在 P3 替换为对 `clipstack-core` 的调用。
- 真实剪贴板往返测试与 `ClipboardMonitor` 端到端实测待桌面解锁且旧版停止后补跑。
