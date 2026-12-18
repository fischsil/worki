import clsx from "clsx";
import { RefreshCw } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

const threshold = 72;

function atTop(target: EventTarget | null, root: HTMLElement) {
  if (!(target instanceof Element) || target.closest("input, textarea, [contenteditable], .touch-none")) return false;
  for (let node: Element | null = target; node && node !== root; node = node.parentElement)
    if (node.scrollTop > 0) return false;
  return true;
}

/** Reloads the page when the user pulls down from the top of the content, as a browser does
 * where `overscroll-behavior: none` turned that off (ADR 0022). */
export function PullToReload({ className, children }: { className?: string; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pull, setPull] = useState(0);
  const [reloading, setReloading] = useState(false);

  useEffect(() => {
    const root = ref.current!;
    let start: { x: number; y: number } | null = null;
    let distance = 0;
    let pulling = false;

    const reset = () => {
      start = null;
      distance = 0;
      pulling = false;
      setPull(0);
    };
    const onStart = (e: TouchEvent) => {
      reset();
      if (e.touches.length === 1 && atTop(e.target, root)) start = { x: e.touches[0].clientX, y: e.touches[0].clientY };
    };
    const onMove = (e: TouchEvent) => {
      if (!start) return;
      const dx = e.touches[0].clientX - start.x;
      const dy = e.touches[0].clientY - start.y;
      if (!pulling) {
        if (Math.abs(dx) < 4 && Math.abs(dy) < 4) return;
        if (dy <= 0 || Math.abs(dx) > dy) {
          start = null;
          return;
        }
        pulling = true;
      }
      if (e.cancelable) e.preventDefault();
      distance = Math.max(0, dy) / 2;
      setPull(distance);
    };
    const onEnd = () => {
      if (pulling && distance >= threshold) {
        setReloading(true);
        location.reload();
      } else reset();
    };

    const listening = new AbortController();
    const { signal } = listening;
    root.addEventListener("touchstart", onStart, { passive: true, signal });
    root.addEventListener("touchmove", onMove, { passive: false, signal });
    root.addEventListener("touchend", onEnd, { signal });
    root.addEventListener("touchcancel", reset, { signal });
    return () => listening.abort();
  }, []);

  return (
    <div ref={ref} className={clsx("relative", className)}>
      {pull > 0 && (
        <div
          className="pointer-events-none absolute inset-x-0 top-0 z-30 flex justify-center pt-safe"
          style={{ transform: `translateY(${Math.min(pull, threshold) - 40}px)` }}
        >
          <span className="rounded-full border border-line bg-elevated p-2 shadow-xl">
            <RefreshCw
              size={18}
              className={clsx(pull >= threshold ? "text-accent" : "text-faint", reloading && "animate-spin")}
              style={reloading ? undefined : { transform: `rotate(${pull * 4}deg)`, opacity: Math.min(1, pull / threshold) }}
            />
          </span>
        </div>
      )}
      {children}
    </div>
  );
}
