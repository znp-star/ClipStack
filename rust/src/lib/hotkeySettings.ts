import { parseHotkey, type ParsedHotkey } from "./hotkeys";
import type { HotkeyActionId } from "./types";

export type HotkeyActionMeta = {
  id: HotkeyActionId;
  label: string;
  scope: "全局" | "面板";
  defaultText: string;
};

/** Same order as the WPF `Hotkeys.All` table and the settings window rows. */
export const HOTKEY_ACTIONS: HotkeyActionMeta[] = [
  { id: "showPanel", label: "唤出面板", scope: "全局", defaultText: "Ctrl+Shift+V" },
  { id: "focusSearch", label: "聚焦搜索", scope: "面板", defaultText: "Ctrl+F" },
  { id: "paste", label: "粘贴", scope: "面板", defaultText: "Enter" },
  { id: "pastePlain", label: "粘贴为纯文本", scope: "面板", defaultText: "Ctrl+Enter" },
  { id: "delete", label: "删除条目", scope: "面板", defaultText: "Delete" },
  { id: "edit", label: "编辑条目", scope: "面板", defaultText: "F2" },
  { id: "pin", label: "置顶 / 取消置顶", scope: "面板", defaultText: "Ctrl+P" },
  { id: "cycleFilter", label: "切换过滤条", scope: "面板", defaultText: "Ctrl+Tab" },
  { id: "clearHistory", label: "清空历史", scope: "面板", defaultText: "Ctrl+Shift+Delete" },
];

const LABEL_BY_ID: Record<HotkeyActionId, string> = Object.fromEntries(
  HOTKEY_ACTIONS.map((action) => [action.id, action.label]),
) as Record<HotkeyActionId, string>;

const KEY_NAME_BY_CODE: Record<string, string> = {
  Backspace: "Backspace",
  Tab: "Tab",
  Enter: "Enter",
  NumpadEnter: "Enter",
  Escape: "Esc",
  Space: "Space",
  PageUp: "PageUp",
  PageDown: "PageDown",
  End: "End",
  Home: "Home",
  ArrowLeft: "Left",
  ArrowUp: "Up",
  ArrowRight: "Right",
  ArrowDown: "Down",
  Insert: "Insert",
  Delete: "Delete",
  NumpadMultiply: "NumMultiply",
  NumpadAdd: "NumAdd",
  NumpadSubtract: "NumSubtract",
  NumpadDecimal: "NumDecimal",
  NumpadDivide: "NumDivide",
  Semicolon: "Semicolon",
  Equal: "Plus",
  Comma: "Comma",
  Minus: "Minus",
  Period: "Period",
  Slash: "Slash",
  Backquote: "Tilde",
  BracketLeft: "LBracket",
  Backslash: "Backslash",
  BracketRight: "RBracket",
  Quote: "Quote",
  MetaLeft: "LWin",
  OSLeft: "LWin",
  MetaRight: "RWin",
  OSRight: "RWin",
};

export type CaptureResult =
  | { kind: "ignore" }
  | { kind: "clear" }
  | { kind: "error"; message: string }
  | { kind: "gesture"; text: string };

/** Translates the next keydown into the canonical settings notation ("Ctrl+Shift+V"). */
export function captureGesture(event: KeyboardEvent): CaptureResult {
  const key = event.key;
  if (["Control", "Shift", "Alt", "AltGraph", "Meta", "OS"].includes(key)) {
    if (key === "Meta" || key === "OS") {
      return { kind: "error", message: "Win 组合键被系统占用，请改用 Ctrl / Alt / Shift" };
    }
    return { kind: "ignore" };
  }
  if (event.metaKey || /^Meta|^OS/.test(event.code)) {
    return { kind: "error", message: "Win 组合键被系统占用，请改用 Ctrl / Alt / Shift" };
  }

  let name: string | null = null;
  if (/^Key[A-Z]$/.test(event.code)) {
    name = event.code.slice(3);
  } else if (/^Digit[0-9]$/.test(event.code)) {
    name = event.code.slice(5);
  } else if (/^Numpad[0-9]$/.test(event.code)) {
    name = event.code.slice(6);
  } else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(event.code)) {
    name = event.code;
  } else if (KEY_NAME_BY_CODE[event.code]) {
    name = KEY_NAME_BY_CODE[event.code];
  } else if (/^[a-zA-Z]$/.test(key)) {
    name = key.toUpperCase();
  } else if (/^[0-9]$/.test(key)) {
    name = key;
  }

  if (!name) return { kind: "ignore" };

  // Backspace clears the box; Delete stays bindable because it is a default binding.
  if (name === "Backspace" && !event.ctrlKey && !event.shiftKey && !event.altKey) {
    return { kind: "clear" };
  }

  const parts: string[] = [];
  if (event.ctrlKey) parts.push("Ctrl");
  if (event.shiftKey) parts.push("Shift");
  if (event.altKey) parts.push("Alt");
  parts.push(name);
  return { kind: "gesture", text: parts.join("+") };
}

function sameParsed(a: ParsedHotkey, b: ParsedHotkey): boolean {
  return (
    a.ctrl === b.ctrl &&
    a.shift === b.shift &&
    a.alt === b.alt &&
    a.meta === b.meta &&
    a.key.toLowerCase() === b.key.toLowerCase()
  );
}

const MODIFIER_KEY_NAMES = new Set(["lwin", "rwin", "shift", "ctrl", "control", "alt", "win", "windows"]);

/** Mirrors `Hotkeys.TryValidate` for every row; returns errors keyed by action id. */
export function validateHotkeys(hotkeys: Record<string, string>): Record<string, string> {
  const errors: Record<string, string> = {};
  const parsed: Partial<Record<HotkeyActionId, ParsedHotkey>> = {};

  for (const action of HOTKEY_ACTIONS) {
    const text = (hotkeys[action.id] ?? "").trim();
    if (!text) {
      errors[action.id] = "请按下一个快捷键";
      continue;
    }
    const gesture = parseHotkey(text);
    if (!gesture) {
      errors[action.id] = "快捷键格式无效";
      continue;
    }
    parsed[action.id] = gesture;

    if (MODIFIER_KEY_NAMES.has(gesture.key.toLowerCase())) {
      errors[action.id] = "需要同时按一个非修饰键";
    } else if (
      action.id === "showPanel" &&
      !gesture.ctrl &&
      !gesture.shift &&
      !gesture.alt &&
      !gesture.meta
    ) {
      errors[action.id] = "全局快捷键至少要带 Ctrl / Alt / Shift / Win 之一";
    }
  }

  for (const action of HOTKEY_ACTIONS) {
    if (errors[action.id]) continue;
    const gesture = parsed[action.id];
    if (!gesture) continue;
    for (const other of HOTKEY_ACTIONS) {
      if (other.id === action.id) continue;
      const otherGesture = parsed[other.id];
      if (otherGesture && sameParsed(gesture, otherGesture)) {
        errors[action.id] = `与「${LABEL_BY_ID[other.id]}」重复`;
        break;
      }
    }
  }

  return errors;
}
