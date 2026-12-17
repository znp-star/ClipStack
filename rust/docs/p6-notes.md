# P6 性能硬化、内存与回归记录

日期：2026-12-17

## 改动

- **预览窗口按需创建**：启动时不再创建第二个 `preview` 窗口。首次悬停需要预览时才由 `window::ensure_preview_window` 创建透明 `WS_EX_NOACTIVATE | WS_EX_TRANSPARENT` 覆盖层；`show_preview_tip` 改为异步命令，避免同步命令在主线程里等待窗口创建而卡死事件循环；`AppState.preview_init` 串行化并发的首次悬停。
- **面板隐藏即释放预览**：面板隐藏 / 退出 / 关闭「悬停或选中条目时显示预览浮层」时销毁预览窗口，WebView2 连同其渲染进程一起退出；同一面板会话内仅隐藏浮层（`preview://hide`），下次悬停复用已加载的预览页面。
- **隐藏面板清空列表 DOM**：收到 `panel://hidden` 后丢弃快照、活动项和已解码缩略图映射，重新显示时从 SQLite 重新加载（`get_snapshot`）；避免隐藏期间继续持有列表与图片内存。
- 修复 `scripts/pack.ps1` 传入 `-ReleaseNotes` 时未写入 `release-notes` 文件导致复制失败的问题。

## 发布构建与体积（Release 1.0.0，x64）

| 产物 | 旧 WPF 0.4.1 | 新 Rust/Tauri 1.0.0 |
|---|---|---|
| `clipstack.exe` | — | 12.37 MB（`opt-level = "s"`、thin LTO、strip） |
| NSIS 安装包 `ClipStack_1.0.0_x64-setup.exe` | `ClipStack-win-Setup.exe` 70.96 MB | **3.60 MiB**（3,775,061 字节，含 updater 签名 `.sig`） |
| 便携包 `ClipStack-win-Portable.zip`（仅 exe，WebView2 由 Win11 自带） | 63.78 MB | **4.81 MB**（5,042,390 字节） |
| 前端产物 | — | JS 332.9 KB（gzip 100.9 KB），CSS 16.3 KB（gzip 4.3 KB） |

`scripts/pack.ps1 -Version 1.0.0 -ReleaseNotes "P6 packaging self-check"` 已实跑通过：生成安装包、便携 zip、`latest.json`（版本 1.0.0、URL 指向 `rust-v1.0.0` 下载地址、签名取自 `.sig`）和发布说明。

## 内存实测（`scripts/measure.ps1`，WebView2 过滤 `com.znpstar.clipstack`）

| 构建 / 状态 | 进程数（主 + WebView2） | 工作集合计 | 私有字节合计 |
|---|---|---|---|
| Debug 面板显示、未悬停（无预览窗口） | 1 + 6 | 398–422 MB | 174–187 MB |
| Debug 面板 + 预览已加载 | 1 + 7 | 422–506 MB | 174–227 MB |
| Debug 隐藏面板（预览已销毁） | 1 + 6 | 415–443 MB | 184–202 MB |
| Release 全新空数据、`--silent` 隐藏 | 1 + 6 | 390.3 MB | 165.0 MB |
| Release 面板显示（测试数据 14 条可见） | 1 + 6 | 385.2 MB | 172.1 MB |
| Release 面板 + 预览浮层（图片预览） | 1 + 7 | 489.8 MB | 219.2 MB |
| Release 隐藏面板后（预览已销毁） | 1 + 6 | 428.4 MB | 196.1 MB |

结论：

- 预览窗口不再常驻：空闲时只保留主 WebView2 进程组（6 个），隐藏面板不保留预览渲染进程；需要预览时临时增加 1 个渲染进程。单次测量该渲染进程带来约 40–90 MB 工作集、30–45 MB 私有字节，销毁后进程数回落到 7。
- WebView2 自身的 6 个进程仍占约 350–390 MB 工作集，Tauri/WebView2 内存低于旧 WPF 的差异来自固定运行时开销，属于 M0 已接受的取舍（内存为尽力优化，不是硬指标）。隐藏后主 WebView2 进程不会把已占内存全部还给系统，销毁预览窗口后可回收的主要是新增渲染进程。
- 隐藏面板后列表 DOM 清空未引入明显卡顿；再次 `show_panel` 能正常重新加载。

## 回归验证

- `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` 通过。
- `cargo test --workspace`：`clipstack-core` 97 项、Tauri 4 项通过；7 项真实剪贴板 `#[ignore]` 测试未在本机执行（共享剪贴板会被改写，留待干净环境/CI）。
- `pnpm typecheck` 通过；`pnpm test` 16 项通过。
- 锁屏桌面 + `CLIPSTACK_DEV=1` + 临时数据目录 CDP 实测（Debug 与 Release 均测）：
  - 启动后 CDP 目标只有 `ClipStack`，无 `preview` 窗口/进程。
  - 首次悬停图片行约 0.4 s 内创建预览窗口并加载页面，预览页 `<img>` 自然宽度 > 0，图片来自 `clipstack://preview/...`（800px 缩略图）；首次加载慢于事件发送时由 `get_active_preview` 轮询兜底。
  - 鼠标移到短文本行后浮层隐藏但窗口保持热态；面板隐藏 / `hide_panel` 后预览目标从 CDP 列表消失、WebView2 进程数 7 → 6，`destroy()` 无卡死。
  - 再次 `show_panel` 并悬停会重新创建预览窗口并正常显示图片；重复多轮稳定。
  - 设置浮层关闭「悬停或选中条目时显示预览浮层」并保存：同步命令内销毁热态预览窗口正常返回，`settings.json` 写入 `ShowPreviewTip=false`，预览目标消失；重新开启后下次悬停重新创建。
  - 隐藏面板后再次显示，列表正常重新加载（14 条可见）。

## 未完成与 P7 前注意

- **真实剪贴板回归**仍受本机共享剪贴板/锁屏环境限制，未在本机执行；旧 WPF 实例在 P6 测试期间已停止（未改动其数据目录）。
- **托盘原生菜单交互**（右键菜单各动作、原生确认/信息框）仍需解锁桌面手测；日志已确认图标创建。
- **真实自动更新下载/安装/重启闭环**需配置 `TAURI_SIGNING_PRIVATE_KEY` 的预发布版本验证；本机已用私钥跑通签名、`latest.json` 生成。
- **NSIS 安装目录冲突**：当前仍安装到 `%LOCALAPPDATA%\ClipStack`，与旧 Velopack 目录同名，P7 发布 1.0.0 前需改为自定义安装目录或检测旧安装提示；`CHANGELOG.md` 尚无 `## 1.0.0` 段落，`pack.ps1` 默认流程会在 P7 补齐后才能通过。
