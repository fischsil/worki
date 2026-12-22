import clsx from "clsx";
import { type ReactNode, useRef } from "react";

import { type Panel, PANEL_LIMITS, useUi } from "../lib/store";

/**
 * Drag handle on one edge of a panel. `edge` is the side the handle sits on: dragging a right
 * edge to the right grows the panel, dragging a left or top edge away from the panel grows it.
 */
export function ResizeHandle({ panel, edge }: { panel: Panel; edge: "left" | "right" | "top" }) {
  const size = useUi((s) => s.panelWidths[panel]);
  const setSize = useUi((s) => s.setPanelWidth);
  const start = useRef<{ at: number; size: number } | null>(null);
  const vertical = edge === "top";
  const position = (e: React.PointerEvent) => (vertical ? e.clientY : e.clientX);

  return (
    <div
      role="separator"
      aria-orientation={vertical ? "horizontal" : "vertical"}
      title="Drag to resize, double-click to reset"
      onPointerDown={(e) => {
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        start.current = { at: position(e), size };
        document.body.style.cursor = vertical ? "row-resize" : "col-resize";
      }}
      onPointerMove={(e) => {
        if (!start.current) return;
        const moved = position(e) - start.current.at;
        setSize(panel, start.current.size + (edge === "right" ? moved : -moved));
      }}
      onPointerUp={(e) => {
        start.current = null;
        e.currentTarget.releasePointerCapture(e.pointerId);
        document.body.style.cursor = "";
      }}
      onDoubleClick={() => setSize(panel, PANEL_LIMITS[panel].initial)}
      className={clsx(
        "group absolute z-20 flex",
        vertical
          ? "inset-x-0 top-0 h-2 cursor-row-resize items-start"
          : ["inset-y-0 w-2 cursor-col-resize", edge === "right" ? "right-0 justify-end" : "left-0 justify-start"],
      )}
    >
      <div
        className={clsx(
          "bg-transparent transition-colors group-hover:bg-accent group-active:bg-accent",
          vertical ? "h-px w-full" : "h-full w-px",
        )}
      />
    </div>
  );
}

/** A pane at its stored width, with a handle on the edge it shares with the flexible pane. */
export function ResizablePane({
  panel,
  edge = "left",
  className,
  children,
}: {
  panel: Panel;
  edge?: "left" | "right";
  className?: string;
  children: ReactNode;
}) {
  const width = useUi((s) => s.panelWidths[panel]);
  return (
    <div
      className={clsx("pane relative flex shrink-0 border-line", edge === "left" ? "border-l" : "border-r", className)}
      style={{ width, minWidth: PANEL_LIMITS[panel].min }}
    >
      <ResizeHandle panel={panel} edge={edge} />
      {children}
    </div>
  );
}
