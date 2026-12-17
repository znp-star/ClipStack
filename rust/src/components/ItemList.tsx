import { useEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Pin } from "lucide-react";
import type { ItemSummary } from "../lib/types";

type RowProps = {
  item: ItemSummary;
  active: boolean;
  onActivate: () => void;
  onHover: () => void;
  onPin: () => void;
};

function typeGlyph(item: ItemSummary): string {
  if (item.isLink) return "↗";
  if (item.clipType === "file") return "F";
  if (item.clipType === "image") return "I";
  return "T";
}

function ItemRow({ item, active, onActivate, onHover, onPin }: RowProps) {
  return (
    <div className="group">
      {item.showPinnedHeader ? (
        <div
          className="px-1 pt-0.5 pb-1.5 text-[10.5px] font-semibold"
          style={{ color: "var(--text-tertiary)" }}
        >
          置顶
        </div>
      ) : null}

      <div
        role="option"
        aria-selected={active}
        onMouseMove={onHover}
        onClick={onActivate}
        className="relative flex min-h-[50px] cursor-default items-center gap-2.5 overflow-hidden rounded-[10px] border px-3 py-2"
        style={{
          background: active ? "var(--selection)" : "var(--row-card)",
          borderColor: active ? "var(--selection-edge)" : "var(--edge)",
        }}
      >
        {active ? (
          <span
            aria-hidden
            className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-r"
            style={{ background: "var(--accent)" }}
          />
        ) : null}

        {item.thumbUrl ? (
          <img
            src={item.thumbUrl}
            alt=""
            loading="lazy"
            decoding="async"
            draggable={false}
            className="h-[38px] w-[56px] shrink-0 rounded-[4px] border object-cover"
            style={{ borderColor: "var(--edge)", background: "var(--badge-bg)" }}
          />
        ) : (
          <span
            className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-[10px] font-semibold"
            style={{ background: "var(--badge-bg)", color: "var(--badge-fg)" }}
            aria-hidden
          >
            {typeGlyph(item)}
          </span>
        )}

        <span
          className="min-w-0 flex-1 text-[13px] leading-[1.35] break-all"
          style={{
            color: "var(--text-primary)",
            display: "-webkit-box",
            WebkitLineClamp: 2,
            WebkitBoxOrient: "vertical",
            overflow: "hidden",
          }}
        >
          {item.preview}
        </span>

        {item.isSensitive ? (
          <span
            className="shrink-0 rounded-full px-1.5 py-0.5 text-[10px]"
            style={{ background: "var(--badge-bg)", color: "var(--badge-fg)" }}
          >
            未保存
          </span>
        ) : (
          <button
            type="button"
            tabIndex={-1}
            title={item.isPinned ? "取消置顶" : "置顶"}
            aria-label={item.isPinned ? "取消置顶" : "置顶"}
            onMouseDown={(event) => event.preventDefault()}
            onClick={(event) => {
              event.stopPropagation();
              onPin();
            }}
            className={`ml-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-md transition-opacity ${
              item.isPinned
                ? "opacity-100"
                : active
                  ? "opacity-100"
                  : "opacity-0 group-hover:opacity-100"
            }`}
            style={{ color: item.isPinned ? "var(--accent)" : "var(--text-tertiary)" }}
          >
            <Pin
              size={13}
              strokeWidth={2.2}
              fill={item.isPinned ? "currentColor" : "none"}
            />
          </button>
        )}
      </div>

      {item.showPinnedDivider ? (
        <div className="mx-3 my-1.5 h-px" style={{ background: "var(--divider)" }} />
      ) : null}
    </div>
  );
}

type Props = {
  items: ItemSummary[];
  activeIndex: number;
  scrollTick: number;
  emptyHint: string;
  onSelectIndex: (index: number) => void;
  onScrollActivity: () => void;
  onActivate: (index: number) => void;
  onPin: (index: number) => void;
};

export function ItemList({
  items,
  activeIndex,
  scrollTick,
  emptyHint,
  onSelectIndex,
  onScrollActivity,
  onActivate,
  onPin,
}: Props) {
  const parentRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 58,
    overscan: 6,
  });

  // Only keyboard/programmatic selection changes scroll the list; hovering a row selects it
  // without making the list jump under the pointer.
  useEffect(() => {
    if (items.length === 0) return;
    const index = Math.min(Math.max(activeIndex, 0), items.length - 1);
    virtualizer.scrollToIndex(index, { align: "auto" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scrollTick, virtualizer]);

  return (
    <div
      ref={parentRef}
      onScroll={onScrollActivity}
      className="mt-2 min-h-0 flex-1 overflow-y-auto px-3 pb-2"
      role="listbox"
      aria-label="剪贴板历史"
    >
      {items.length === 0 ? (
        <div
          className="flex h-full min-h-[120px] items-center justify-center px-4 text-center text-[12px]"
          style={{ color: "var(--text-tertiary)" }}
        >
          {emptyHint}
        </div>
      ) : (
        <div style={{ height: virtualizer.getTotalSize(), position: "relative", width: "100%" }}>
          {virtualizer.getVirtualItems().map((virtualRow) => {
            const item = items[virtualRow.index];
            return (
              <div
                key={item.id}
                data-index={virtualRow.index}
                ref={virtualizer.measureElement}
                className="pb-1.5"
                style={{
                  position: "absolute",
                  top: 0,
                  left: 0,
                  width: "100%",
                  transform: `translateY(${virtualRow.start}px)`,
                }}
              >
                <ItemRow
                  item={item}
                  active={virtualRow.index === activeIndex}
                  onActivate={() => onActivate(virtualRow.index)}
                  onHover={() => onSelectIndex(virtualRow.index)}
                  onPin={() => onPin(virtualRow.index)}
                />
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
