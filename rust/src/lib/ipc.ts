import { invoke } from "@tauri-apps/api/core";
import type {
  Appearance,
  FilterId,
  PasteResult,
  PreviewDto,
  SettingsDto,
  SettingsPatch,
  Snapshot,
  UpdateStatus,
} from "./types";

export const api = {
  appearance: () => invoke<Appearance>("appearance"),
  isPanelVisible: () => invoke<boolean>("is_panel_visible"),
  applyTheme: (dark: boolean) => invoke<Appearance>("apply_theme", { dark }),
  getSettings: () => invoke<SettingsDto>("get_settings"),
  saveSettings: (patch: SettingsPatch) =>
    invoke<SettingsDto>("save_settings", { patch }),
  openSettings: () => invoke<void>("open_settings"),
  getUpdateStatus: () => invoke<UpdateStatus>("get_update_status"),
  checkUpdate: () => invoke<UpdateStatus>("check_update"),
  downloadAndInstallUpdate: () =>
    invoke<void>("download_and_install_update"),
  getSnapshot: (query: string, filter: FilterId) =>
    invoke<Snapshot>("get_snapshot", { query, filter }),
  getItemPreview: (id: number) => invoke<PreviewDto>("get_item_preview", { id }),
  getItemText: (id: number) => invoke<string>("get_item_text", { id }),
  pasteItem: (id: number, plain: boolean) =>
    invoke<PasteResult>("paste_item", { id, plain }),
  pinItem: (id: number) => invoke<void>("pin_item", { id }),
  deleteItem: (id: number) => invoke<void>("delete_item", { id }),
  updateItemText: (id: number, text: string) =>
    invoke<void>("update_item_text", { id, text }),
  setPinnedExpanded: (expanded: boolean) =>
    invoke<void>("set_pinned_expanded", { expanded }),
  clearHistory: () => invoke<void>("clear_history"),
  setPaused: (paused: boolean) => invoke<boolean>("set_paused", { paused }),
  hidePanel: (returnFocus = false) =>
    invoke<void>("hide_panel", { returnFocus }),
  showPanel: () => invoke<void>("show_panel"),
  showPreviewTip: (id: number, anchorY: number) =>
    invoke<void>("show_preview_tip", { id, anchorY }),
  hidePreviewTip: () => invoke<void>("hide_preview_tip"),
  placePreview: (id: number, width: number, height: number) =>
    invoke<void>("place_preview", { id, width, height }),
  getActivePreview: () =>
    invoke<{ id: number; maxWidth: number } | null>("get_active_preview"),
};
