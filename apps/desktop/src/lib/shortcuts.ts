// Spark-style shortcuts. Single keys only; no chords.

import type { CardId, Tip } from "./tooltip";

export type ActionId =
  | "next"
  | "prev"
  | "open"
  | "close"
  | "done"
  | "snooze"
  | "remind"
  | "pin"
  | "aside"
  | "read"
  | "priority"
  | "replyAll"
  | "reply"
  | "forward"
  | "compose"
  | "search"
  | "sidebar"
  | "command"
  | "settings"
  | "summarize"
  | "summarizeDetailed"
  | "summarizeActions"
  | "toggleDone"
  | "trash"
  | "modeFocused"
  | "modeCards"
  | "modeSimple"
  | "pageDown"
  | "pageUp"
  | "top"
  | "bottom"
  | "selectAll"
  | "selectNext"
  | "selectPrev"
  | "acceptSender"
  | "acceptAndOpen"
  | "acceptAll"
  | "acceptDomain"
  | "blockSender"
  | "blockAll"
  | "blockDomain"
  | "zoomIn"
  | "zoomOut"
  | "zoomReset"
  | "move"
  | "label"
  | "findInThread"
  | "openInNewWindow"
  | "assistant"
  | "shortcuts";

interface Binding {
  /** `KeyboardEvent.key`, lowercased for letters. */
  key?: string;
  /** `KeyboardEvent.code`, for digits under Alt where `key` varies by layout. */
  code?: string;
  /** Cmd on macOS, Ctrl elsewhere. */
  mod?: boolean;
  alt?: boolean;
  shift?: boolean;
}

export const IS_MAC = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
export const IS_LINUX = /Linux/.test(navigator.platform);

const SHORTCUTS: Record<ActionId, Binding[]> = {
  /** J and K too, as in Gmail. */
  next: [{ key: "ArrowDown" }, { key: "j" }, { key: "ArrowRight" }],
  prev: [{ key: "ArrowUp" }, { key: "k" }, { key: "ArrowLeft" }],
  open: [{ key: "Enter" }],
  close: [{ key: "Escape" }],
  done: [{ key: "e" }],
  snooze: [{ key: "s" }],
  remind: [{ key: "h" }],
  pin: [{ key: "d" }],
  aside: [{ key: "g" }],
  read: [{ key: "u" }],
  priority: [{ key: "i" }],
  replyAll: [{ key: "r" }],
  reply: [{ key: "r", shift: true }],
  forward: [{ key: "f" }],
  compose: [{ key: "c" }, { key: "n", mod: true }],
  search: [{ key: "f", mod: true }],
  sidebar: [{ key: "/" }],
  command: [{ key: "k", mod: true }],
  settings: [{ key: ",", mod: true }],
  /** Summarize: Short, Detailed and Action Points. */
  summarize: [{ key: "s", mod: true, shift: true }],
  summarizeDetailed: [{ key: "d", mod: true, shift: true }],
  summarizeActions: [{ key: "a", mod: true, shift: true }],
  toggleDone: [{ key: "e", mod: true }],
  trash: [{ key: "Delete" }, { key: "Backspace" }],
  modeFocused: [{ code: "Digit1", mod: true, alt: true }],
  modeCards: [{ code: "Digit2", mod: true, alt: true }],
  modeSimple: [{ code: "Digit3", mod: true, alt: true }],
  pageDown: [{ key: "PageDown" }],
  pageUp: [{ key: "PageUp" }],
  top: [{ key: "Home" }, { key: "ArrowUp", mod: true }],
  bottom: [{ key: "End" }, { key: "ArrowDown", mod: true }],
  /** Selecting conversations for a batch action: all of the list, or one more below or above. */
  selectAll: [{ key: "a", mod: true }],
  selectNext: [{ key: "ArrowDown", shift: true }, { key: "j", shift: true }],
  selectPrev: [{ key: "ArrowUp", shift: true }, { key: "k", shift: true }],
  /** The Gatekeeper's, as in Spark. E is Accept and Done for an email from a new sender. */
  acceptSender: [{ key: "t", mod: true }],
  acceptAndOpen: [{ key: "t" }],
  acceptAll: [{ key: "t", mod: true, shift: true }],
  acceptDomain: [{ code: "KeyT", mod: true, alt: true, shift: true }],
  blockSender: [{ key: "b", mod: true }],
  blockAll: [{ key: "b", mod: true, shift: true }],
  blockDomain: [{ code: "KeyB", mod: true, alt: true, shift: true }],
  /** Ctrl+= or Ctrl++ (with Shift, or on the keypad), Ctrl+- and Ctrl+0. */
  zoomIn: [{ key: "=", mod: true }, { key: "+", mod: true, shift: true }, { key: "+", mod: true }],
  zoomOut: [{ key: "-", mod: true }],
  zoomReset: [{ key: "0", mod: true }],
  /** Move to folder. */
  move: [{ key: "m" }],
  /** The label picker, as in Gmail. */
  label: [{ key: "l" }],
  /** Search in the open conversation. */
  findInThread: [{ key: "f", mod: true, shift: true }],
  /** Spark's "Open Thread in a new Window". */
  openInNewWindow: [{ code: "KeyN", mod: true, alt: true }],
  /** The AI Assistant's panel: Spark's own on macOS. */
  assistant: [{ key: "c", mod: true, shift: true }],
  /** The list of these shortcuts. */
  shortcuts: [{ key: "?" }],
};

