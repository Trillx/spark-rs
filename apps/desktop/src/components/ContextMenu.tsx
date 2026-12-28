import { Check, ChevronRight, Minus } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  CLOSED_SUBMENUS,
  openMenus,
  placeMenu,
  placeSubmenu,
  pressKey,
  typeAhead,
  type Menu,
  type MenuEntry,
  type MenuPath,
} from "../lib/contextMenu";
import { shortcutLabel } from "../lib/shortcuts";

/** A submenu opens once the pointer rests on its entry this long. */
const OPEN_MS = 120;
/** An open one stays this long as the pointer crosses other entries on its way there. */
const SWITCH_MS = 250;
/** Letters typed within this long of each other spell one entry's start. */
const TYPING_MS = 700;

interface Props {
  menu: Menu;
  /** Names it for screen readers. */
  label: string;
  /** A line at the top, e.g. "3 emails". */
  title?: string;
  /** Where the pointer asked for it, in the window. */
  x: number;
  y: number;
  /** What it's about: marked `data-menu-open` while it's open. */
  anchor: Element | null;
  onClose: () => void;
}

/**
 * A right-click menu at the pointer, kept inside the window. It has the
 * keyboard while it's open: arrows, Enter, Esc, and the first letters of an
 * entry. A press outside, a scroll under it or the window losing focus closes it.
 */
