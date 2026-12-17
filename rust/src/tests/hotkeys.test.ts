import { describe, expect, it } from "vitest";
import { matchesHotkey, parseHotkey } from "../lib/hotkeys";

function keyEvent(init: KeyboardEventInit & { code?: string; key?: string }) {
  return new KeyboardEvent("keydown", init);
}

describe("hotkey parsing and matching", () => {
  it("parses default gestures into modifiers and key", () => {
    expect(parseHotkey("Ctrl+Shift+V")).toEqual({
      ctrl: true,
      shift: true,
      alt: false,
      meta: false,
      key: "V",
    });
    expect(parseHotkey("Enter")).toEqual({
      ctrl: false,
      shift: false,
      alt: false,
      meta: false,
      key: "Enter",
    });
  });

  it("rejects malformed text", () => {
    expect(parseHotkey("")).toBeNull();
    expect(parseHotkey(null)).toBeNull();
    expect(parseHotkey("Ctrl+A+B")).toBeNull();
    expect(parseHotkey("Ctrl+Shift")).toBeNull();
  });

  it("matches letters by physical code so Caps Lock does not break bindings", () => {
    const parsed = parseHotkey("Ctrl+Shift+V");
    expect(
      matchesHotkey(
        keyEvent({ ctrlKey: true, shiftKey: true, code: "KeyV", key: "V" }),
        parsed,
      ),
    ).toBe(true);
    expect(
      matchesHotkey(
        keyEvent({ ctrlKey: true, shiftKey: true, code: "KeyV", key: "v" }),
        parsed,
      ),
    ).toBe(true);
    expect(
      matchesHotkey(keyEvent({ ctrlKey: true, code: "KeyV", key: "v" }), parsed),
    ).toBe(false);
  });

  it("matches named keys and function keys", () => {
    const enter = parseHotkey("Enter");
    expect(matchesHotkey(keyEvent({ key: "Enter", code: "Enter" }), enter)).toBe(true);

    const f2 = parseHotkey("F2");
    expect(matchesHotkey(keyEvent({ key: "F2", code: "F2" }), f2)).toBe(true);
    expect(matchesHotkey(keyEvent({ key: "F3", code: "F3" }), f2)).toBe(false);
  });

  it("matches the full named-key table and punctuation codes", () => {
    const cases: Array<[string, string, string]> = [
      ["PageUp", "PageUp", "PageUp"],
      ["Backspace", "Backspace", "Backspace"],
      ["Delete", "Delete", "Delete"],
      ["Space", " ", "Space"],
      ["Semicolon", ";", "Semicolon"],
      ["Plus", "=", "Equal"],
      ["Tilde", "`", "Backquote"],
      ["LBracket", "[", "BracketLeft"],
      ["Quote", "'", "Quote"],
    ];
    for (const [settingName, key, code] of cases) {
      const parsed = parseHotkey(settingName);
      expect(parsed, settingName).not.toBeNull();
      expect(
        matchesHotkey(keyEvent({ key, code }), parsed),
        settingName,
      ).toBe(true);
    }
  });

  it("does not match when parsed is null", () => {
    expect(matchesHotkey(keyEvent({ key: "a", code: "KeyA" }), null)).toBe(false);
  });
});
