export type ClipKind = "text" | "image" | "file";
export type FilterId = "all" | "text" | "link" | "image" | "file" | "sensitive";

export type Appearance = {
  dark: boolean;
  mica: boolean;
  accent: string;
};

export type ItemSummary = {
  id: number;
  clipType: ClipKind;
  isLink: boolean;
  isPinned: boolean;
  isSensitive: boolean;
  preview: string;
  isPreviewTrimmed: boolean;
  thumbUrl: string | null;
  showPinnedHeader: boolean;
  showPinnedDivider: boolean;
};

export type Counts = {
  all: number;
  text: number;
  links: number;
  images: number;
  files: number;
  sensitive: number;
};

export type Snapshot = {
  revision: number;
  counts: Counts;
  pinnedCount: number;
  pinnedExpanded: boolean;
  items: ItemSummary[];
};

export type SettingsDto = {
  retentionDays: number;
  sensitiveTtlMinutes: number;
  theme: string;
  autostart: boolean;
  showPreviewTip: boolean;
  pinnedExpanded: boolean;
  hotkeys: Record<string, string>;
  paused: boolean;
  version: string;
};

export type PreviewDto = {
  text: string | null;
  imageBase64: string | null;
  imageUrl: string | null;
};

export type PasteResult = {
  outcome: "sent" | "copiedOnly" | "failed";
  reason: string | null;
};

export type StatusMessage = {
  message: string;
  warning: boolean;
};

export type UpdateStatus = {
  phase:
    | "idle"
    | "checking"
    | "upToDate"
    | "available"
    | "downloading"
    | "installing"
    | "error"
    | "unsupported";
  version: string | null;
  error: string | null;
  percent: number | null;
  currentVersion: string;
};

export type SettingsPatch = {
  retentionDays: number;
  sensitiveTtlMinutes: number;
  autostart: boolean;
  theme: string;
  showPreviewTip: boolean;
  hotkeys: Record<string, string>;
};

export type HotkeyActionId =
  | "showPanel"
  | "focusSearch"
  | "paste"
  | "pastePlain"
  | "delete"
  | "edit"
  | "pin"
  | "cycleFilter"
  | "clearHistory";
