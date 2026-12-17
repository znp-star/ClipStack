import type { Appearance } from "./types";

function parseHexColor(value: string): [number, number, number] | null {
  const hex = value.replace("#", "").trim();
  if (!/^[0-9a-fA-F]{6}$/.test(hex)) return null;
  return [
    Number.parseInt(hex.slice(0, 2), 16),
    Number.parseInt(hex.slice(2, 4), 16),
    Number.parseInt(hex.slice(4, 6), 16),
  ];
}

/** Mirrors ThemeManager.ApplyAccent from the WPF build: 40% towards white in dark mode. */
function lighten(channel: number): number {
  return Math.trunc(channel + (255 - channel) * 0.4);
}

export function applyAppearance(appearance: Appearance): void {
  const root = document.documentElement;
  root.dataset.theme = appearance.dark ? "dark" : "light";
  root.dataset.mica = appearance.mica ? "on" : "off";

  let [r, g, b] = parseHexColor(appearance.accent) ?? [0x00, 0x67, 0xc0];
  if (appearance.dark) {
    r = lighten(r);
    g = lighten(g);
    b = lighten(b);
  }

  const selection = appearance.dark ? 0x33 / 255 : 0x2e / 255;
  const selectionEdge = appearance.dark ? 0x66 / 255 : 0x40 / 255;
  const pinned = appearance.dark ? 0x1a / 255 : 0x0f / 255;

  root.style.setProperty("--accent", `rgb(${r}, ${g}, ${b})`);
  root.style.setProperty("--selection", `rgba(${r}, ${g}, ${b}, ${selection})`);
  root.style.setProperty(
    "--selection-edge",
    `rgba(${r}, ${g}, ${b}, ${selectionEdge})`,
  );
  root.style.setProperty("--pinned-row", `rgba(${r}, ${g}, ${b}, ${pinned})`);
}
