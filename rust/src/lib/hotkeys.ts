/**
 * Matches the settings-file notation ("Ctrl+Shift+V", "Enter", "F2") against DOM keyboard
 * events. Letters and digits match on `event.code` so Caps Lock and layout shifts do not
 * break bindings; named keys fall back to `event.key` / `event.code`.
 */
export type ParsedHotkey = {
  ctrl: boolean;
  shift: boolean;
  alt: boolean;
  meta: boolean;
  key: string;
};

const NAMED_KEYS: Record<string, string[]> = {
  backspace: ["Backspace"],
  tab: ["Tab"],
  enter: ["Enter", "NumpadEnter"],
  esc: ["Escape"],
  escape: ["Escape"],
  space: ["Space", " "],
  pageup: ["PageUp"],
  pagedown: ["PageDown"],
  end: ["End"],
  home: ["Home"],
  left: ["ArrowLeft"],
  up: ["ArrowUp"],
  right: ["ArrowRight"],
  down: ["ArrowDown"],
  insert: ["Insert"],
  delete: ["Delete"],
  lwin: ["MetaLeft", "OSLeft"],
  rwin: ["MetaRight", "OSRight"],
  nummultiply: ["NumpadMultiply"],
  numadd: ["NumpadAdd"],
  numsubtract: ["NumpadSubtract"],
  numdecimal: ["NumpadDecimal"],
  numdivide: ["NumpadDivide"],
  semicolon: ["Semicolon", ";"],
  plus: ["Equal", "NumpadAdd", "+"],
  comma: ["Comma", ","],
  minus: ["Minus", "NumpadSubtract", "-"],
  period: ["Period", "."],
  slash: ["Slash", "/"],
  tilde: ["Backquote", "`"],
  lbracket: ["BracketLeft", "["],
  backslash: ["Backslash", "\\"],
  rbracket: ["BracketRight", "]"],
  quote: ["Quote", "'"],
};

export function parseHotkey(text: string | undefined | null): ParsedHotkey | null {
  if (!text) return null;
  const tokens = text
    .split("+")
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
  if (tokens.length === 0) return null;

  const parsed: ParsedHotkey = {
    ctrl: false,
    shift: false,
    alt: false,
    meta: false,
    key: "",
  };

  for (const token of tokens) {
    switch (token.toLowerCase()) {
      case "ctrl":
      case "control":
        parsed.ctrl = true;
        break;
      case "shift":
        parsed.shift = true;
        break;
      case "alt":
        parsed.alt = true;
        break;
      case "win":
      case "windows":
        parsed.meta = true;
        break;
      default:
        if (parsed.key) return null;
        parsed.key = token;
    }
  }

  if (!parsed.key) return null;
  const key = parsed.key;
  const validKey =
    /^[A-Za-z]$/.test(key) ||
    /^[0-9]$/.test(key) ||
    /^F([1-9]|1[0-9]|2[0-4])$/i.test(key) ||
    key.toLowerCase() in NAMED_KEYS;
  return validKey ? parsed : null;
}

export function matchesHotkey(event: KeyboardEvent, parsed: ParsedHotkey | null): boolean {
  if (!parsed) return false;
  if (
    event.ctrlKey !== parsed.ctrl ||
    event.shiftKey !== parsed.shift ||
    event.altKey !== parsed.alt ||
    event.metaKey !== parsed.meta
  ) {
    return false;
  }

  const key = parsed.key;
  const upper = key.toUpperCase();

  if (/^[A-Z]$/.test(upper)) {
    return event.code === `Key${upper}` || event.key.toUpperCase() === upper;
  }
  if (/^[0-9]$/.test(key)) {
    return (
      event.code === `Digit${key}` ||
      event.code === `Numpad${key}` ||
      event.key === key
    );
  }
  if (/^F([1-9]|1[0-9]|2[0-4])$/i.test(key)) {
    return event.code === upper || event.key.toUpperCase() === upper;
  }

  const candidates = NAMED_KEYS[key.toLowerCase()];
  if (candidates) {
    return candidates.includes(event.code) || candidates.includes(event.key);
  }

  return event.key.toLowerCase() === key.toLowerCase();
}

/** Formats the hint label shown in the footer. */
export function hotkeyLabel(text: string | undefined | null, fallback = "—"): string {
  return text && text.trim() ? text : fallback;
}
