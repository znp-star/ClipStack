import { useEffect, useRef } from "react";
import type { UpdateStatus } from "../lib/types";

type Props = {
  status: UpdateStatus;
  onDismiss: () => void;
};

export function UpdateOverlay({ status, onDismiss }: Props) {
  const isError = status.phase === "error";
  const isDownloading = status.phase === "downloading";
  const isInstalling = status.phase === "installing";
  const closeRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (isError) closeRef.current?.focus();
  }, [isError]);

  const versionText = status.version ? ` v${status.version}` : "";
  const title = isDownloading
    ? `正在下载更新${versionText}…`
    : isInstalling
      ? "正在安装更新并重启…"
      : "更新失败";
  const percent = Math.max(0, Math.min(100, status.percent ?? 0));

  return (
    <div
      className="absolute inset-0 z-50 flex items-center justify-center p-4"
      style={{ background: "rgba(0, 0, 0, 0.35)" }}
    >
      <div
        className="w-full max-w-[330px] rounded-[10px] border p-4 shadow-lg"
        style={{
          background: "var(--row-card)",
          borderColor: "var(--edge)",
          color: "var(--text-primary)",
        }}
      >
        <div className="text-[13px] font-semibold">{title}</div>

        {isDownloading ? (
          <>
            <div
              className="mt-3 h-1.5 overflow-hidden rounded-full"
              style={{ background: "var(--badge-bg)" }}
            >
              <div
                className="h-full rounded-full transition-[width] duration-150"
                style={{ width: `${percent}%`, background: "var(--accent)" }}
              />
            </div>
            <div
              className="mt-1.5 text-right text-[11px]"
              style={{ color: "var(--text-tertiary)" }}
            >
              {status.percent !== null ? `${percent}%` : "下载中…"}
            </div>
          </>
        ) : null}

        {isInstalling ? (
          <div className="mt-2 text-[11.5px]" style={{ color: "var(--text-secondary)" }}>
            下载完成，安装程序即将接管，应用会自动重启。
          </div>
        ) : null}

        {isError ? (
          <>
            <div
              className="mt-2 text-[11.5px] leading-[1.45] break-words whitespace-pre-line"
              style={{ color: "var(--warning)" }}
            >
              {status.error ?? "未知错误"}
            </div>
            <div className="mt-3 flex justify-end">
              <button
                ref={closeRef}
                type="button"
                onClick={onDismiss}
                className="h-7 rounded-md px-3 text-[11.5px]"
                style={{ background: "var(--badge-bg)", color: "var(--text-primary)" }}
              >
                关闭
              </button>
            </div>
          </>
        ) : null}
      </div>
    </div>
  );
}
