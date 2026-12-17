import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

type Appearance = {
  dark: boolean;
  mica: boolean;
  accent: string;
};

type ResizeDirection =
  | "East"
  | "North"
  | "NorthEast"
  | "NorthWest"
  | "South"
  | "SouthEast"
  | "SouthWest"
  | "West";

const RESIZE_HANDLES: Array<{ direction: ResizeDirection; className: string }> = [
  { direction: "North", className: "top-0 left-2 right-2 h-1.5 cursor-ns-resize" },
  { direction: "South", className: "bottom-0 left-2 right-2 h-1.5 cursor-ns-resize" },
  { direction: "West", className: "left-0 top-2 bottom-2 w-1.5 cursor-ew-resize" },
  { direction: "East", className: "right-0 top-2 bottom-2 w-1.5 cursor-ew-resize" },
  { direction: "NorthWest", className: "top-0 left-0 h-3 w-3 cursor-nwse-resize" },
  { direction: "NorthEast", className: "top-0 right-0 h-3 w-3 cursor-nesw-resize" },
  { direction: "SouthWest", className: "bottom-0 left-0 h-3 w-3 cursor-nesw-resize" },
  { direction: "SouthEast", className: "bottom-0 right-0 h-3 w-3 cursor-nwse-resize" },
];

const FILTERS = [
  { id: "all", label: "全部", count: 18 },
  { id: "text", label: "文本", count: 10 },
  { id: "link", label: "链接", count: 2 },
  { id: "image", label: "图片", count: 3 },
  { id: "file", label: "文件", count: 3 },
  { id: "sensitive", label: "敏感", count: 0 },
];

const MOCK_ROWS = [
  {
    id: "pin",
    preview: "https://github.com/znp-star/ClipStack/releases/latest",
    badge: "链接",
    pinned: true,
    active: true,
  },
  {
    id: "1",
    preview: "ClipStack P0 原型：验证 Mica、透明 WebView2、四边缩放与唤出延迟。",
    badge: "文本",
    pinned: false,
    active: false,
  },
  {
    id: "2",
    preview: "design-review-2026-12-17.png",
    badge: "图片",
    pinned: false,
    active: false,
  },
  {
    id: "3",
    preview: "D:\\Ai\\ClipStack\\rust\\src-tauri\\src\\lib.rs",
    badge: "文件",
    pinned: false,
    active: false,
  },
  {
    id: "4",
    preview: "SELECT type, is_link, COUNT(*) FROM items GROUP BY type, is_link;",
    badge: "文本",
    pinned: false,
    active: false,
  },
];

function ResizeHandles() {
  return (
    <>
      {RESIZE_HANDLES.map(({ direction, className }) => (
        <div
          key={direction}
          aria-hidden
          className={`fixed z-50 ${className}`}
          onMouseDown={(event) => {
            if (event.button !== 0) return;
            event.preventDefault();
            void getCurrentWindow().startResizeDragging(direction);
          }}
        />
      ))}
    </>
  );
}