export default function ContextMenu({ menu, label, title, x, y, anchor, onClose }: Props) {
  const [path, setPath] = useState<MenuPath>(CLOSED_SUBMENUS);
  const levels = useRef<(HTMLUListElement | null)[]>([]);
  const timer = useRef<{ id: number; path: string } | null>(null);
  const typed = useRef({ text: "", at: 0 });
  const open = openMenus(menu, path);

  const entryAt = (level: number, id: string | null | undefined) =>
    id ? levels.current[level]?.querySelector<HTMLElement>(`[data-entry="${CSS.escape(id)}"]`) : null;

  // Every render: the entries can change while it's open, as mail comes in.
  useLayoutEffect(() => {
    const room = { width: window.innerWidth, height: window.innerHeight };
    open.forEach((_, level) => {
      const el = levels.current[level];
      if (!el) return;
      const size = { width: el.offsetWidth, height: el.offsetHeight };
      const from = level > 0 ? entryAt(level - 1, path[level - 1])?.getBoundingClientRect() : undefined;
      const { left, top } = from ? placeSubmenu(from, size, room) : placeMenu({ x, y }, size, room);
      el.style.left = `${left}px`;
      el.style.top = `${top}px`;
    });
  });

  // The highlighted entry has the focus. Once it closes, what had it before gets it back, ahead of
  // anything the chosen entry opens.
  useLayoutEffect(() => {
    const before = document.activeElement;
    return () => {
      if (before instanceof HTMLElement && before !== document.body) before.focus({ preventScroll: true });
    };
  }, []);
  useLayoutEffect(() => {
    const level = path.length - 1;
    const entry = entryAt(level, path[level]) ?? entryAt(level - 1, path[level - 1]) ?? levels.current[0];
    entry?.focus();
  }, [path]);

  useLayoutEffect(() => {
    anchor?.setAttribute("data-menu-open", "");
    return () => anchor?.removeAttribute("data-menu-open");
  }, [anchor]);

  function cancelTimer() {
    if (timer.current) window.clearTimeout(timer.current.id);
    timer.current = null;
  }
  useEffect(() => cancelTimer, []);

  function go(next: MenuPath) {
    cancelTimer();
    setPath(next);
  }

  function choose(entry: MenuEntry) {
    onClose();
    entry.run?.();
  }

  function later(next: MenuPath, ms: number) {
    const key = JSON.stringify(next);
    if (timer.current?.path === key) return;
    cancelTimer();
    timer.current = { path: key, id: window.setTimeout(() => go(next), ms) };
  }

  function hover(level: number, entry: MenuEntry) {
    const own = [...path.slice(0, level), entry.id];
    const wanted = entry.children ? [...own, null] : own;
    if (path[level] === entry.id) {
      if (!entry.children || path.length > level + 1) cancelTimer();
      else later(wanted, OPEN_MS);
    } else if (path.length > level + 1) later(wanted, SWITCH_MS);
    else {
      go(own);
      if (entry.children) later(wanted, OPEN_MS);
    }
  }

  function onKey(e: KeyboardEvent) {
    // A shortcut with Ctrl, Alt or ⌘ is the app's: it closes the menu.
    if (["Control", "Alt", "Meta", "Shift"].includes(e.key)) return;
    if (e.ctrlKey || e.metaKey || e.altKey) return onClose();
    // The app's single keys (E for Done…) wait until it's closed.
    e.stopPropagation();
    const now = Date.now();
    const typing = now - typed.current.at < TYPING_MS ? typed.current.text : "";
    const letter = e.key.length === 1 && (e.key !== " " || typing !== "");
    if (letter) {
      e.preventDefault();
      typed.current = { text: typing + e.key, at: now };
      return go(typeAhead(menu, path, typed.current.text));
    }
    if (e.key === "Tab" || e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      e.preventDefault();
      return onClose();
    }
    const step = pressKey(menu, path, e.key);
    if (!step) return;
    e.preventDefault();
    if (step === "close") onClose();
    else if ("choose" in step) choose(step.choose);
    else go(step.path);
  }

  const latest = useRef({ onKey, onClose, anchor });
  latest.current = { onKey, onClose, anchor };
  useEffect(() => {
    const inMenu = (e: Event) => e.target instanceof Node && levels.current.some((el) => el?.contains(e.target as Node));
    const close = () => latest.current.onClose();
    const onPointer = (e: PointerEvent) => {
      if (!inMenu(e)) close();
    };
    // The focus going into an email's frame blurs the window too, though it's still the one in use.
    const onBlur = () => {
      if (!document.hasFocus()) close();
    };
    const onScroll = (e: Event) => {
      // Only what moves the row away: the reader settling beside the list doesn't.
      const { anchor } = latest.current;
      if (!inMenu(e) && (!anchor || (e.target instanceof Node && e.target.contains(anchor)))) close();
    };
    // Capture phase, so Esc closes the menu and nothing behind it.
    const onKey = (e: KeyboardEvent) => latest.current.onKey(e);
    window.addEventListener("pointerdown", onPointer, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("blur", onBlur);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("pointerdown", onPointer, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("resize", close);
    };
  }, []);

  return open.map((groups, level) => (
    <ul
      key={level === 0 ? "menu" : `${level}-${path[level - 1]}`}
      ref={(el) => {
        levels.current[level] = el;
      }}
      role="menu"
      tabIndex={-1}
      aria-label={level === 0 ? label : (openEntry(open[level - 1], path[level - 1])?.label ?? label)}
      onPointerEnter={level > 0 ? cancelTimer : undefined}
      // Over the undo toast, which can still be up from the last thing done.
      className="menu menu-sm fixed z-[3010] max-h-[calc(100vh-16px)] min-w-52 max-w-96 flex-nowrap gap-0.5 overflow-y-auto rounded-box border border-hairline bg-popover p-1 text-[13px] text-base-content shadow-popup outline-none"
    >
      {level === 0 && title && (
        <li role="none" className="menu-title px-2 py-1 text-xs font-medium">
          {title}
        </li>
      )}
      {groups.flatMap((group, g) => [
        ...(g > 0 ? [<li key={`line-${g}`} role="separator" className="mx-1! my-0.5 h-px shrink-0 bg-hairline opacity-100!" />] : []),
        ...group.map((entry) => {
          const active = path[level] === entry.id;
          return (
            <li key={entry.id} role="none">
              <button
                role={entry.checked === undefined ? "menuitem" : "menuitemcheckbox"}
                aria-checked={entry.checked}
                data-entry={entry.id}
                tabIndex={-1}
                aria-haspopup={entry.children ? "menu" : undefined}
                aria-expanded={entry.children ? active && open.length > level + 1 : undefined}
                className={`flex! items-center gap-2 rounded-md outline-none ${active ? "bg-base-content/10" : "bg-transparent"} ${
                  entry.danger ? "text-error" : ""
                }`}
                // Moving, not entering: a menu that opens or scrolls under a still pointer keeps the keyboard's place.
                onPointerMove={() => hover(level, entry)}
                onClick={() => (entry.children ? go([...path.slice(0, level), entry.id, null]) : choose(entry))}
              >
                {entry.Icon && <entry.Icon size={15} />}
                {entry.checked !== undefined && (
                  <span className="grid size-[15px] shrink-0 place-items-center">
                    {entry.checked === "mixed" ? <Minus size={14} /> : entry.checked && <Check size={14} />}
                  </span>
                )}
                {entry.color && <span className="size-2.5 shrink-0 rounded-full" style={{ backgroundColor: entry.color }} />}
                <span className="min-w-0 flex-1 truncate text-left">{entry.label}</span>
                {(entry.shortcut || entry.detail) && (
                  <span className="shrink-0 whitespace-nowrap pl-3 text-xs text-text-2">
                    {entry.shortcut ? shortcutLabel(entry.shortcut) : entry.detail}
                  </span>
                )}
                {entry.children && <ChevronRight size={14} className="text-text-2" />}
              </button>
            </li>
          );
        }),
      ])}
    </ul>
  ));
}

const openEntry = (menu: Menu, id: string | null) => menu.flat().find((e) => e.id === id);