function bindingMatches(b: Binding, e: KeyboardEvent) {
  const mod = IS_MAC ? e.metaKey : e.ctrlKey;
  const otherMod = IS_MAC ? e.ctrlKey : e.metaKey;
  if (Boolean(b.mod) !== mod || otherMod || Boolean(b.alt) !== e.altKey) return false;
  // "/" needs Shift on many non-US layouts and "?" on nearly all, so Shift is ignored for them.
  if (b.key !== "/" && b.key !== "?" && Boolean(b.shift) !== e.shiftKey) return false;
  if (b.code) return e.code === b.code;
  const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  return key === b.key;
}

export function matchShortcut(e: KeyboardEvent): ActionId | null {
  for (const [id, bindings] of Object.entries(SHORTCUTS) as [ActionId, Binding[]][]) {
    if (bindings.some((b) => bindingMatches(b, e))) return id;
  }
  return null;
}

/** True for shortcuts with Cmd/Ctrl, which still work while a plain input has focus. */
export function isModShortcut(e: KeyboardEvent) {
  return IS_MAC ? e.metaKey : e.ctrlKey;
}

/** What Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y ask for; null for other keys. */
export function undoCommand(
  e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">,
): "undo" | "redo" | null {
  if (!e.ctrlKey || e.metaKey || e.altKey) return null;
  const key = e.key.toLowerCase();
  if (key === "z") return e.shiftKey ? "redo" : "undo";
  return key === "y" && !e.shiftKey ? "redo" : null;
}

const KEY_NAMES: Record<string, string> = {
  ArrowDown: "↓",
  ArrowUp: "↑",
  ArrowRight: "→",
  ArrowLeft: "←",
  Escape: "Esc",
  Delete: "Del",
  Backspace: IS_MAC ? "⌫" : "Backspace",
  Enter: "Enter",
  PageDown: "PgDn",
  PageUp: "PgUp",
  Home: "Home",
  End: "End",
};

/** Display text for keys, e.g. "Ctrl+Shift+A". */
export function bindingLabel(b: Binding) {
  const key = b.code ? b.code.replace(/^(Digit|Key)/, "") : (KEY_NAMES[b.key!] ?? b.key!.toUpperCase());
  if (IS_MAC) return `${b.shift ? "⇧" : ""}${b.alt ? "⌥" : ""}${b.mod ? "⌘" : ""}${key}`;
  return [b.mod && "Ctrl", b.alt && "Alt", b.shift && "Shift", key].filter(Boolean).join("+");
}

/** Display text for an action's primary binding, e.g. "Shift+R" or "Ctrl+K". */
export function shortcutLabel(id: ActionId) {
  return bindingLabel(SHORTCUTS[id][0]);
}

/** Display text for all of an action's bindings, or the first `count`. */
function shortcutLabels(id: ActionId, count?: number) {
  return SHORTCUTS[id].slice(0, count).map(bindingLabel);
}

/** Every action that has a shortcut. */
export const ACTION_IDS = Object.keys(SHORTCUTS) as ActionId[];

/** A tooltip with the action's shortcut, optionally as a feature card. Spark shows hints in tooltips, not a footer. */
export function hint(label: string, id: ActionId, card?: CardId): Tip {
  return { label, keys: shortcutLabel(id), card };
}

/** Where single-key shortcuts must not fire. */
export function isTypingTarget(target: EventTarget | null) {
  return target instanceof Element && target.closest("input, textarea, select, [contenteditable='true']") !== null;
}

/** The composer and dialogs handle their own keys. */
export function isInsideOverlay(target: EventTarget | null) {
  return target instanceof Element && target.closest("[data-composer], dialog, [role='dialog']") !== null;
}

/** In the composer itself, not a dialog over it. */
export function isWriting(target: EventTarget | null) {
  return target instanceof Element && target.closest("dialog, [role='dialog']")?.hasAttribute("data-composer") === true;
}

// ---- the list of shortcuts (?) ----
// The app's own keys come from `SHORTCUTS`; the composer's, the calendar's and the mouse's are written out here.

export interface ShortcutRow {
  label: string;
  /** The actions it stands for, when it's one of the app's own. */
  actions: ActionId[];
  /** Each a way to do it. */
  keys: string[];
}

export interface ShortcutGroup {
  title: string;
  rows: ShortcutRow[];
}

