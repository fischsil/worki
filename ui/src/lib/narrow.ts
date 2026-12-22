import { useSyncExternalStore } from "react";

const query = window.matchMedia("(max-width: 767px)");

const subscribe = (onChange: () => void) => {
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
};

/** Whether the window is phone-sized, where the app uses its mobile shell (ADR 0022). */
export const isNarrow = () => query.matches;
export const useNarrow = () => useSyncExternalStore(subscribe, isNarrow);

/** Autofocus opens the soft keyboard on a touch screen, so only a mouse gets it. */
export const canAutoFocus = () => window.matchMedia("(hover: hover) and (pointer: fine)").matches;
