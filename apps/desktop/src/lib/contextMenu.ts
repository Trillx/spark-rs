import type { LucideIcon } from "lucide-react";
import type { ActionId } from "./shortcuts";

// A menu as plain data, what the keyboard does in it, and where it goes.
// `components/ContextMenu.tsx` draws it.

export interface MenuEntry {
  /** Its name among its neighbors, so the highlight stays on it when the menu changes under it. */
  id: string;
  label: string;
  Icon?: LucideIcon;
  /** The key that does the same, shown beside it. */
  shortcut?: ActionId;
  /** Text beside it when there's no shortcut, e.g. a snooze time. */
  detail?: string;
  /** For one that turns something on or off: whether it's on, for all it's about or only some. */
  checked?: boolean | "mixed";
  /** A dot of this color before its name, e.g. a label's. */
  color?: string;
  /** Red, for what blocks or can't be undone. */
  danger?: boolean;
  /** What choosing it does; an entry with `children` opens them instead. */
  run?: () => void;
  /** Its submenu. */
  children?: Menu;
}

/** Groups of entries, with a line between them. */
export type Menu = MenuEntry[][];

/**
 * The highlighted entry of each open menu, the first menu's first: one more
 * item than there are open submenus. Null where nothing is highlighted yet.
 */
export type MenuPath = readonly (string | null)[];

export const CLOSED_SUBMENUS: MenuPath = [null];

const find = (menu: Menu, id: string | null) => menu.flat().find((e) => e.id === id);

/** The menus open along `path`, as far as their entries are still there. */
export function openMenus(menu: Menu, path: MenuPath): Menu[] {
  const open = [menu];
  for (const id of path.slice(0, -1)) {
    const children = find(open[open.length - 1], id)?.children;
    if (!children) break;
    open.push(children);
  }
  return open;
}

/** What a key does: moves the highlight, chooses an entry, or closes the menu. */
export type MenuStep = { path: MenuPath } | { choose: MenuEntry } | "close";

/** The arrows, Home, End, Enter, Space and Esc; null for any other key. */
export function pressKey(menu: Menu, path: MenuPath, key: string): MenuStep | null {
  const { level, entries, current, at } = keyboardAt(menu, path);
  const to = (i: number): MenuStep => ({ path: [...path.slice(0, level), entries[i]?.id ?? null] });
  switch (key) {
    case "ArrowDown":
      return to((current + 1) % entries.length);
    case "ArrowUp":
      return to(current < 0 ? entries.length - 1 : (current - 1 + entries.length) % entries.length);
    case "Home":
      return to(0);
    case "End":
      return to(entries.length - 1);
    case "ArrowRight":
      return at?.children ? { path: intoSubmenu(path, level, at) } : { path };
    case "ArrowLeft":
      return { path: level > 0 ? path.slice(0, level) : [path[0] ?? null] };
    case "Enter":
    case " ":
      if (!at) return { path };
      return at.children ? { path: intoSubmenu(path, level, at) } : { choose: at };
    case "Escape":
      // Out of a submenu first, as in the system's menus.
      return level > 0 ? { path: path.slice(0, level) } : "close";
    default:
      return null;
  }
}

/** The next entry that starts with what was typed; one letter again goes on to the next with it. */
export function typeAhead(menu: Menu, path: MenuPath, typed: string): MenuPath {
  const { level, entries, current } = keyboardAt(menu, path);
  const text = typed.toLowerCase();
  const letter = [...text].every((c) => c === text[0]) ? text[0] : null;
  // Typing on keeps to an entry that still fits; a single letter always moves on.
  const start = letter ? current + 1 : Math.max(current, 0);
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[(start + i) % entries.length];
    if (entry.label.toLowerCase().startsWith(letter ?? text)) return [...path.slice(0, level), entry.id];
  }
  return path;
}

/** The menu the keyboard is in: a submenu the pointer only opened isn't it yet. */
function keyboardAt(menu: Menu, path: MenuPath) {
  const open = openMenus(menu, path);
  let level = Math.min(open.length, path.length) - 1;
  if (level > 0 && path[level] === null) level--;
  const entries = open[level].flat();
  const current = entries.findIndex((e) => e.id === path[level]);
  return { level, entries, current, at: entries[current] };
}

function intoSubmenu(path: MenuPath, level: number, entry: MenuEntry): MenuPath {
  return [...path.slice(0, level), entry.id, entry.children?.flat()[0]?.id ?? null];
}

interface Size {
  width: number;
  height: number;
}

/** How near the window's edge a menu comes. */
const MARGIN = 8;

const inside = (at: number, size: number, room: number) => Math.max(MARGIN, Math.min(at, room - size - MARGIN));

/** Where a menu opened at a point goes: right and down from it, or left of it by the window's right edge. */
export function placeMenu(at: { x: number; y: number }, menu: Size, room: Size) {
  const left = at.x + menu.width + MARGIN > room.width ? at.x - menu.width : at.x;
  return { left: inside(left, menu.width, room.width), top: inside(at.y, menu.height, room.height) };
}

/** Where a submenu goes: right of its entry, its first entry level with it, or on the left when there's no room. */
export function placeSubmenu(entry: { left: number; right: number; top: number }, menu: Size, room: Size) {
  const right = entry.right + 2;
  const left = right + menu.width + MARGIN > room.width ? entry.left - 2 - menu.width : right;
  return { left: inside(left, menu.width, room.width), top: inside(entry.top - 5, menu.height, room.height) };
}
