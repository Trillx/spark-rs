// Settings → Appearance → Row height: how tall the email list's rows are. Comfortable rows have
// the sender, the subject and a line of preview; compact ones leave out the preview's line, so more
// emails fit. A preference of this machine, like the theme.

import { useSyncExternalStore } from "react";

export type RowHeight = "comfortable" | "compact";

/** In px. The list places rows it hasn't rendered by these, so a row is exactly as tall. */
export const ROW_PX: Record<RowHeight, number> = { comfortable: 70, compact: 50 };

const KEY = "spark-rs.rowHeight";
const listeners = new Set<() => void>();

export function loadRowHeight(): RowHeight {
  return localStorage.getItem(KEY) === "compact" ? "compact" : "comfortable";
}

export function saveRowHeight(height: RowHeight) {
  localStorage.setItem(KEY, height);
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  // Another window changed it.
  const stored = (e: StorageEvent) => (e.key === null || e.key === KEY) && listener();
  listeners.add(listener);
  window.addEventListener("storage", stored);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", stored);
  };
}

/** The setting, kept current as it changes here or in another window. */
export function useRowHeight() {
  return useSyncExternalStore(subscribe, loadRowHeight);
}
