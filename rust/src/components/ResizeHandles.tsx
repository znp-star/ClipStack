import { getCurrentWindow } from "@tauri-apps/api/window";

type ResizeDirection =
  | "East"
  | "North"
  | "NorthEast"
  | "NorthWest"
  | "South"
  | "SouthEast"
  | "SouthWest"
  | "West";

const RESIZE_HANDLES: Array<{ direction: ResizeDirection; className: string }> = [
  { direction: "North", className: "top-0 left-2 right-2 h-1.5 cursor-ns-resize" },
  { direction: "South", className: "bottom-0 left-2 right-2 h-1.5 cursor-ns-resize" },
  { direction: "West", className: "left-0 top-2 bottom-2 w-1.5 cursor-ew-resize" },
  { direction: "East", className: "right-0 top-2 bottom-2 w-1.5 cursor-ew-resize" },
  { direction: "NorthWest", className: "top-0 left-0 h-3 w-3 cursor-nwse-resize" },
  { direction: "NorthEast", className: "top-0 right-0 h-3 w-3 cursor-nesw-resize" },
  { direction: "SouthWest", className: "bottom-0 left-0 h-3 w-3 cursor-nesw-resize" },
  { direction: "SouthEast", className: "bottom-0 right-0 h-3 w-3 cursor-nwse-resize" },
];

export function ResizeHandles() {
  return (
    <>
      {RESIZE_HANDLES.map(({ direction, className }) => (
        <div
          key={direction}
          aria-hidden
          className={`fixed z-50 ${className}`}
          onMouseDown={(event) => {
            if (event.button !== 0) return;
            event.preventDefault();
            void getCurrentWindow().startResizeDragging(direction);
          }}
        />
      ))}
    </>
  );
}
