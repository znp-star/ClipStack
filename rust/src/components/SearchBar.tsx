import type { RefObject } from "react";
import { Search, X } from "lucide-react";

type Props = {
  inputRef: RefObject<HTMLInputElement | null>;
  value: string;
  onChange: (value: string) => void;
  onClear: () => void;
  onCompositionStart: () => void;
  onCompositionEnd: (value: string) => void;
  searchLabel: string;
};

export function SearchBar({
  inputRef,
  value,
  onChange,
  onClear,
  onCompositionStart,
  onCompositionEnd,
  searchLabel,
}: Props) {
  return (
    <div
      className="mx-3 flex h-9 items-center gap-2 rounded-lg border px-2.5"
      style={{ background: "var(--row-card)", borderColor: "var(--edge)" }}
    >
      <Search size={14} strokeWidth={2} style={{ color: "var(--text-tertiary)" }} aria-hidden />
      <input
        ref={inputRef}
        type="text"
        value={value}
        spellCheck={false}
        autoComplete="off"
        aria-label="搜索剪贴板历史"
        placeholder={`${searchLabel}…`}
        onChange={(event) => onChange(event.target.value)}
        onCompositionStart={onCompositionStart}
        onCompositionEnd={(event) => onCompositionEnd(event.currentTarget.value)}
        className="min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:opacity-60"
        style={{ color: "var(--text-primary)" }}
      />
      {value.length > 0 ? (
        <button
          type="button"
          tabIndex={-1}
          title="清空搜索 (Esc)"
          aria-label="清空搜索"
          onMouseDown={(event) => event.preventDefault()}
          onClick={onClear}
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full"
          style={{ color: "var(--text-secondary)" }}
        >
          <X size={12} strokeWidth={2.2} />
        </button>
      ) : null}
    </div>
  );
}
