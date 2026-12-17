import { afterEach, describe, expect, it } from "vitest";
import { applyAppearance } from "../lib/theme";

afterEach(() => {
  const root = document.documentElement;
  root.removeAttribute("data-theme");
  root.removeAttribute("data-mica");
  root.removeAttribute("style");
});

describe("applyAppearance", () => {
  it("writes theme and mica markers for light mode", () => {
    applyAppearance({ dark: false, mica: true, accent: "#0067c0" });
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(document.documentElement.dataset.mica).toBe("on");
    expect(document.documentElement.style.getPropertyValue("--accent")).toBe(
      "rgb(0, 103, 192)",
    );
  });

  it("lightens the accent 40% in dark mode, matching ThemeManager.ApplyAccent", () => {
    applyAppearance({ dark: true, mica: false, accent: "#0067c0" });
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(document.documentElement.style.getPropertyValue("--accent")).toBe(
      "rgb(102, 163, 217)",
    );
    expect(document.documentElement.style.getPropertyValue("--selection")).toBe(
      "rgba(102, 163, 217, 0.2)",
    );
  });

  it("falls back to the default blue when the accent is unparseable", () => {
    applyAppearance({ dark: false, mica: false, accent: "not-a-color" });
    expect(document.documentElement.style.getPropertyValue("--accent")).toBe(
      "rgb(0, 103, 192)",
    );
  });
});
