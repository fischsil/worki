import clsx from "clsx";
import { createPortal } from "react-dom";
import { type CSSProperties, type ReactNode, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";

type Point = { x: number; y: number };

const GAP = 4;

/**
 * Calls `onClose` on a click outside `refs` or on Escape, while `open`; with `transient`, also on
 * blur or on a scroll outside `refs`. Escape stops there, so a dialog under the panel stays open.
 */
export function useDismiss(refs: RefObject<HTMLElement | null>[], open: boolean, onClose: () => void, transient = false) {
  const latest = useRef({ refs, onClose });
  latest.current = { refs, onClose };
  useEffect(() => {
    if (!open) return;
    const dismiss = () => latest.current.onClose();
    const outside = (e: Event) => !latest.current.refs.some((r) => r.current?.contains(e.target as Node)) && dismiss();
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopImmediatePropagation();
      dismiss();
    };
    window.addEventListener("mousedown", outside);
    window.addEventListener("keydown", esc, true);
    if (transient) {
      window.addEventListener("blur", dismiss);
      window.addEventListener("scroll", outside, true);
    }
    return () => {
      window.removeEventListener("mousedown", outside);
      window.removeEventListener("keydown", esc, true);
      window.removeEventListener("blur", dismiss);
      window.removeEventListener("scroll", outside, true);
    };
  }, [open, transient]);
}

/** The open panel's anchor: `ref`'s rect while open. */
export function useAnchor(ref: RefObject<HTMLElement | null>) {
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  return {
    anchor,
    toggle: () => setAnchor((a) => (a ? null : (ref.current?.getBoundingClientRect() ?? null))),
    close: () => setAnchor(null),
  };
}

/** Under `anchor`, aligned to its `align` edge, or above it when there is no room below. */
export function below(anchor: DOMRect, align: "start" | "end" = "end") {
  return (r: DOMRect): Point => {
    const fits = anchor.bottom + GAP + r.height <= window.innerHeight - GAP;
    return {
      x: align === "end" ? anchor.right - r.width : anchor.left,
      y: fits ? anchor.bottom + GAP : anchor.top - GAP - r.height,
    };
  };
}

function clamp(p: Point, r: DOMRect): Point {
  return {
    x: Math.max(GAP, Math.min(p.x, window.innerWidth - r.width - GAP)),
    y: Math.max(GAP, Math.min(p.y, window.innerHeight - r.height - GAP)),
  };
}

/**
 * A panel over everything, so no scrolling or clipping parent cuts it off. It is placed once, on
 * mount: give it a new `key` for a new anchor. Clicks in `owner` (the trigger) do not close it.
 */
export function FloatingPanel({
  place,
  owner,
  onClose,
  className = "min-w-48 rounded-lg border border-line bg-elevated p-1 shadow-xl",
  style,
  children,
}: {
  place: (r: DOMRect) => Point;
  owner?: RefObject<HTMLElement | null>;
  onClose: () => void;
  className?: string;
  style?: CSSProperties;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<Point | null>(null);

  useLayoutEffect(() => {
    const r = ref.current?.getBoundingClientRect();
    if (r) setPos(clamp(place(r), r));
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  useDismiss(owner ? [ref, owner] : [ref], true, onClose, true);

  return createPortal(
    <div
      ref={ref}
      data-overlay
      onClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.preventDefault()}
      className={clsx("fixed z-[60]", className)}
      style={{ ...style, ...(pos ? { left: pos.x, top: pos.y } : { left: 0, top: 0, visibility: "hidden" }) }}
    >
      {children}
    </div>,
    document.body,
  );
}
