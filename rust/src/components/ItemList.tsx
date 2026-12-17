import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Pin } from "lucide-react";
import type { ItemSummary } from "../lib/types";

type RowProps = {
  item: ItemSummary;
  active: boolean;
  onActivate: () => void;
  onHover: (anchorY: number) => void;
  onPin: () => void;
  onTipNeed: (id: number, needs: boolean) => void;
};

function typeGlyph(item: ItemSummary): string {
  if (item.isLink) return "↗";
  if (item.clipType === "file") return "F";
  if (item.clipType === "image") return "I";
  return "T";
}

function ItemRow({ item, active, onActivate, onHover, onPin, onTipNeed }: RowProps) {
  const previewRef = useRef<HTMLSpanElement>(null);

  // Whether the two-line preview actually clips decides if a text row earns a hover tip.
  useLayoutEffect(() => {
    const element = previewRef.current;
    if (!element) return;

    const measure = () => {
      const clipped = element.scrollHeight > element.clientHeight + 1;
      onTipNeed(item.id, item.thumbUrl !== null || item.isPreviewTrimmed || clipped);
    };
    measure();

    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [item.id, item.thumbUrl, item.isPreviewTrimmed, item.preview, onTipNeed]);

  return (
    <div className="group" data-item-id={item.id}>
      {item.showPinnedHeader ? (
        <div
          className="px-1 pt-1 pb-1 text-[10.5px] font-semibold"
          style={{ color: "var(--text-tertiary)" }}
        >
          置顶
        </div>
      ) : null}

      <div
        role="option"
        aria-selected={active}
        onMouseMove={(event) => {
          onHover(event.currentTarget.getBoundingClientRect().top);
        }}
        onClick={onActivate}
        className={`relative flex h-[52px] cursor-default items-center gap-2.5 overflow-hidden rounded-[10px] border px-3 py-2 ${
          item.showPinnedDivider ? "mb-0" : "mb-[2px]"
        }`}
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
            className="h-[36px] w-[52px] shrink-0 rounded-[4px] border object-cover"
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
          ref={previewRef}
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
        <div className="mx-3 my-[2px] h-px" style={{ background: "var(--divider)" }} />
      ) : null}
    </div>
  );
}

type Props = {
  items: ItemSummary[];
  activeIndex: number;
  scrollTick: number;
  emptyHint: string;
  onSelectIndex: (index: number, anchorY: number) => void;
  onScrollActivity: () => void;
  onLeaveList: () => void;
  onTipNeed: (id: number, needs: boolean) => void;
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
  onLeaveList,
  onTipNeed,
  onActivate,
  onPin,
}: Props) {
  const parentRef = useRef<HTMLDivElement>(null);
  const getItemKey = useCallback(
    (index: number) => items[index]?.id ?? index,
    [items],
  );
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => parentRef.current,
    getItemKey,
    estimateSize: () => 54,
    overscan: 6,
  });

  // Collapsing the pinned section removes the header/divider and shifts every index while
  // keeping the same rows; clear cached index measurements so they are not reused for the
  // new layout (otherwise the first row keeps the old, taller pinned-row size as a gap).
  useEffect(() => {
    virtualizer.measure();
  }, [items.length, virtualizer]);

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
      onMouseLeave={onLeaveList}
      className="mt-1.5 min-h-0 flex-1 overflow-y-auto px-3 pb-2"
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
                  onHover={(anchorY) => onSelectIndex(virtualRow.index, anchorY)}
                  onPin={() => onPin(virtualRow.index)}
                  onTipNeed={onTipNeed}
                />
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
