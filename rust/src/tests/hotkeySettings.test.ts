import { describe, expect, it } from "vitest";
import {
  HOTKEY_ACTIONS,
  captureGesture,
  validateHotkeys,
} from "../lib/hotkeySettings";

function defaults(): Record<string, string> {
  return Object.fromEntries(HOTKEY_ACTIONS.map((action) => [action.id, action.defaultText]));
}

function key(init: KeyboardEventInit & { code?: string; key: string }) {
  return new KeyboardEvent("keydown", init);
}

describe("settings hotkey validation", () => {
  it("accepts the default table", () => {
    expect(validateHotkeys(defaults())).toEqual({});
  });

  it("reports duplicates on both rows", () => {
    const table = defaults();
    table.pin = table.paste;
    const errors = validateHotkeys(table);
    expect(errors.pin).toContain("粘贴");
    expect(errors.paste).toContain("置顶");
  });

  it("requires a modifier for the global action", () => {
    const table = defaults();
    table.showPanel = "V";
    expect(validateHotkeys(table).showPanel).toBe(
      "全局快捷键至少要带 Ctrl / Alt / Shift / Win 之一",
    );
  });

  it("rejects empty and malformed bindings", () => {
    const table = defaults();
    table.edit = "";
    table.pastePlain = "Ctrl+NotAKey";
    const errors = validateHotkeys(table);
    expect(errors.edit).toBe("请按下一个快捷键");
    expect(errors.pastePlain).toBe("快捷键格式无效");
  });
});

describe("recording a gesture", () => {
  it("formats modifiers and the physical key name", () => {
    expect(
      captureGesture(key({ key: "V", code: "KeyV", ctrlKey: true, shiftKey: true })),
    ).toEqual({ kind: "gesture", text: "Ctrl+Shift+V" });
    expect(captureGesture(key({ key: "F2", code: "F2" }))).toEqual({
      kind: "gesture",
      text: "F2",
    });
    expect(captureGesture(key({ key: "Tab", code: "Tab", ctrlKey: true }))).toEqual({
      kind: "gesture",
      text: "Ctrl+Tab",
    });
  });

  it("clears on bare Backspace and ignores modifier presses", () => {
    expect(captureGesture(key({ key: "Backspace", code: "Backspace" }))).toEqual({
      kind: "clear",
    });
    expect(captureGesture(key({ key: "Control", code: "ControlLeft", ctrlKey: true }))).toEqual({
      kind: "ignore",
    });
  });

  it("rejects the Windows key", () => {
    expect(captureGesture(key({ key: "Meta", code: "MetaLeft", metaKey: true }))).toEqual({
      kind: "error",
      message: "Win 组合键被系统占用，请改用 Ctrl / Alt / Shift",
    });
  });
});