/** One of the app's own; `count` leaves out bindings past that many. */
const row = (label: string, action: ActionId, count?: number): ShortcutRow => ({
  label,
  actions: [action],
  keys: shortcutLabels(action, count),
});
/** Two that go together, by their first `ways` keys: next and previous. */
const pair = (label: string, a: ActionId, b: ActionId, ways = 1): ShortcutRow => {
  const [first, second] = [shortcutLabels(a, ways), shortcutLabels(b, ways)];
  return { label, actions: [a, b], keys: first.flatMap((key, i) => [key, second[i]]) };
};
const keys = (label: string, ...bindings: (Binding | string)[]): ShortcutRow => ({
  label,
  actions: [],
  keys: bindings.map((b) => (typeof b === "string" ? b : bindingLabel(b))),
});

const MOD = IS_MAC ? "⌘" : "Ctrl+";

export const CALENDAR_GROUP = "Calendar";
export const SELECTING_GROUP = "Selecting";

export const SHORTCUT_GROUPS: ShortcutGroup[] = [
  {
    title: "Getting around",
    rows: [
      row("Every command", "command"),
      row("This list", "shortcuts"),
      row("Search", "search"),
      pair("Next, previous email", "next", "prev", 2),
      row("Open", "open"),
      row("Close or go back", "close"),
      pair("Page down, up", "pageDown", "pageUp"),
      row("To the top", "top"),
      row("To the bottom", "bottom"),
      row("Find in conversation", "findInThread"),
      row("Open in a new window", "openInNewWindow"),
      row("Sidebar", "sidebar"),
      row("AI Assistant", "assistant"),
      row("Settings", "settings"),
    ],
  },
  {
    title: "The email",
    rows: [
      row("Done, or back to Inbox", "done"),
      row("Snooze", "snooze"),
      row("Remind me", "remind"),
      row("Pin", "pin"),
      row("Set Aside", "aside"),
      row("Read or unread", "read"),
      row("Priority", "priority"),
      row("Move to folder", "move"),
      row("Label", "label"),
      row("Move to Trash", "trash"),
      keys("Undo, step by step", { key: "z", mod: true }),
      keys("Menu", { key: "F10", shift: true }, "Right-click"),
    ],
  },
  {
    title: "Writing",
    rows: [
      row("New email", "compose"),
      row("Reply all", "replyAll"),
      row("Reply", "reply"),
      row("Forward", "forward"),
      keys("Send", { key: "Enter", mod: true }),
      keys("Attach files", { key: "a", mod: true, shift: true }),
      keys("Add Cc", { key: "c", mod: true, shift: true }),
      keys("Add Bcc", { key: "b", mod: true, shift: true }),
      keys("Use a template", { key: "t", mod: true, shift: true }),
      keys("Link", { key: "k", mod: true, shift: true }),
      keys("Bulleted list", { key: "8", mod: true, shift: true }),
      keys("Numbered list", { key: "7", mod: true, shift: true }),
      keys("Quote", { key: "9", mod: true, shift: true }),
      keys("Clear formatting", { key: "\\", mod: true }),
      keys("Paste as plain text", { key: "v", mod: true, shift: true }),
    ],
  },
  {
    title: SELECTING_GROUP,
    rows: [
      row("Select all", "selectAll"),
      row("Add the next", "selectNext"),
      row("Add the previous", "selectPrev"),
      keys("Add or take off one", `${MOD}click`),
      keys("Select up to here", IS_MAC ? "⇧click" : "Shift+click"),
    ],
  },
  {
    title: "New senders",
    rows: [
      row("Accept", "acceptSender"),
      row("Accept and open", "acceptAndOpen"),
      row("Accept the domain", "acceptDomain"),
      row("Accept everyone", "acceptAll"),
      row("Block", "blockSender"),
      row("Block the domain", "blockDomain"),
      row("Block everyone", "blockAll"),
    ],
  },
  {
    title: "+AI summaries",
    rows: [
      row("Short", "summarize"),
      row("Detailed", "summarizeDetailed"),
      row("Action points", "summarizeActions"),
    ],
  },
  {
    title: "View",
    rows: [
      row("Show or hide Done", "toggleDone"),
      row("Focused list", "modeFocused"),
      row("Unread cards", "modeCards"),
      row("Simple list", "modeSimple"),
      pair("Zoom in, out", "zoomIn", "zoomOut"),
      row("Actual size", "zoomReset"),
    ],
  },
  {
    title: CALENDAR_GROUP,
    rows: [
      keys("New event", { key: "e", mod: true }),
      keys("Today", { key: "t" }),
      keys("Day, week, month", { key: "d" }, { key: "w" }, { key: "m" }),
      keys("Earlier, later", { key: "ArrowLeft" }, { key: "ArrowRight" }),
      keys("Copy the open event", { key: "c", mod: true }),
      keys("Delete the open event", { key: "Delete" }),
      keys("Close the calendar", { key: "Escape" }),
    ],
  },
];

/** The rows that have every word typed in their name, their group's name or their keys. */
export function findShortcuts(groups: ShortcutGroup[], query: string): ShortcutGroup[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return groups
    .map((g) => ({
      ...g,
      rows: g.rows.filter((r) => {
        const text = `${g.title} ${r.label} ${r.keys.join(" ")}`.toLowerCase();
        return words.every((w) => text.includes(w));
      }),
    }))
    .filter((g) => g.rows.length);
}
