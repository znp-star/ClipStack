# P4 交互对齐：预览浮层、快捷键表与列表细节记录

日期：2026-12-17

## 完成内容

### 预览浮层（第二个透明 Tauri 窗口）

- 采用已确认的备选方案：单独 `preview` 窗口承载预览内容，避免为原生 Direct2D 弹窗另写一套文本/图片排版。窗口配置为无边框、透明、不可缩放、跳过任务栏、置顶、启动时不聚焦。
- 用 Win32 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT` + `ShowWindow(SW_SHOWNOACTIVATE)` 直接显示/隐藏，而不是 Tauri 的 `show()/hide()`；窗口完全不抢焦点、不拦截鼠标，因此不会触发主面板的失焦自动隐藏。
- 行为与旧版对齐：
  - 悬停 280ms 延迟显示；键盘 `↑/↓`、`PageUp/PageDown`、`Home/End` 切换选中后立即更新预览。
  - 指针首次移动超过 4 DIP 后才允许接管选中与悬停预览；滚动后 150ms 内不抢选中也不弹预览。
  - 同一时间只归属一行；移到不需要预览的行、移出列表、滚动、快照刷新、打开编辑、面板隐藏或粘贴都会收起。
  - 文本：`ClipTipText` 上限 4000 字符并附带截断提示；卡片宽 520px（按面板旁剩余空间钳在 240–520）、字号 14px、行高 21px、`.NET WPF` 同款 440px 高度上限、4px 内边距 + 圆角 8 + 8px 模糊 18 阴影。
  - 图片：`clipstack://preview` 按需生成 800px 长边；按 520×390 内容区等比缩放；高图如 451×800 显示为 209×374。敏感图片通过 IPC base64 data URL 显示，永不落盘、永不进入协议。
- 定位：由后端按主窗口真实 `GetWindowRect`（含 DWM 不可见边框）、显示器工作区选择左右侧并贴齐锚定行；自动收进工作区；内容加载后由预览页回传卡片尺寸二次精确摆放（窗口尺寸 = 卡片 + 每侧 8px 阴影留白）。
- 启动竞态：预览窗口在页面加载完成前可能错过 `preview://show`，预览页挂载后轮询 `get_active_preview`（仅启动后几秒）并监听 `preview://idle` 兜底。
- 关闭对应的 `Panel` / `PreviewTipWindow` 分支由 `WebviewWindow.label` 决定；两个窗口标题分别为 `ClipStack` 与 `ClipStack Preview`。

### 键盘与快捷键

- 前端完整移植旧 `HotkeyGesture.NamedKeys`：`Backspace/Tab/Enter/Esc/Space/PageUp/PageDown/End/Home/Left/Up/Right/Down/Insert/Delete/LWin/RWin/NumMultiply/NumAdd/NumSubtract/NumDecimal/NumDivide/Semicolon/Plus/Comma/Minus/Period/Slash/Tilde/LBracket/Backslash/RBracket/Quote`，以及字母、数字、F1–F24。
- 继续按物理键码 `event.code` 匹配字母/数字，避免 Caps Lock 与键盘布局改变导致失效；`Ctrl+Shift+Tab` 反向过滤保留。

### 其它 UX 修正

- `panel://hidden` 事件补齐：隐藏面板时同步收预览、关编辑/清空确认浮层。
- 预览卡片按 WPF 配色改为 `SurfaceBrush` 背景、`EdgeBrush` 1px 边框与同参数阴影；修正暗色/浅色下预览可读性。
- 面板主窗口外框位置改用 Win32 `GetWindowRect` 参与预览定位，右侧卡片与面板之间保持 8px 间距（旧版 HorizontalOffset 10 的近似）。

## 验证

- `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`pnpm test`、`pnpm typecheck` 全部通过（前端 9 项测试）。
- 锁屏桌面 + `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` + CDP 实测：
  - 直接 `show_preview_tip(162, anchorY)`：预览页 `img` 加载 800×508 原图并显示 520×330；原生窗口可见，位置紧贴面板右侧并带 8px 间距。
  - 悬停顶部图片行约 600ms 后 `get_active_preview` 返回该 id，预览页加载图片；移到短文本行 400ms 内预览清空并隐藏。
  - 悬停长文本行（原内容 >240 字）后预览页文本长度 4000 字符 + 截断提示，卡片宽 520、字号 14px、高度受 440px 内容上限约束；截图核对样式正常。
  - 键盘 `ArrowUp` 选中图片行后约 300ms 内预览立即切到该图片；无指针移动时不会误触悬停预览。
  - `hide_panel` 后预览状态清空、预览页内容清空、原生窗口隐藏；`clipstack://preview/165` 返回 200 `image/png`（约 278KB）并写入 `thumbnails\*-800.png` 缓存。
- 测试用环境开关：`CLIPSTACK_DEV_KEEP_VISIBLE=1` 让锁屏自动化时忽略失焦隐藏；正常启动不会设置。

## 已知取舍与后续

- 预览使用第二个 WebView2 窗口，常驻时会多出一组 WebView2 进程，对“常驻内存尽量小”不利。P6 性能硬化时优先评估：面板隐藏时销毁预览窗口 / 首次需要时懒创建，或改回原生弹窗；当前先保证交互与视觉对齐。
- 真实剪贴板粘贴、敏感内容捕获与不落盘磁盘审计仍依赖干净桌面环境，留到 P6。
- 设置页（保留期/主题/预览开关/热键重绑）、托盘、自动更新、正式打包与 CI 属于 P5。
