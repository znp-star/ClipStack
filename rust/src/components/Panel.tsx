import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { cursorPosition, getCurrentWindow } from "@tauri-apps/api/window";
import { api } from "../lib/ipc";
import { matchesHotkey, parseHotkey, type ParsedHotkey } from "../lib/hotkeys";
import type {
  Appearance,
  FilterId,
  HotkeyActionId,
  ItemSummary,
  SettingsDto,
  Snapshot,
  StatusMessage,
  UpdateStatus,
} from "../lib/types";
import { ConfirmOverlay } from "./ConfirmOverlay";
import { EditOverlay } from "./EditOverlay";
import { FilterTabs } from "./FilterTabs";
import { ItemList } from "./ItemList";
import { SearchBar } from "./SearchBar";
import { SettingsOverlay } from "./SettingsOverlay";
import { UpdateOverlay } from "./UpdateOverlay";

const FILTER_ORDER: FilterId[] = ["all", "text", "link", "image", "file", "sensitive"];
const ACTION_IDS: HotkeyActionId[] = [
  "focusSearch",
  "paste",
  "pastePlain",
  "delete",
  "edit",
  "pin",
  "cycleFilter",
  "clearHistory",
];
const SEARCH_DEBOUNCE_MS = 120;
const PAGE_ROWS = 6;

type SelectionMode =
  | { mode: "preserve" }
  | { mode: "top" }
  | { mode: "id"; id: number }
  | { mode: "index"; index: number }
  | { mode: "pinnedOrFirst" };

type EditState = { id: number; text: string };

