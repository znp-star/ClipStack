import { useEffect, useRef } from "react";

type Props = {
  message: string;
  confirmLabel: string;
  onConfirm: () => void;
  onCancel: () => void;
};

export function ConfirmOverlay({ message, confirmLabel, onConfirm, onCancel }: Props) {
  const cancelRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    cancelRef.current?.focus();
  }, []);

  return (
    <div
      className="absolute inset-0 z-40 flex items-center justify-center p-4"
      style={{ background: "rgba(0, 0, 0, 0.28)" }}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onCancel();
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Escape") {
          event.preventDefault();
          onCancel();
        }
      }}
    >
      <div
        className="w-full max-w-[330px] rounded-[10px] border p-3.5 shadow-lg"
        style={{
          background: "var(--row-card)",
          borderColor: "var(--edge)",
          color: "var(--text-primary)",
        }}
      >
        <p className="m-0 text-[13px] leading-[1.5] whitespace-pre-line">{message}</p>
        <div className="mt-3.5 flex justify-end gap-2">
          <button
            ref={cancelRef}
            type="button"
            onClick={onCancel}
            className="h-7 rounded-md px-3 text-[11.5px]"
            style={{ background: "var(--badge-bg)", color: "var(--text-primary)" }}
          >
            取消
          </button>
          <button
            type="button"
            onClick={onConfirm}
            className="h-7 rounded-md px-3 text-[11.5px] font-semibold text-white"
            style={{ background: "var(--accent)" }}
          >
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
