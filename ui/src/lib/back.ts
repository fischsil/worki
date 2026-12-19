import { useEffect, useRef } from "react";

const layers: (() => void)[] = [];
// A reload keeps the history entries pushed before it.
let entries: number = history.state?.worki ?? 0;
let ignoredPops = 0;
let pending = false;

addEventListener("popstate", () => {
  if (ignoredPops > 0) {
    ignoredPops--;
    return;
  }
  entries = Math.max(0, entries - 1);
  layers.pop()?.();
});

// Settled a tick later, so a layer that closes and reopens at once (React's StrictMode remount)
// leaves the history alone instead of racing an async history.back() against pushState.
function settle() {
  if (pending) return;
  pending = true;
  setTimeout(() => {
    pending = false;
    for (; entries < layers.length; entries++) history.pushState({ worki: entries + 1 }, "");
    if (entries > layers.length) {
      ignoredPops++;
      history.go(layers.length - entries);
      entries = layers.length;
    }
  });
}

/** While `open`, the browser's Back (the back button and gesture on phones) calls `close` instead of
 * leaving worki. Layers stack: Back closes the one opened last. */
export function useBackCloses(open: boolean, close: () => void) {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!open) return;
    const layer = () => latest.current();
    layers.push(layer);
    settle();
    return () => {
      const at = layers.indexOf(layer);
      if (at < 0) return;
      layers.splice(at, 1);
      settle();
    };
  }, [open]);
}