function friendlyError(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

function defaultTopIndex(snapshot: Snapshot): number {
  if (snapshot.pinnedExpanded) {
    const index = snapshot.items.findIndex((item) => item.isPinned);
    if (index >= 0) return index;
  }
  return 0;
}

type Props = {
  appearance: Appearance;
  settings: SettingsDto;
  updateStatus: UpdateStatus | null;
  onSettingsChanged: (settings: SettingsDto) => void;
  onDismissUpdate: () => void;
};

export function Panel({
  appearance,
  settings,
  updateStatus,
  onSettingsChanged,
  onDismissUpdate,
}: Props) {
  const inputRef = useRef<HTMLInputElement>(null);
  const fetchSeqRef = useRef(0);
  const debounceRef = useRef<number | null>(null);
  const composingRef = useRef(false);
  const pointerAnchorRef = useRef<{ x: number; y: number } | null>(null);
  const pointerArmedRef = useRef(false);
  const lastPointerRef = useRef<{ x: number; y: number } | null>(null);
  const lastScrollRef = useRef(0);
  const tipIdRef = useRef<number | null>(null);
  const tipTimerRef = useRef<number | null>(null);
  const tipPendingIdRef = useRef<number | null>(null);
  const lastTipKeyRef = useRef<string | null>(null);
  const tipNeedsRef = useRef<Map<number, boolean>>(new Map());
  const hideTipRef = useRef<() => void>(() => {});

  const clearTipTimer = useCallback(() => {
    if (tipTimerRef.current !== null) {
      window.clearTimeout(tipTimerRef.current);
      tipTimerRef.current = null;
    }
    tipPendingIdRef.current = null;
  }, []);

  const resetTipState = useCallback(() => {
    clearTipTimer();
    tipIdRef.current = null;
    lastTipKeyRef.current = null;
  }, [clearTipTimer]);

  const hideTip = useCallback(() => {
    const hadTip = tipIdRef.current !== null;
    resetTipState();
    if (hadTip) {
      void api.hidePreviewTip().catch(() => {});
    }
  }, [resetTipState]);
  hideTipRef.current = hideTip;

  const [query, setQueryState] = useState("");
  const queryRef = useRef("");
  const setQuery = useCallback((value: string) => {
    queryRef.current = value;
    setQueryState(value);
  }, []);

  const [filter, setFilterState] = useState<FilterId>("all");
  const filterRef = useRef<FilterId>("all");
  const setFilter = useCallback((value: FilterId) => {
    filterRef.current = value;
    setFilterState(value);
  }, []);

  const [snapshot, setSnapshotState] = useState<Snapshot | null>(null);
  const snapshotRef = useRef<Snapshot | null>(null);
  const activeIndexRef = useRef(0);
  const [activeIndex, setActiveIndexState] = useState(0);
  const [scrollTick, setScrollTick] = useState(0);

  const [status, setStatus] = useState<StatusMessage | null>(null);
  const [editState, setEditState] = useState<EditState | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [moreHintsOpen, setMoreHintsOpen] = useState(false);

  const applySnapshot = useCallback((next: Snapshot | null) => {
    snapshotRef.current = next;
    setSnapshotState(next);
  }, []);

  const loadSnapshot = useCallback(
    async (q: string, f: FilterId, selection: SelectionMode): Promise<Snapshot | null> => {
      const seq = ++fetchSeqRef.current;
      try {
        const next = await api.getSnapshot(q, f);
        if (seq !== fetchSeqRef.current) return null;

        const previousItem = snapshotRef.current?.items[activeIndexRef.current] ?? null;
        applySnapshot(next);
        hideTipRef.current();

        let nextIndex = 0;
        const items = next.items;
        if (items.length > 0) {
          switch (selection.mode) {
            case "id":
              nextIndex = items.findIndex((item) => item.id === selection.id);
              break;
            case "preserve":
              nextIndex =
                previousItem === null
                  ? 0
                  : items.findIndex((item) => item.id === previousItem.id);
              break;
            case "index":
              nextIndex = selection.index;
              break;
            case "pinnedOrFirst": {
              const pinned = items.findIndex((item) => item.isPinned);
              nextIndex = pinned >= 0 ? pinned : 0;
              break;
            }
            case "top":
              nextIndex = defaultTopIndex(next);
              break;
          }
          nextIndex = Math.min(Math.max(nextIndex, 0), items.length - 1);
        }

        activeIndexRef.current = nextIndex;
        setActiveIndexState(nextIndex);
        setScrollTick((tick) => tick + 1);
        return next;
      } catch (error) {
        if (seq === fetchSeqRef.current) {
          setStatus({ message: friendlyError(error), warning: true });
        }
        return null;
      }
    },
    [applySnapshot],
  );

  const currentItem = useCallback((): ItemSummary | null => {
    const snap = snapshotRef.current;
    if (!snap) return null;
    return snap.items[activeIndexRef.current] ?? null;
  }, []);

  const setSelection = useCallback(
    (index: number, scroll: boolean) => {
      const items = snapshotRef.current?.items ?? [];
      if (items.length === 0) return;
      const clamped = Math.min(Math.max(index, 0), items.length - 1);
      if (clamped === activeIndexRef.current && !scroll) return;
      activeIndexRef.current = clamped;
      setActiveIndexState(clamped);
      if (scroll) setScrollTick((tick) => tick + 1);
      hideTip();
    },
    [hideTip],
  );

  // The panel pops open under the pointer, so the row under the cursor must not steal the
  // remembered landing row until the hand actually moves at least 4 DIP.
  const resetPointerAnchor = useCallback(async () => {
    pointerArmedRef.current = false;
    try {
      const [cursor, outer, scale] = await Promise.all([
        cursorPosition(),
        getCurrentWindow().outerPosition(),
        getCurrentWindow().scaleFactor(),
      ]);
      const factor = scale > 0 ? scale : 1;
      pointerAnchorRef.current = {
        x: (cursor.x - outer.x) / factor,
        y: (cursor.y - outer.y) / factor,
      };
    } catch {
      pointerAnchorRef.current = lastPointerRef.current;
    }
  }, []);

  const needsTip = useCallback(
    (item: ItemSummary): boolean => {
      if (!settings.showPreviewTip) return false;
      const measured = tipNeedsRef.current.get(item.id);
      if (measured !== undefined) return measured;
      return item.thumbUrl !== null || item.isPreviewTrimmed || item.preview.length > 30;
    },
    [settings.showPreviewTip],
  );

  const showTipNow = useCallback(
    (item: ItemSummary, anchorY: number) => {
      if (!settings.showPreviewTip) {
        hideTip();
        return;
      }
      const key = `${item.id}:${Math.round(anchorY)}`;
      if (tipIdRef.current === item.id && lastTipKeyRef.current === key) return;
      tipIdRef.current = item.id;
      lastTipKeyRef.current = key;
      void api.showPreviewTip(item.id, anchorY).catch(() => {});
    },
    [settings.showPreviewTip, hideTip],
  );

  const scheduleHoverTip = useCallback(
    (item: ItemSummary, anchorY: number) => {
      if (!settings.showPreviewTip) {
        hideTip();
        return;
      }
      if (!needsTip(item)) {
        hideTip();
        return;
      }
      if (tipIdRef.current === item.id && tipTimerRef.current === null) return;
      if (tipPendingIdRef.current === item.id && tipTimerRef.current !== null) return;

      clearTipTimer();
      tipPendingIdRef.current = item.id;
      tipTimerRef.current = window.setTimeout(() => {
        tipTimerRef.current = null;
        tipPendingIdRef.current = null;
        showTipNow(item, anchorY);
      }, 280);
    },
    [clearTipTimer, hideTip, needsTip, settings.showPreviewTip, showTipNow],
  );

  const handleRowHover = useCallback(
    (index: number, anchorY: number) => {
      if (!pointerArmedRef.current) {
        const last = lastPointerRef.current;
        const anchor = pointerAnchorRef.current;
        if (!last || !anchor) return;
        if (Math.abs(last.x - anchor.x) < 4 && Math.abs(last.y - anchor.y) < 4) {
          return;
        }
        pointerArmedRef.current = true;
      }
      // Scrolling drags rows under a stationary pointer; neither selection nor a tip chases it.
      if (performance.now() - lastScrollRef.current < 150) return;

      const item = snapshotRef.current?.items[index];
      if (!item) return;

      if (index !== activeIndexRef.current) {
        activeIndexRef.current = index;
        setActiveIndexState(index);
        hideTip();
      }
      scheduleHoverTip(item, anchorY);
    },
    [hideTip, scheduleHoverTip],
  );

  const handleTipNeed = useCallback((id: number, needs: boolean) => {
    tipNeedsRef.current.set(id, needs);
  }, []);

  useEffect(() => {
    if (!settings.showPreviewTip) hideTip();
  }, [settings.showPreviewTip, hideTip]);

  const updateTipForSelection = useCallback(() => {
    if (!settings.showPreviewTip) {
      hideTip();
      return;
    }
    const item = currentItem();
    if (!item || !needsTip(item)) {
      hideTip();
      return;
    }

    // Let the scroll into view and row layout settle before reading the row's position. A
    // newly selected row may still be mounting after `scrollToIndex`, so retry a few frames.
    let attempts = 0;
    const attempt = () => {
      const snap = snapshotRef.current;
      const current = snap?.items[activeIndexRef.current];
      if (!current || current.id !== item.id) return;
      const element = document.querySelector<HTMLElement>(`[data-item-id="${item.id}"]`);
      if (!element) {
        attempts += 1;
        if (attempts < 10) requestAnimationFrame(attempt);
        return;
      }
      const rect = element.getBoundingClientRect();
      clearTipTimer();
      showTipNow(current, rect.top);
    };
    requestAnimationFrame(attempt);
  }, [clearTipTimer, currentItem, hideTip, needsTip, settings.showPreviewTip, showTipNow]);

  const flushPendingSearch = useCallback(async () => {
    if (debounceRef.current === null) return;
    window.clearTimeout(debounceRef.current);
    debounceRef.current = null;
    await loadSnapshot(queryRef.current, filterRef.current, { mode: "preserve" });
  }, [loadSnapshot]);

  const scheduleSearch = useCallback(
    (value: string, immediate = false) => {
      if (debounceRef.current !== null) {
        window.clearTimeout(debounceRef.current);
        debounceRef.current = null;
      }
      if (composingRef.current) return;

      const run = () => {
        void loadSnapshot(value, filterRef.current, { mode: "preserve" });
      };

      if (immediate) {
        run();
      } else {
        debounceRef.current = window.setTimeout(() => {
          debounceRef.current = null;
          run();
        }, SEARCH_DEBOUNCE_MS);
      }
    },
    [loadSnapshot],
  );

  const handleQueryChange = useCallback(
    (value: string) => {
      setQuery(value);
      scheduleSearch(value);
    },
    [scheduleSearch, setQuery],
  );

  const clearSearch = useCallback(() => {
    if (debounceRef.current !== null) {
      window.clearTimeout(debounceRef.current);
      debounceRef.current = null;
    }
    composingRef.current = false;
    setQuery("");
    void loadSnapshot("", filterRef.current, { mode: "preserve" });
    inputRef.current?.focus();
  }, [loadSnapshot, setQuery]);

  const selectFilter = useCallback(
    (next: FilterId) => {
      if (filterRef.current === next) return;
      setFilter(next);
      if (debounceRef.current !== null) {
        window.clearTimeout(debounceRef.current);
        debounceRef.current = null;
      }
      void loadSnapshot(queryRef.current, next, { mode: "preserve" });
    },
    [loadSnapshot, setFilter],
  );

  const cycleFilter = useCallback(
    (backwards: boolean) => {
      const current = FILTER_ORDER.indexOf(filterRef.current);
      const delta = backwards ? -1 : 1;
      const next =
        FILTER_ORDER[(Math.max(current, 0) + delta + FILTER_ORDER.length) % FILTER_ORDER.length];
      selectFilter(next);
    },
    [selectFilter],
  );

  const moveSelection = useCallback(
    async (delta: number) => {
      await flushPendingSearch();
      const items = snapshotRef.current?.items ?? [];
      if (items.length === 0) return;
      setSelection(activeIndexRef.current + delta, true);
      updateTipForSelection();
    },
    [flushPendingSearch, setSelection, updateTipForSelection],
  );

  const movePage = useCallback(
    async (direction: number) => {
      await flushPendingSearch();
      const items = snapshotRef.current?.items ?? [];
      if (items.length === 0) return;
      if (activeIndexRef.current < 0) {
        setSelection(0, true);
        updateTipForSelection();
        return;
      }
      setSelection(activeIndexRef.current + direction * PAGE_ROWS, true);
      updateTipForSelection();
    },
    [flushPendingSearch, setSelection, updateTipForSelection],
  );

  const moveToBoundary = useCallback(
    async (end: boolean) => {
      await flushPendingSearch();
      const items = snapshotRef.current?.items ?? [];
      if (items.length === 0) return;
      setSelection(end ? items.length - 1 : 0, true);
      updateTipForSelection();
    },
    [flushPendingSearch, setSelection, updateTipForSelection],
  );

  const pasteSelected = useCallback(
    async (plain: boolean) => {
      await flushPendingSearch();
      const item = currentItem();
      if (!item) return;

      try {
        const result = await api.pasteItem(item.id, plain);
        if (result.outcome === "sent") return;

        // The backend re-showed the panel; return to the full history and re-select the row.
        setStatus({
          message: result.reason ?? "内容已复制到剪贴板",
          warning: true,
        });
        setQuery("");
        setFilter("all");
        await loadSnapshot("", "all", { mode: "id", id: item.id });
        inputRef.current?.focus();
      } catch (error) {
        setStatus({ message: friendlyError(error), warning: true });
      }
    },
    [currentItem, flushPendingSearch, loadSnapshot, setFilter, setQuery],
  );

  const togglePin = useCallback(
    async (item: ItemSummary) => {
      if (item.isSensitive) {
        setStatus({ message: "敏感内容只留在内存里，不能置顶", warning: true });
        return;
      }

      try {
        const pinning = !item.isPinned;
        await api.pinItem(item.id);
        const expanded = snapshotRef.current?.pinnedExpanded ?? true;
        if (pinning && !expanded) {
          await api.setPinnedExpanded(true);
          await loadSnapshot(queryRef.current, filterRef.current, {
            mode: "id",
            id: item.id,
          });
        } else if (pinning) {
          await loadSnapshot(queryRef.current, filterRef.current, {
            mode: "id",
            id: item.id,
          });
        } else {
          await loadSnapshot(queryRef.current, filterRef.current, {
            mode: "pinnedOrFirst",
          });
        }
        inputRef.current?.focus();
      } catch (error) {
        setStatus({ message: friendlyError(error), warning: true });
      }
    },
    [loadSnapshot],
  );

  const togglePinnedExpanded = useCallback(async () => {
    const expanded = snapshotRef.current?.pinnedExpanded ?? true;
    try {
      await api.setPinnedExpanded(!expanded);
      await loadSnapshot(queryRef.current, filterRef.current, { mode: "top" });
      inputRef.current?.focus();
    } catch (error) {
      setStatus({ message: friendlyError(error), warning: true });
    }
  }, [loadSnapshot]);

  const pinSelected = useCallback(async () => {
    await flushPendingSearch();
    const item = currentItem();
    if (item) await togglePin(item);
  }, [currentItem, flushPendingSearch, togglePin]);

  const deleteSelected = useCallback(async () => {
    await flushPendingSearch();
    const item = currentItem();
    if (!item) return;
    const index = activeIndexRef.current;

    try {
      await api.deleteItem(item.id);
      await loadSnapshot(queryRef.current, filterRef.current, {
        mode: "index",
        index,
      });
      inputRef.current?.focus();
    } catch (error) {
      setStatus({ message: friendlyError(error), warning: true });
    }
  }, [currentItem, flushPendingSearch, loadSnapshot]);

  const editSelected = useCallback(async () => {
    await flushPendingSearch();
    const item = currentItem();
    if (!item) return;

    hideTip();
    if (item.isSensitive) {
      setStatus({ message: "敏感内容只留在内存里，不能编辑", warning: true });
      return;
    }
    if (item.clipType !== "text") {
      setStatus({ message: "只有文本条目可以编辑", warning: true });
      return;
    }

    try {
      const text = await api.getItemText(item.id);
      setEditState({ id: item.id, text });
    } catch (error) {
      setStatus({ message: friendlyError(error), warning: true });
    }
  }, [currentItem, flushPendingSearch, hideTip]);

  const saveEdit = useCallback(
    async (id: number, text: string) => {
      setEditState(null);
      try {
        await api.updateItemText(id, text);
        await loadSnapshot(queryRef.current, filterRef.current, { mode: "id", id });
      } catch (error) {
        setStatus({ message: friendlyError(error), warning: true });
      }
      inputRef.current?.focus();
    },
    [loadSnapshot],
  );

  const confirmClearHistory = useCallback(async () => {
    setConfirmOpen(false);
    try {
      await api.clearHistory();
      await loadSnapshot(queryRef.current, filterRef.current, { mode: "preserve" });
    } catch (error) {
      setStatus({ message: friendlyError(error), warning: true });
    }
    inputRef.current?.focus();
  }, [loadSnapshot]);

  const matchAction = useCallback(
    (event: KeyboardEvent): { action: HotkeyActionId; backwards?: boolean } | null => {
      const parsed: Partial<Record<HotkeyActionId, ParsedHotkey | null>> = {};
      for (const id of ACTION_IDS) {
        parsed[id] = parseHotkey(settings.hotkeys[id]);
        if (matchesHotkey(event, parsed[id] ?? null)) {
          return { action: id };
        }
      }

      const filterHotkey = parsed.cycleFilter ?? null;
      if (filterHotkey && !filterHotkey.shift && event.shiftKey) {
        const withShift: ParsedHotkey = { ...filterHotkey, shift: true };
        if (matchesHotkey(event, withShift)) {
          return { action: "cycleFilter", backwards: true };
        }
      }
      return null;
    },
    [settings.hotkeys],
  );

  // Initial load, clipboard updates and panel-show resets. A --silent start leaves the window
  // hidden; in that case the list is not queried until the panel is actually shown.
  useEffect(() => {
    let cancelled = false;
    const onMouseMove = (event: MouseEvent) => {
      lastPointerRef.current = { x: event.clientX, y: event.clientY };
    };
    window.addEventListener("mousemove", onMouseMove);

    void api.isPanelVisible().then((visible) => {
      if (!cancelled && visible) {
        void resetPointerAnchor();
        void loadSnapshot("", "all", { mode: "top" });
      }
    });
    requestAnimationFrame(() => inputRef.current?.focus());

    const offChanged = listen<{ revision: number }>("clip://changed", () => {
      void loadSnapshot(queryRef.current, filterRef.current, { mode: "preserve" });
    });
    const offShown = listen("panel://shown", () => {
      if (debounceRef.current !== null) {
        window.clearTimeout(debounceRef.current);
        debounceRef.current = null;
      }
      composingRef.current = false;
      lastPointerRef.current = null;
      lastScrollRef.current = 0;
      resetTipState();
      void resetPointerAnchor();
      setQuery("");
      setFilter("all");
      setStatus(null);
      setEditState(null);
      setConfirmOpen(false);
      setSettingsOpen(false);
      setMoreHintsOpen(false);
      void loadSnapshot("", "all", { mode: "top" });
      requestAnimationFrame(() => inputRef.current?.focus());
    });
    const offHidden = listen("panel://hidden", () => {
      // Drop the rendered list and decoded thumbnails while hidden; reopening reloads from
      // the store in a few milliseconds and the memory stays with the tray process only.
      resetTipState();
      applySnapshot(null);
      activeIndexRef.current = 0;
      setActiveIndexState(0);
      tipNeedsRef.current.clear();
      setEditState(null);
      setConfirmOpen(false);
      setSettingsOpen(false);
      setMoreHintsOpen(false);
      setStatus(null);
    });
    const offOpenSettings = listen("settings://open", () => {
      hideTipRef.current();
      setEditState(null);
      setConfirmOpen(false);
      setMoreHintsOpen(false);
      setSettingsOpen(true);
    });

    return () => {
      cancelled = true;
      window.removeEventListener("mousemove", onMouseMove);
      void offChanged.then((unlisten) => unlisten());
      void offShown.then((unlisten) => unlisten());
      void offHidden.then((unlisten) => unlisten());
      void offOpenSettings.then((unlisten) => unlisten());
    };
  }, [applySnapshot, loadSnapshot, resetPointerAnchor, resetTipState, setFilter, setQuery]);

  const updateBlocking =
    updateStatus !== null &&
    (updateStatus.phase === "downloading" ||
      updateStatus.phase === "installing" ||
      (updateStatus.phase === "error" && !!updateStatus.error));

  // Keyboard handling. Input method composition is left untouched so confirming Chinese
  // candidates with Enter never pastes a row.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (event.isComposing || composingRef.current) return;
      if (editState || confirmOpen || settingsOpen || updateBlocking) return;

      const key = event.key;
      const hasCommandModifier = event.ctrlKey || event.altKey || event.metaKey;

      if (key === "Escape") {
        event.preventDefault();
        if (queryRef.current.length > 0) {
          clearSearch();
        } else {
          void api.hidePanel(true);
        }
        return;
      }

      if (key === "ArrowDown") {
        event.preventDefault();
        void moveSelection(1);
        return;
      }
      if (key === "ArrowUp") {
        event.preventDefault();
        void moveSelection(-1);
        return;
      }
      if (key === "PageDown") {
        event.preventDefault();
        void movePage(1);
        return;
      }
      if (key === "PageUp") {
        event.preventDefault();
        void movePage(-1);
        return;
      }
      if (
        (key === "Home" || key === "End") &&
        queryRef.current.length === 0 &&
        !hasCommandModifier &&
        !event.shiftKey
      ) {
        event.preventDefault();
        void moveToBoundary(key === "End");
        return;
      }

      const matched = matchAction(event);
      if (!matched) return;

      if (matched.action === "delete") {
        // While the search box has text, Delete belongs to the text field.
        if (document.activeElement === inputRef.current && queryRef.current.length > 0) {
          return;
        }
      }

      event.preventDefault();
      switch (matched.action) {
        case "focusSearch":
          inputRef.current?.focus();
          inputRef.current?.select();
          break;
        case "paste":
          void pasteSelected(false);
          break;
        case "pastePlain":
          void pasteSelected(true);
          break;
        case "delete":
          void deleteSelected();
          break;
        case "edit":
          void editSelected();
          break;
        case "pin":
          void pinSelected();
          break;
        case "cycleFilter":
          cycleFilter(matched.backwards ?? false);
          break;
        case "clearHistory":
          setConfirmOpen(true);
          break;
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    clearSearch,
    confirmOpen,
    cycleFilter,
    deleteSelected,
    editSelected,
    editState,
    matchAction,
    movePage,
    moveSelection,
    moveToBoundary,
    pasteSelected,
    pinSelected,
    settingsOpen,
    updateBlocking,
  ]);

  const parsedHints = useMemo(() => {
    const read = (id: HotkeyActionId, fallback: string) => {
      const value = settings.hotkeys[id];
      return value && value.trim() ? value : fallback;
    };
    return {
      paste: read("paste", "Enter"),
      pin: read("pin", "Ctrl+P"),
      pastePlain: read("pastePlain", "Ctrl+Enter"),
      edit: read("edit", "F2"),
      delete: read("delete", "Delete"),
      cycleFilter: read("cycleFilter", "Ctrl+Tab"),
    };
  }, [settings.hotkeys]);

  const emptyHint = useMemo(() => {
    if (!snapshot) return "";
    if (!snapshot.pinnedExpanded && snapshot.pinnedCount > 0) {
      return "置顶条目已收起，没有其他记录";
    }
    if (query.trim().length > 0) return "没有匹配的记录";
    if (filter === "sensitive") return "暂时没有敏感内容";
    if (filter !== "all") return "这个分类还没有记录";
    return "还没有记录，复制点什么试试";
  }, [filter, query, snapshot]);

  return (
    <div
      className="relative flex h-full w-full flex-col overflow-hidden rounded-[8px] border"
      style={{
        borderColor: "var(--edge)",
        background: appearance.mica ? "var(--panel-surface)" : "var(--surface)",
      }}
      onContextMenu={(event) => event.preventDefault()}
    >
      <div className="h-2 shrink-0" data-tauri-drag-region />

      <div data-tauri-drag-region className="shrink-0 pb-0">
        <SearchBar
          inputRef={inputRef}
          value={query}
          onChange={handleQueryChange}
          onClear={clearSearch}
          onCompositionStart={() => {
            composingRef.current = true;
            if (debounceRef.current !== null) {
              window.clearTimeout(debounceRef.current);
              debounceRef.current = null;
            }
          }}
          onCompositionEnd={(value) => {
            composingRef.current = false;
            setQuery(value);
            scheduleSearch(value);
          }}
          searchLabel="搜索剪贴板历史"
        />
      </div>

      {snapshot ? (
        <FilterTabs
          counts={snapshot.counts}
          active={filter}
          pinnedCount={snapshot.pinnedCount}
          pinnedExpanded={snapshot.pinnedExpanded}
          onSelect={selectFilter}
          onTogglePinned={() => void togglePinnedExpanded()}
        />
      ) : null}

      <ItemList
        items={snapshot?.items ?? []}
        activeIndex={activeIndex}
        scrollTick={scrollTick}
        emptyHint={emptyHint}
        onSelectIndex={handleRowHover}
        onScrollActivity={() => {
          lastScrollRef.current = performance.now();
          hideTip();
        }}
        onLeaveList={hideTip}
        onTipNeed={handleTipNeed}
        onActivate={(index) => {
          setSelection(index, false);
          void pasteSelected(false);
        }}
        onPin={(index) => {
          const item = snapshotRef.current?.items[index];
          if (item) void togglePin(item);
        }}
      />

      {status ? (
        <div
          className="mx-3 mb-1.5 shrink-0 rounded-md px-2 py-1 text-[11.5px] leading-[1.4]"
          style={{
            background: "var(--badge-bg)",
            color: status.warning ? "var(--warning)" : "var(--text-primary)",
          }}
        >
          {status.message}
        </div>
      ) : null}

      <footer
        className="relative flex shrink-0 items-center justify-between border-t px-3 py-2 text-[11px]"
        style={{ borderColor: "var(--divider)", color: "var(--text-tertiary)" }}
      >
        <div className="flex min-w-0 items-center gap-2.5">
          <span className="whitespace-nowrap">
            <span style={{ color: "var(--text-secondary)" }}>↑↓</span> 选择
          </span>
          <span className="whitespace-nowrap">
            <span style={{ color: "var(--text-secondary)" }}>{parsedHints.paste}</span> 粘贴
          </span>
          <span className="whitespace-nowrap">
            <span style={{ color: "var(--text-secondary)" }}>{parsedHints.pin}</span> 置顶
          </span>
          <span className="whitespace-nowrap">
            <span style={{ color: "var(--text-secondary)" }}>Esc</span> 清空/关闭
          </span>
        </div>

        <button
          type="button"
          tabIndex={-1}
          title="更多快捷键"
          aria-label="更多快捷键"
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => setMoreHintsOpen((open) => !open)}
          className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-[10px] font-semibold"
          style={{ background: "var(--badge-bg)", color: "var(--text-secondary)" }}
        >
          ?
        </button>

        {moreHintsOpen ? (
          <div
            className="absolute right-3 bottom-full z-30 mb-1.5 w-[190px] rounded-lg border p-2.5 shadow-lg"
            style={{
              background: "var(--row-card)",
              borderColor: "var(--edge)",
              color: "var(--text-secondary)",
            }}
            onMouseDown={(event) => event.stopPropagation()}
          >
            <div
              className="mb-1.5 text-[10.5px] font-semibold"
              style={{ color: "var(--text-primary)" }}
            >
              更多快捷键
            </div>
            <div className="grid grid-cols-[auto_1fr] gap-x-2 gap-y-1 text-[11px]">
              <span style={{ color: "var(--text-primary)" }}>{parsedHints.pastePlain}</span>
              <span>粘贴为纯文本</span>
              <span style={{ color: "var(--text-primary)" }}>{parsedHints.edit}</span>
              <span>编辑条目</span>
              <span style={{ color: "var(--text-primary)" }}>{parsedHints.delete}</span>
              <span>删除条目</span>
              <span style={{ color: "var(--text-primary)" }}>{parsedHints.cycleFilter}</span>
              <span>切换过滤条</span>
            </div>
          </div>
        ) : null}
      </footer>

      {editState ? (
        <EditOverlay
          initialText={editState.text}
          onCancel={() => {
            setEditState(null);
            inputRef.current?.focus();
          }}
          onSave={(text) => void saveEdit(editState.id, text)}
        />
      ) : null}

      {confirmOpen ? (
        <ConfirmOverlay
          message="清空全部历史记录？置顶条目也会被删除，图片文件一并清理，无法恢复。"
          confirmLabel="清空"
          onCancel={() => {
            setConfirmOpen(false);
            inputRef.current?.focus();
          }}
          onConfirm={() => void confirmClearHistory()}
        />
      ) : null}

      {settingsOpen ? (
        <SettingsOverlay
          settings={settings}
          onClose={() => {
            setSettingsOpen(false);
            inputRef.current?.focus();
          }}
          onSaved={(saved) => {
            onSettingsChanged(saved);
            setSettingsOpen(false);
            inputRef.current?.focus();
          }}
        />
      ) : null}

      {updateBlocking && updateStatus ? (
        <UpdateOverlay status={updateStatus} onDismiss={onDismissUpdate} />
      ) : null}
    </div>
  );
}
