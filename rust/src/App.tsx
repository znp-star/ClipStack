import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { Panel } from "./components/Panel";
import { PreviewTipWindow } from "./components/PreviewTipWindow";
import { ResizeHandles } from "./components/ResizeHandles";
import { api } from "./lib/ipc";
import { applyAppearance } from "./lib/theme";
import type { Appearance, SettingsDto } from "./lib/types";

function MainApp() {
  const [appearance, setAppearance] = useState<Appearance | null>(null);
  const [settings, setSettings] = useState<SettingsDto | null>(null);

  useEffect(() => {
    let cancelled = false;
    let attempts = 0;

    // Both windows can finish loading before `setup` has managed the app state; retry
    // briefly instead of leaving the panel blank on a rejected first invoke.
    const load = async () => {
      try {
        const [nextAppearance, nextSettings] = await Promise.all([
          api.appearance(),
          api.getSettings(),
        ]);
        if (cancelled) return;
        setAppearance(nextAppearance);
        setSettings(nextSettings);
      } catch (error) {
        if (!cancelled && attempts < 30) {
          attempts += 1;
          window.setTimeout(() => void load(), 50);
        } else {
          console.error(error);
        }
      }
    };
    void load();

    const offTheme = listen<Appearance>("theme://changed", (event) => {
      setAppearance(event.payload);
    });

    return () => {
      cancelled = true;
      void offTheme.then((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    if (!appearance) return;
    applyAppearance(appearance);
  }, [appearance]);

  if (!appearance || !settings) {
    return <div className="h-full w-full" style={{ background: "var(--surface)" }} />;
  }

  return (
    <div className="relative h-full w-full overflow-hidden">
      <ResizeHandles />
      <Panel appearance={appearance} settings={settings} />
    </div>
  );
}

export default function App() {
  let label = "";
  try {
    label = getCurrentWebviewWindow().label;
  } catch {
    // Plain browser preview (vite dev without Tauri).
  }
  return label === "preview" ? <PreviewTipWindow /> : <MainApp />;
}
