import { ChevronDown, ChevronRight } from "lucide-react";
import type { Counts, FilterId } from "../lib/types";

const FILTERS: Array<{ id: FilterId; label: string; countKey: keyof Counts }> = [
  { id: "all", label: "全部", countKey: "all" },
  { id: "text", label: "文本", countKey: "text" },
  { id: "link", label: "链接", countKey: "links" },
  { id: "image", label: "图片", countKey: "images" },
  { id: "file", label: "文件", countKey: "files" },
  { id: "sensitive", label: "敏感", countKey: "sensitive" },
];

function formatCount(value: number): string {
  return value > 99 ? "99+" : String(value);
}

type Props = {
  counts: Counts;
  active: FilterId;
  pinnedCount: number;
  pinnedExpanded: boolean;
  onSelect: (id: FilterId) => void;
  onTogglePinned: () => void;
};

export function FilterTabs({
  counts,
  active,
  pinnedCount,
  pinnedExpanded,
  onSelect,
  onTogglePinned,
}: Props) {
  const holdingBack = !pinnedExpanded && pinnedCount > 0;

  return (
    <div className="mx-3 mt-2 flex items-center gap-1.5">
      <div
        className="flex min-w-0 flex-1 items-center gap-0.5 rounded-[10px] p-1"
        style={{ background: "var(--segment-track)" }}
        role="tablist"
        aria-label="内容分类"
      >
        {FILTERS.map((filter) => {
          const selected = filter.id === active;
          return (
            <button
              key={filter.id}
              type="button"
              role="tab"
              aria-selected={selected}
              tabIndex={-1}
              title={`${filter.label} (${formatCount(counts[filter.countKey])})`}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => onSelect(filter.id)}
              className="flex h-6 min-w-0 flex-1 items-center justify-center gap-0.5 rounded-lg border px-1 text-[11px] whitespace-nowrap"
              style={{
                background: selected ? "var(--segment-selected)" : "transparent",
                borderColor: selected ? "var(--segment-selected-edge)" : "transparent",
                color: selected ? "var(--text-primary)" : "var(--text-secondary)",
                fontWeight: selected ? 600 : 400,
              }}
            >
              <span>{filter.label}</span>
              <span className="text-[9.5px] opacity-70">
                {formatCount(counts[filter.countKey])}
              </span>
            </button>
          );
        })}
      </div>

      {pinnedCount > 0 ? (
        <button
          type="button"
          tabIndex={-1}
          title={pinnedExpanded ? "收起置顶条目" : "展开置顶条目"}
          onMouseDown={(event) => event.preventDefault()}
          onClick={onTogglePinned}
          className="flex h-7 shrink-0 items-center gap-1 rounded-lg px-1.5 text-[11px]"
          style={{
            background: holdingBack ? "var(--pinned-row)" : "transparent",
            border: `1px solid ${holdingBack ? "var(--accent)" : "transparent"}`,
            color: holdingBack ? "var(--text-primary)" : "var(--text-secondary)",
          }}
        >
          <span>置顶</span>
          <span
            className="rounded-full px-1.5 text-[10px] font-semibold"
            style={{ background: "var(--pinned-row)", color: "var(--accent)" }}
          >
            {formatCount(pinnedCount)}
          </span>
          {pinnedExpanded ? (
            <ChevronDown size={12} strokeWidth={2.2} style={{ color: "var(--text-tertiary)" }} />
          ) : (
            <ChevronRight size={12} strokeWidth={2.2} style={{ color: "var(--text-tertiary)" }} />
          )}
        </button>
      ) : null}
    </div>
  );
}
