import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";

/** Where a menu or popover opens, and what had been right-clicked: focus goes back there after Esc. */
export interface PopupPoint {
  x: number;
  y: number;
  opener?: HTMLElement;
}

/**
 * A menu or popover opened at the pointer: kept inside the window, and closed by a click outside it or by Esc,
 * which closes nothing behind it.
 */
export function usePopupAt<T extends HTMLElement>(
  at: PopupPoint,
  onClose: () => void,
): [RefObject<T | null>, { left: number; top: number }, () => void] {
  const ref = useRef<T>(null);
  const [position, setPosition] = useState({ left: at.x, top: at.y });
  const latest = useRef({ onClose, opener: at.opener });
  latest.current = { onClose, opener: at.opener };
  /** Closes it from the keyboard. */
  const dismiss = useRef(() => {
    const { onClose, opener } = latest.current;
    onClose();
    if (opener?.isConnected) opener.focus();
  }).current;

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setPosition({
      left: Math.max(8, Math.min(at.x, window.innerWidth - el.offsetWidth - 8)),
      top: Math.max(8, Math.min(at.y, window.innerHeight - el.offsetHeight - 8)),
    });
  }, [at.x, at.y]);

  useEffect(() => {
    const onPointer = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) latest.current.onClose();
    };
    // Capture phase, so Esc closes this and nothing behind it.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      dismiss();
    };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onPointer);
      window.removeEventListener("keydown", onKey, true);
    };
  }, []);

  return [ref, position, dismiss];
}
