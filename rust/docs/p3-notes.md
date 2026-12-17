# P3 Tauri 外壳、IPC 与 React 面板底座记录

日期：2026-12-17

## 后端（`src-tauri`）

- 移除 P0 原型探针（`hotkey_probe`、重复的 `backdrop`、`webview_power`），改为直接使用 `clipstack-core`：
  - `ClipboardMonitor` 在独立线程抓取并入库；800ms 同哈希折叠；敏感项只进内存队列；面板隐藏时不向 WebView 发送事件。
  - `ItemStore` / `SettingsStore` / `SensitiveQueue` 由 `AppState` 管理；`GlobalHotkey`、`SingleInstance`、开机自启在正式运行时启用。
  - 启动时执行旧目录迁移与过期清理；`--silent` 时不立即加载列表；首次显示延后到事件循环启动后，并对手动显示/失焦隐藏做 40ms 复核，避免刚弹出就被误隐藏。
  - DWM 主题/圆角/accent 使用 `clipstack-core::interop::dwm`；初始主题按设置或系统主题解析，系统主题切换时广播 `theme://changed`。
- 命令与事件：
  - `appearance`、`is_panel_visible`、`apply_theme`、`get_settings`、`get_hotkey_labels`
  - `get_snapshot`（搜索 + 全部/文本/链接/图片/文件/敏感 + 置顶折叠 + 计数 + 敏感队列合并）
  - `get_item_preview`、`get_item_text`、`update_item_text`、`pin_item`、`delete_item`、`clear_history`、`set_pinned_expanded`
  - `paste_item`（含 PNG→DIB 回写、隐藏面板、还原目标窗口与焦点、失败后重显面板）、`hide_panel`、`show_panel`、`set_paused`
  - 事件：`clip://changed`、`panel://shown`、`theme://changed`
- 自定义协议 `clipstack://`（Windows 下为 `http://clipstack.localhost`）：
  - `/thumb/<id>`（长边 112）与 `/preview/<id>`（长边 800），按需缩放并缓存 PNG 到 `ClipStack-data\thumbnails\`；敏感条目（负 id）永不进入协议。
  - 响应带 `Cache-Control: immutable` 与 CORS 头，便于图片加载和调试。
- 开发隔离：`CLIPSTACK_DEV=1` 跳过单实例/开机自启，默认将数据写入 `ClipStack-data-dev`，热键使用开发占位键 `Ctrl+Shift+F9` 以便与旧版并行；`CLIPSTACK_DATA_DIR` 可显式指定数据目录。

## 前端（React + TypeScript + Tailwind v4）

- `App`：加载外观与设置，监听系统主题事件，注入 CSS 变量（含旧版 40% 深色提亮与 accent 透明度换算）。
- `Panel`：搜索防抖 120ms、过滤条、置顶折叠、虚拟列表（TanStack Virtual）、行内类型角标/缩略图/置顶图钉/未保存角标、状态栏、页脚快捷键与“更多快捷键”气泡、编辑浮层、清空确认浮层。
- 选择与交互：
  - 键盘：`↑/↓`、`PageUp/PageDown`、空搜索时 `Home/End`、`Esc` 清空/隐藏；9 个可配置动作按 `settings.hotkeys` 匹配并支持 `Ctrl+Shift+Tab` 反向切换。
  - 中文输入法：组合输入期间不触发搜索防抖与快捷动作。
  - 指针：面板唤出时记录指针锚点，移动超过 4 DIP 后悬停才接管选中；滚动后 150ms 内不抢选中。
  - 粘贴失败后面板重显并恢复搜索/过滤与选中条目；编辑保存冲突保留状态提示。
- 修复：WPF 的 `#AARRGGBB` 调色板需转换为 CSS `rgba()`，否则透明色会被误解析为青色/错误 alpha。

## 验证（锁屏桌面下的 CDP 实测）

通过 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` 在锁屏会话里对真实 WebView2 页面做 CDP 检查：

- 页面初始渲染：6 个过滤标签（含计数）、虚拟列表实际挂载 14 个行节点（总数据 44 条）、图片缩略图 `naturalWidth > 0`，缩略图缓存文件生成到 `thumbnails\`（`img-*.png`、`file-*.png`）。
- 键盘：`ArrowDown` 切换选中；`Ctrl+Tab` 切到“文本”并刷新列表；输入搜索词过滤、无结果提示、`Esc` 清空、`F2` 打开编辑浮层、`Esc` 取消且焦点回到搜索框、`Ctrl+Enter` 保存并刷新；`Delete` 在空搜索框时删除条目并保持选中索引；搜索框有文字时 `Delete` 留给输入框；`Ctrl+Shift+Delete` 确认浮层可弹出与取消。
- 置顶：点击图钉置顶/取消置顶，置顶计数按钮出现/消失，选中项保持；折叠置顶时置顶与展开逻辑走快照刷新。
- `--silent` 启动时页面不加载列表（0 个 tab/行），通过 `show_panel` 或 `WM_HOTKEY` 显示后才加载；`WM_HOTKEY` 触发的热键路径能唤出面板，连续三次切换显示/隐藏正常。
- 指针锚点：`show_panel` 后即使鼠标停在某行上，选中仍保持在顶部第 0 条；移动鼠标后再悬停才接管选中。
- 自定义协议：`http://clipstack.localhost/preview/165` 返回 200 `image/png`（278571 字节），`thumb/...` 被 `<img>` 正常加载；800px 预览缓存文件生成。
- 浅色/深色主题均截图核对：过渡色、卡片、选中态、过滤条、置顶图钉显示正常，无错位或溢出。
- 前端测试：`pnpm test` 8 项通过（搜索/热键匹配、主题 accent 换算）；`pnpm typecheck` 通过。

## 仍待后续阶段

- 真实剪贴板粘贴/监视回环与敏感图片不落盘实测：当前桌面锁屏且旧版 ClipStack 正在运行共享剪贴板，留到干净环境或 P6 验证。
- 预览浮层（悬停 280ms 大图/全文）、设置页、自动更新、托盘、正式打包与 CI 属于 P4/P5。
- 当前面板的按键匹配覆盖常见默认键位；完整键名表与布局兼容在 P4 补齐。
