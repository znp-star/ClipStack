import { useEffect, useRef, useState } from "react";

type Props = {
  initialText: string;
  onSave: (text: string) => void;
  onCancel: () => void;
};

export function EditOverlay({ initialText, onSave, onCancel }: Props) {
  const [text, setText] = useState(initialText);
  const areaRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    areaRef.current?.focus();
    areaRef.current?.setSelectionRange(initialText.length, initialText.length);
  }, [initialText]);

  return (
    <div
      className="absolute inset-0 z-40 flex items-center justify-center p-3"
      style={{ background: "rgba(0, 0, 0, 0.28)" }}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onCancel();
      }}
    >
      <div
        className="flex h-full max-h-[460px] w-full flex-col overflow-hidden rounded-[10px] border shadow-lg"
        style={{
          background: "var(--row-card)",
          borderColor: "var(--edge)",
          color: "var(--text-primary)",
        }}
      >
        <div className="flex items-center justify-between px-3 pt-2.5 pb-1.5">
          <span className="text-[12px] font-semibold">编辑文本</span>
          <span className="text-[10.5px]" style={{ color: "var(--text-tertiary)" }}>
            Ctrl+Enter 保存 · Esc 取消
          </span>
        </div>
        <textarea
          ref={areaRef}
          value={text}
          spellCheck={false}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            event.stopPropagation();
            if (event.key === "Escape") {
              event.preventDefault();
              onCancel();
              return;
            }
            if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
              event.preventDefault();
              onSave(text);
            }
          }}
          className="mx-3 min-h-0 flex-1 resize-none rounded-lg border p-2.5 text-[13px] leading-[1.45] outline-none"
          style={{
            background: "var(--surface)",
            borderColor: "var(--edge)",
            color: "var(--text-primary)",
          }}
        />
        <div className="flex items-center justify-end gap-2 px-3 py-2.5">
          <button
            type="button"
            onMouseDown={(event) => event.preventDefault()}
            onClick={onCancel}
            className="h-7 rounded-md px-3 text-[11.5px]"
            style={{ background: "var(--badge-bg)", color: "var(--text-primary)" }}
          >
            取消
          </button>
          <button
            type="button"
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => onSave(text)}
            className="h-7 rounded-md px-3 text-[11.5px] font-semibold text-white"
            style={{ background: "var(--accent)" }}
          >
            保存
          </button>
        </div>
      </div>
    </div>
  );
}