export default function App() {
  const [appearance, setAppearance] = useState<Appearance | null>(null);
  const [hotkeyLatency, setHotkeyLatency] = useState<number | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    invoke<Appearance>("appearance").then(setAppearance).catch(console.error);

    const offHotkey = listen<{ latency_ms: number }>("probe://hotkey", (event) => {
      setHotkeyLatency(event.payload.latency_ms);
    });
    const offShown = listen("panel://shown", () => {
      searchRef.current?.focus();
    });

    return () => {
      void offHotkey.then((unlisten) => unlisten());
      void offShown.then((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    if (!appearance) return;
    const root = document.documentElement;
    root.dataset.theme = appearance.dark ? "dark" : "light";
    root.dataset.mica = appearance.mica ? "on" : "off";
    root.style.setProperty("--accent", appearance.accent);
  }, [appearance]);

  const toggleTheme = async () => {
    if (!appearance) return;
    try {
      const next = await invoke<Appearance>("apply_theme", { dark: !appearance.dark });
      setAppearance(next);
    } catch (error) {
      console.error(error);
    }
  };

  const mica = appearance?.mica ?? false;

  return (
    <div className="relative h-full w-full p-0">
      <ResizeHandles />
      <div
        className="flex h-full w-full flex-col overflow-hidden rounded-[8px] border"
        style={{
          borderColor: "var(--edge)",
          background: mica ? "var(--panel-surface)" : "var(--surface)",
        }}
      >
        <header
          data-tauri-drag-region
          className="flex items-center gap-2 px-3 pt-3 pb-2 select-none"
        >
          <div
            data-tauri-drag-region
            className="flex h-[22px] w-[22px] items-center justify-center rounded-md text-[11px] font-semibold text-white"
            style={{ background: "var(--accent)" }}
          >
            C
          </div>
          <div data-tauri-drag-region className="flex-1">
            <div className="text-[13px] leading-none font-semibold">ClipStack</div>
            <div className="mt-1 text-[11px] leading-none" style={{ color: "var(--text-tertiary)" }}>
              P0 原型 · Mica {mica ? "开启" : "回退不透明"}
            </div>
          </div>
          <button
            type="button"
            onClick={() => void toggleTheme()}
            className="h-7 rounded-md px-2 text-[11.5px]"
            style={{ background: "var(--badge-bg)", color: "var(--text-primary)" }}
          >
            {appearance?.dark ? "切到浅色" : "切到深色"}
          </button>
          <button
            type="button"
            onClick={() => void invoke("hide_panel")}
            className="h-7 rounded-md px-2 text-[11.5px]"
            style={{ background: "var(--badge-bg)", color: "var(--text-primary)" }}
          >
            隐藏
          </button>
        </header>

        <div className="px-3">
          <div
            className="flex h-9 items-center gap-2 rounded-lg border px-2.5"
            style={{ background: "var(--row-card)", borderColor: "var(--edge)" }}
          >
            <span className="text-[11px]" style={{ color: "var(--text-tertiary)" }}>
              搜索
            </span>
            <input
              ref={searchRef}
              autoFocus
              placeholder="搜索剪贴板历史…"
              className="min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:opacity-60"
              style={{ color: "var(--text-primary)" }}
            />
          </div>
        </div>

        <div
          className="mx-3 mt-2 flex items-center gap-1 rounded-[10px] p-1"
          style={{ background: "var(--segment-track)" }}
        >
          {FILTERS.map((filter) => {
            const selected = filter.id === "all";
            return (
              <button
                key={filter.id}
                type="button"
                className="flex h-6 flex-1 items-center justify-center gap-1 rounded-lg border text-[11.5px]"
                style={{
                  background: selected ? "var(--segment-selected)" : "transparent",
                  borderColor: selected ? "var(--segment-selected-edge)" : "transparent",
                  color: selected ? "var(--text-primary)" : "var(--text-secondary)",
                  fontWeight: selected ? 600 : 400,
                }}
              >
                {filter.label}
                <span className="text-[10px] opacity-70">{filter.count}</span>
              </button>
            );
          })}
        </div>

        <div className="mt-2 min-h-0 flex-1 overflow-y-auto px-3 pb-2">
          <div className="flex flex-col">
            {MOCK_ROWS.map((row) => (
              <div key={row.id}>
                {row.pinned ? (
                  <div
                    className="px-1 pt-1 pb-1.5 text-[10.5px] font-semibold"
                    style={{ color: "var(--text-tertiary)" }}
                  >
                    置顶
                  </div>
                ) : null}
                <div
                  className="flex min-h-[50px] items-center gap-2.5 rounded-[10px] border px-3 py-2"
                  style={{
                    background: row.active ? "var(--selection)" : "var(--row-card)",
                    borderColor: row.active ? "var(--selection-edge)" : "var(--edge)",
                  }}
                >
                  <span
                    className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-[10px] font-semibold"
                    style={{ background: "var(--badge-bg)", color: "var(--badge-fg)" }}
                  >
                    {row.badge.slice(0, 1)}
                  </span>
                  <span
                    className="min-w-0 flex-1 text-[13px] leading-[1.35] break-all"
                    style={{
                      color: "var(--text-primary)",
                      display: "-webkit-box",
                      WebkitLineClamp: 2,
                      WebkitBoxOrient: "vertical",
                      overflow: "hidden",
                    }}
                  >
                    {row.preview}
                  </span>
                  <span
                    className="shrink-0 rounded-full px-1.5 py-0.5 text-[10px]"
                    style={{ background: "var(--badge-bg)", color: "var(--badge-fg)" }}
                  >
                    {row.badge}
                  </span>
                </div>
              </div>
            ))}
          </div>
        </div>

        <footer
          className="flex items-center justify-between border-t px-3 py-2 text-[11px]"
          style={{ borderColor: "var(--divider)", color: "var(--text-tertiary)" }}
        >
          <span>↑↓ 选择 · Enter 粘贴 · Esc 关闭</span>
          <span>
            {hotkeyLatency === null
              ? "Ctrl+Shift+F9 唤出"
              : `热键 ${hotkeyLatency.toFixed(0)} ms`}
          </span>
        </footer>
      </div>
    </div>
  );
}
