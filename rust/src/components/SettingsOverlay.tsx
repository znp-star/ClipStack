import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/ipc";
import {
  HOTKEY_ACTIONS,
  captureGesture,
  validateHotkeys,
} from "../lib/hotkeySettings";
import type { HotkeyActionId, SettingsDto } from "../lib/types";

type Props = {
  settings: SettingsDto;
  onClose: () => void;
  onSaved: (settings: SettingsDto) => void;
};

type Draft = {
  retentionDays: string;
  sensitiveTtlMinutes: string;
  autostart: boolean;
  theme: string;
  showPreviewTip: boolean;
  hotkeys: Record<string, string>;
};

function normalizeTheme(theme: string): string {
  return theme === "light" || theme === "dark" ? theme : "system";
}

function parseBoundedInt(text: string, min: number, max: number): number | null {
  const trimmed = text.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number.parseInt(trimmed, 10);
  return value >= min && value <= max ? value : null;
}

function sectionHeader(text: string) {
  return (
    <div
      className="mt-3.5 mb-1.5 text-[12px] font-semibold first:mt-0"
      style={{ color: "var(--text-secondary)" }}
    >
      {text}
    </div>
  );
}

export function SettingsOverlay({ settings, onClose, onSaved }: Props) {
  const [draft, setDraft] = useState<Draft>(() => ({
    retentionDays: String(settings.retentionDays),
    sensitiveTtlMinutes: String(settings.sensitiveTtlMinutes),
    autostart: settings.autostart,
    theme: normalizeTheme(settings.theme),
    showPreviewTip: settings.showPreviewTip,
    hotkeys: Object.fromEntries(
      HOTKEY_ACTIONS.map((action) => [
        action.id,
        settings.hotkeys[action.id] ?? action.defaultText,
      ]),
    ),
  }));

  const [fieldErrors, setFieldErrors] = useState<{ retention?: string; ttl?: string }>({});
  const [hotkeyErrors, setHotkeyErrors] = useState<Record<string, string>>({});
  const [message, setMessage] = useState<string | null>(null);
  const [warning, setWarning] = useState(false);
  const [recording, setRecording] = useState<HotkeyActionId | null>(null);
  const recordingRef = useRef<HotkeyActionId | null>(null);
  recordingRef.current = recording;
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const setHotkey = useCallback((id: HotkeyActionId, value: string) => {
    setDraft((current) => ({
      ...current,
      hotkeys: { ...current.hotkeys, [id]: value },
    }));
    setHotkeyErrors((current) => {
      if (!(id in current)) return current;
      const next = { ...current };
      delete next[id];
      return next;
    });
  }, []);

  // The dialog captures the next keystroke globally while a key cap is recording.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        const active = recordingRef.current;
        if (active) {
          setRecording(null);
        } else {
          onCloseRef.current();
        }
        return;
      }

      const active = recordingRef.current;
      if (!active) return;

      event.preventDefault();
      event.stopPropagation();
      const result = captureGesture(event);
      if (result.kind === "ignore") return;
      if (result.kind === "clear") {
        setHotkey(active, "");
        setRecording(null);
        return;
      }
      if (result.kind === "error") {
        setHotkeyErrors((current) => ({ ...current, [active]: result.message }));
        setRecording(null);
        return;
      }
      setHotkey(active, result.text);
      setRecording(null);
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [setHotkey]);

  const resetHotkeys = () => {
    const defaults: Record<string, string> = {};
    for (const action of HOTKEY_ACTIONS) {
      defaults[action.id] = action.defaultText;
    }
    setDraft((current) => ({ ...current, hotkeys: defaults }));
    setHotkeyErrors({});
    setRecording(null);
    setMessage("已恢复默认快捷键，点「保存」后生效。");
    setWarning(false);
  };

  const save = async () => {
    setMessage(null);
    setWarning(false);

    const days = parseBoundedInt(draft.retentionDays, 1, 30);
    const ttl = parseBoundedInt(draft.sensitiveTtlMinutes, 1, 60);
    const nextFieldErrors: { retention?: string; ttl?: string } = {};
    if (days === null) nextFieldErrors.retention = "请填 1–30 之间的整数";
    if (ttl === null) nextFieldErrors.ttl = "请填 1–60 之间的整数";
    setFieldErrors(nextFieldErrors);
    if (days === null || ttl === null) return;

    const errors = validateHotkeys(draft.hotkeys);
    setHotkeyErrors(errors);
    if (Object.keys(errors).length > 0) {
      setMessage("快捷键有冲突或不合格，请先修正标红的那几行。");
      setWarning(true);
      return;
    }

    try {
      const saved = await api.saveSettings({
        retentionDays: days,
        sensitiveTtlMinutes: ttl,
        autostart: draft.autostart,
        theme: draft.theme,
        showPreviewTip: draft.showPreviewTip,
        hotkeys: draft.hotkeys,
      });
      onSaved(saved);
    } catch (error) {
      const text = typeof error === "string" ? error : String(error);
      if (text.includes("占用")) {
        setHotkeyErrors((current) => ({ ...current, showPanel: text }));
        setMessage("全局快捷键没能注册，换一个再试。");
      } else {
        setMessage(text);
      }
      setWarning(true);
    }
  };

  const themeOptions = useMemo(
    () => [
      { value: "system", label: "跟随系统" },
      { value: "light", label: "浅色" },
      { value: "dark", label: "深色" },
    ],
    [],
  );

  return (
    <div
      className="absolute inset-0 z-40 flex flex-col"
      style={{ background: "var(--surface)", color: "var(--text-primary)" }}
      onMouseDownCapture={() => {
        if (recordingRef.current) setRecording(null);
      }}
    >
      <div className="flex shrink-0 items-center justify-between px-3.5 pt-2.5 pb-1.5">
        <span className="text-[13px] font-semibold">设置</span>
        <span className="text-[10.5px]" style={{ color: "var(--text-tertiary)" }}>
          Esc 取消
        </span>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-3.5 pb-2">
        {sectionHeader("历史")}
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0">
            <div className="text-[13px]">保留天数</div>
            <div className="text-[11px]" style={{ color: "var(--text-tertiary)" }}>
              1–30 天；置顶条目不受清理影响
            </div>
            {fieldErrors.retention ? (
              <div className="text-[11px]" style={{ color: "var(--warning)" }}>
                {fieldErrors.retention}
              </div>
            ) : null}
          </div>
          <input
            aria-label="保留天数"
            value={draft.retentionDays}
            onChange={(event) =>
              setDraft((current) => ({ ...current, retentionDays: event.target.value }))
            }
            inputMode="numeric"
            className="h-7 w-16 shrink-0 rounded-md border px-1.5 text-right text-[13px] outline-none"
            style={{
              background: "var(--row-card)",
              borderColor: "var(--edge)",
              color: "var(--text-primary)",
            }}
          />
        </div>

        {sectionHeader("敏感内容")}
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0">
            <div className="text-[13px]">内存保留分钟</div>
            <div className="text-[11px]" style={{ color: "var(--text-tertiary)" }}>
              1–60 分钟；这类内容从不写入磁盘
            </div>
            {fieldErrors.ttl ? (
              <div className="text-[11px]" style={{ color: "var(--warning)" }}>
                {fieldErrors.ttl}
              </div>
            ) : null}
          </div>
          <input
            aria-label="内存保留分钟"
            value={draft.sensitiveTtlMinutes}
            onChange={(event) =>
              setDraft((current) => ({
                ...current,
                sensitiveTtlMinutes: event.target.value,
              }))
            }
            inputMode="numeric"
            className="h-7 w-16 shrink-0 rounded-md border px-1.5 text-right text-[13px] outline-none"
            style={{
              background: "var(--row-card)",
              borderColor: "var(--edge)",
              color: "var(--text-primary)",
            }}
          />
        </div>

        {sectionHeader("启动")}
        <label className="flex items-center gap-2 text-[13px]">
          <input
            type="checkbox"
            checked={draft.autostart}
            onChange={(event) =>
              setDraft((current) => ({ ...current, autostart: event.target.checked }))
            }
            style={{ accentColor: "var(--accent)" }}
          />
          开机自启（以 --silent 启动，不弹面板）
        </label>

        {sectionHeader("外观")}
        <div className="flex items-center gap-4 text-[13px]">
          {themeOptions.map((option) => (
            <label key={option.value} className="flex items-center gap-1.5">
              <input
                type="radio"
                name="clipstack-theme"
                checked={draft.theme === option.value}
                onChange={() =>
                  setDraft((current) => ({ ...current, theme: option.value }))
                }
                style={{ accentColor: "var(--accent)" }}
              />
              {option.label}
            </label>
          ))}
        </div>

        {sectionHeader("面板")}
        <label className="flex items-center gap-2 text-[13px]">
          <input
            type="checkbox"
            checked={draft.showPreviewTip}
            onChange={(event) =>
              setDraft((current) => ({
                ...current,
                showPreviewTip: event.target.checked,
              }))
            }
            style={{ accentColor: "var(--accent)" }}
          />
          悬停或选中条目时显示预览浮层
        </label>
        <div className="mt-1 text-[11px]" style={{ color: "var(--text-tertiary)" }}>
          图片条目展开成大图；超过两行的文本展开全文。浮层出现在面板外侧。
        </div>

        <div className="mt-3.5 mb-1 text-[12px] font-semibold" style={{ color: "var(--text-secondary)" }}>
          快捷键
        </div>
        <div className="mb-1.5 text-[11px]" style={{ color: "var(--text-tertiary)" }}>
          点一下键位框再按键即可改绑；Esc 取消，Backspace 清空。全局动作至少要带一个修饰键。Win
          组合键被系统占用（Win+V 永远是系统剪贴板），录不到。
        </div>

        <div className="flex flex-col">
          {HOTKEY_ACTIONS.map((action) => {
            const error = hotkeyErrors[action.id];
            const isRecording = recording === action.id;
            const value = draft.hotkeys[action.id] ?? "";
            return (
              <div key={action.id} className="flex items-start justify-between gap-2 py-1">
                <div className="min-w-0 pt-0.5">
                  <div className="flex items-baseline gap-2 text-[13px]">
                    <span>{action.label}</span>
                    <span className="text-[11px]" style={{ color: "var(--text-tertiary)" }}>
                      {action.scope}
                    </span>
                  </div>
                  {error ? (
                    <div className="mt-0.5 text-[11px]" style={{ color: "var(--warning)" }}>
                      {error}
                    </div>
                  ) : null}
                </div>
                <button
                  type="button"
                  aria-label={action.label}
                  title={action.label}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => {
                    setRecording((current) => (current === action.id ? null : action.id));
                    setHotkeyErrors((current) => {
                      const next = { ...current };
                      delete next[action.id];
                      return next;
                    });
                  }}
                  className="h-[28px] w-[132px] shrink-0 rounded-[5px] border px-2 text-center text-[12px]"
                  style={{
                    background: "var(--row-card)",
                    borderColor: isRecording ? "var(--accent)" : "var(--edge)",
                    color: isRecording ? "var(--accent)" : "var(--text-primary)",
                  }}
                >
                  {isRecording ? "请按键…" : value.trim() ? value : "未设置"}
                </button>
              </div>
            );
          })}
        </div>
      </div>

      {message ? (
        <div
          className="mx-3.5 mb-1 shrink-0 text-[11px] leading-[1.4]"
          style={{ color: warning ? "var(--warning)" : "var(--text-secondary)" }}
        >
          {message}
        </div>
      ) : null}

      <div
        className="flex shrink-0 items-center justify-end gap-2 border-t px-3.5 py-2.5"
        style={{ borderColor: "var(--divider)" }}
      >
        <button
          type="button"
          title="只恢复 9 个快捷键，其他设置不变"
          onMouseDown={(event) => event.preventDefault()}
          onClick={resetHotkeys}
          className="h-7 rounded-md px-2.5 text-[11.5px]"
          style={{ background: "var(--badge-bg)", color: "var(--text-primary)" }}
        >
          快捷键恢复默认
        </button>
        <button
          type="button"
          onMouseDown={(event) => event.preventDefault()}
          onClick={onClose}
          className="h-7 rounded-md px-3 text-[11.5px]"
          style={{ background: "var(--badge-bg)", color: "var(--text-primary)" }}
        >
          取消
        </button>
        <button
          type="button"
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => void save()}
          className="h-7 rounded-md px-3 text-[11.5px] font-semibold text-white"
          style={{ background: "var(--accent)" }}
        >
          保存
        </button>
      </div>
    </div>
  );
}
