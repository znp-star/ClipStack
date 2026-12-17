import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../lib/ipc";
import { applyAppearance } from "../lib/theme";
import type { Appearance, PreviewDto } from "../lib/types";

/** Transparent margin inside the preview window for the drop shadow. */
const WINDOW_PADDING = 8;
/** Border (1px) + 4px padding on both sides around the tip content (matches the WPF Border). */
const CARD_CHROME = 10;
const CARD_PADDING = 4;
const TEXT_MAX_HEIGHT = 440;
const IMAGE_MAX_HEIGHT = 390;

type TipState = {
  id: number;
  maxWidth: number;
  data: PreviewDto;
  imageNatural: { width: number; height: number } | null;
};

type TipPayload = { id: number; maxWidth: number };

/**
 * Content of the separate transparent `preview` window. It measures the card off-screen,
 * asks the backend to place it beside the panel and only then becomes visible. The window is
 * shown with WS_EX_NOACTIVATE | WS_EX_TRANSPARENT so hovering never steals focus or clicks.
 */
export function PreviewTipWindow() {
  const [appearance, setAppearance] = useState<Appearance | null>(null);
  const [tip, setTip] = useState<TipState | null>(null);
  const sequenceRef = useRef(0);
  const cardRef = useRef<HTMLDivElement>(null);
  const placedKeyRef = useRef("");
  const tipRef = useRef<TipState | null>(null);
  tipRef.current = tip;

  useEffect(() => {
    document.title = "ClipStack Preview";
  }, []);

  useEffect(() => {
    document.documentElement.dataset.mode = "preview";
    let cancelled = false;
    let appearanceAttempts = 0;
    const loadAppearance = async () => {
      try {
        const value = await api.appearance();
        if (!cancelled) setAppearance(value);
      } catch {
        if (!cancelled && appearanceAttempts < 30) {
          appearanceAttempts += 1;
          window.setTimeout(() => void loadAppearance(), 50);
        }
      }
    };
    void loadAppearance();

    const offTheme = listen<Appearance>("theme://changed", (event) => {
      setAppearance(event.payload);
    });

    const clearTip = () => {
      sequenceRef.current += 1;
      placedKeyRef.current = "";
      setTip(null);
    };

    const show = async (payload: TipPayload) => {
      const seq = ++sequenceRef.current;
      placedKeyRef.current = "";
      try {
        const data = await api.getItemPreview(payload.id);
        if (seq !== sequenceRef.current) return;
        if (!data.text && !data.imageUrl && !data.imageBase64) {
          clearTip();
          void api.hidePreviewTip().catch(() => {});
          return;
        }
        setTip({
          id: payload.id,
          maxWidth: Math.max(160, payload.maxWidth),
          data,
          imageNatural: null,
        });
      } catch {
        if (seq === sequenceRef.current) {
          clearTip();
          void api.hidePreviewTip().catch(() => {});
        }
      }
    };

    const offShow = listen<TipPayload>("preview://show", (event) => {
      void show(event.payload);
    });
    const offHide = listen("preview://hide", () => clearTip());

    // Catch a request that raced this listener while the window was still booting: poll the
    // backend while no request has been seen yet (a few seconds at startup only).
    let catchUpAttempts = 0;
    let catchUpTimer: number | null = null;
    const catchUp = () => {
      void api
        .getActivePreview()
        .then((active) => {
          if (!cancelled && active && sequenceRef.current === 0) {
            void show(active);
            return;
          }
          catchUpAttempts += 1;
          if (!cancelled && catchUpAttempts < 50 && sequenceRef.current === 0) {
            catchUpTimer = window.setTimeout(catchUp, 100);
          }
        })
        .catch(() => {
          catchUpAttempts += 1;
          if (!cancelled && catchUpAttempts < 50 && sequenceRef.current === 0) {
            catchUpTimer = window.setTimeout(catchUp, 100);
          }
        });
    };
    catchUpTimer = window.setTimeout(catchUp, 100);

    return () => {
      cancelled = true;
      if (catchUpTimer !== null) window.clearTimeout(catchUpTimer);
      void offTheme.then((unlisten) => unlisten());
      void offShow.then((unlisten) => unlisten());
      void offHide.then((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    if (appearance) applyAppearance(appearance);
  }, [appearance]);

  const place = useCallback((state: TipState, width: number, height: number) => {
    const key = `${state.id}:${Math.round(width)}x${Math.round(height)}`;
    if (placedKeyRef.current === key) return;
    placedKeyRef.current = key;
    void api.placePreview(state.id, width, height).catch(() => {});
  }, []);

  // Text tips fill the measured room beside the panel and grow vertically up to 440px.
  useLayoutEffect(() => {
    if (!tip || !tip.data.text) return;
    const card = cardRef.current;
    if (!card) return;
    const frame = requestAnimationFrame(() => {
      const current = tipRef.current;
      if (!current || current.id !== tip.id) return;
      const rect = card.getBoundingClientRect();
      const width = current.maxWidth + CARD_CHROME;
      const height = Math.min(
        rect.height,
        TEXT_MAX_HEIGHT + CARD_CHROME,
      );
      place(current, width, Math.max(32, height));
    });
    return () => cancelAnimationFrame(frame);
  }, [tip, place]);

  // Image tips scale within 520x390 content pixels, keeping the natural aspect ratio.
  useLayoutEffect(() => {
    if (!tip || !tip.imageNatural || tip.data.text) return;
    const natural = tip.imageNatural;
    if (natural.width <= 0 || natural.height <= 0) return;
    const scale = Math.min(
      1,
      tip.maxWidth / natural.width,
      IMAGE_MAX_HEIGHT / natural.height,
    );
    const imageWidth = Math.max(1, Math.round(natural.width * scale));
    const imageHeight = Math.max(1, Math.round(natural.height * scale));
    place(tip, imageWidth + CARD_CHROME, imageHeight + CARD_CHROME);
  }, [tip, place]);

  if (!tip) {
    return <div className="h-2 w-2" />;
  }

  const imageSrc = tip.data.imageBase64
    ? `data:image/png;base64,${tip.data.imageBase64}`
    : tip.data.imageUrl;

  let imageBox = { width: Math.min(tip.maxWidth, 160), height: 100 };
  if (tip.imageNatural && tip.imageNatural.width > 0 && tip.imageNatural.height > 0) {
    const scale = Math.min(
      1,
      tip.maxWidth / tip.imageNatural.width,
      IMAGE_MAX_HEIGHT / tip.imageNatural.height,
    );
    imageBox = {
      width: Math.max(1, Math.round(tip.imageNatural.width * scale)),
      height: Math.max(1, Math.round(tip.imageNatural.height * scale)),
    };
  }

  const cardWidth = tip.data.text
    ? tip.maxWidth + CARD_CHROME
    : imageBox.width + CARD_CHROME;

  return (
    <div
      style={{
        padding: WINDOW_PADDING,
        width: "max-content",
        background: "transparent",
      }}
    >
      <div
        ref={cardRef}
        style={{
          width: cardWidth,
          maxWidth: tip.maxWidth + CARD_CHROME,
          boxSizing: "border-box",
          padding: CARD_PADDING,
          background: "var(--surface)",
          border: "1px solid var(--edge)",
          borderRadius: 8,
          overflow: "hidden",
          boxShadow: "0 3px 18px rgba(0, 0, 0, 0.4)",
          color: "var(--text-primary)",
        }}
      >
        {imageSrc ? (
          <img
            src={imageSrc}
            alt=""
            draggable={false}
            onLoad={(event) => {
              const target = event.currentTarget;
              setTip((current) =>
                current
                  ? {
                      ...current,
                      imageNatural: {
                        width: target.naturalWidth,
                        height: target.naturalHeight,
                      },
                    }
                  : current,
              );
            }}
            onError={() => {
              placedKeyRef.current = "";
              setTip(null);
              void api.hidePreviewTip().catch(() => {});
            }}
            style={{
              display: "block",
              width: imageBox.width,
              height: imageBox.height,
              objectFit: "contain",
            }}
          />
        ) : null}

        {tip.data.text ? (
          <div
            className="whitespace-pre-wrap break-words"
            style={{
              width: tip.maxWidth,
              maxHeight: TEXT_MAX_HEIGHT,
              overflow: "hidden",
              fontSize: 14,
              lineHeight: "21px",
              color: "var(--text-primary)",
            }}
          >
            {tip.data.text}
          </div>
        ) : null}
      </div>
    </div>
  );
}
