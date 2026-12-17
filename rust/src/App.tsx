import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Panel } from "./components/Panel";
import { ResizeHandles } from "./components/ResizeHandles";
import { api } from "./lib/ipc";
import { applyAppearance } from "./lib/theme";
import type { Appearance, SettingsDto } from "./lib/types";

export default function App() {
  const [appearance, setAppearance] = useState<Appearance | null>(null);
  const [settings, setSettings] = useState<SettingsDto | null>(null);

  useEffect(() => {
    Promise.all([api.appearance(), api.getSettings()])
      .then(([nextAppearance, nextSettings]) => {
        setAppearance(nextAppearance);
        setSettings(nextSettings);
      })
      .catch((error) => console.error(error));

    const offTheme = listen<Appearance>("theme://changed", (event) => {
      setAppearance(event.payload);
    });

    return () => {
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
