import {
  AlarmClock,
  Archive,
  ArrowDownLeft,
  Ban,
  CalendarClock,
  Clock,
  FileText,
  Folder,
  FolderSearch,
  History,
  Pin,
  Send,
  ShieldAlert,
  Tag,
  Trash2,
  type LucideIcon,
} from "lucide-react";
import type { AccountId, AutoLabel, FolderRole, FolderView, Label, Message, MessagePatch } from "../types";
import { AUTO_LABELS } from "./autoLabels";
import { isDraft } from "./drafts";
import { loadIcons } from "./listIcons";
import { SIDEBAR_DEFAULT } from "./panes";
import { hasLabel, sidebarInk } from "./userLabels";

// What the sidebar holds, like Spark's: a top section without a label, a
// "Folders" section, Recents (lists opened from the folder picker), and the
// smart folders (saved searches). Unlike Spark, the lists of the
// Auto-Labels and the user's own labels get a section of their own, so they
// don't mix with the server's folders. A display
// preference of this machine, so it lives in localStorage like the theme.

/** Lists every account shares. Server-backed ones gather each account's folder with `role`. */
export type SystemList =
  | "pins"
  | "snoozed"
  | "aside"
  | "drafts"
  | "sent"
  | "archive"
  | "spam"
  | "trash"
  | "blocked"
  | "seen"
  | "scheduled"
  | "reminders";

/**
 * Any list the message list can show: the Inbox, a shared list, a server folder, a smart folder, or
 * the mail with an Auto-Label or one of the user's labels.
 */
export type ListKey =
  | "inbox"
  | SystemList
  | `folder:${number}`
  | `smart:${string}`
  | `auto:${AutoLabel}`
  | `label:${number}`;

export const SYSTEM_LISTS: Record<SystemList, { label: string; Icon: LucideIcon; role?: FolderRole }> = {
  pins: { label: "Pins", Icon: Pin },
  snoozed: { label: "Snoozed", Icon: Clock },
  aside: { label: "Set Aside", Icon: ArrowDownLeft },
  drafts: { label: "Drafts", Icon: FileText, role: "drafts" },
  sent: { label: "Sent", Icon: Send, role: "sent" },
  archive: { label: "Archive", Icon: Archive, role: "archive" },
  spam: { label: "Spam", Icon: ShieldAlert, role: "spam" },
  trash: { label: "Trash", Icon: Trash2, role: "trash" },
  blocked: { label: "Blocked", Icon: Ban, role: "blocked" },
  seen: { label: "Recently Seen", Icon: History },
  scheduled: { label: "Scheduled", Icon: CalendarClock },
  reminders: { label: "Reminders", Icon: AlarmClock },
};

/** Lists of what's planned rather than mail: Send Later's queue and the reminders. */
export const isPlannedList = (key: ListKey) => key === "scheduled" || key === "reminders";

/** "All Folders" order in the folder picker. */
export const SYSTEM_ORDER = Object.keys(SYSTEM_LISTS) as SystemList[];

export interface SmartFolder {
  id: string;
  name: string;
  /** Search syntax, as typed in the search field. */
  query: string;
}

export interface SidebarLayout {
  /** The top section, right under the Inbox. */
  favorites: ListKey[];
  /** The "Folders" section: any list but a label's. */
  folders: ListKey[];
  /** The "Labels" section: only the lists of Auto-Labels and the user's labels. */
  labels: ListKey[];
  /** Lists opened from the folder picker without adding them, newest first. */
  recents: ListKey[];
  smartFolders: SmartFolder[];
  hiddenBadges: ListKey[];
  /** Icon colors chosen for folders and smart folders. */
  colors: Partial<Record<ListKey, string>>;
  /** Icons chosen for folders, smart folders and Auto-Labels' lists: "icon:truck" or "emoji:📦" (lib/listIcons.ts). */
  icons: Partial<Record<ListKey, string>>;
  /** Lists showing what's under them: a row per account, or a folder's subfolders. The Inbox at first. */
  expanded: ListKey[];
  recentsOpen: boolean;
  labelsOpen: boolean;
  /** The folder picker's "Use Ctrl to add multiple folders" tip was closed. */
  tipHidden: boolean;
  /** Docked rather than the rail. */
  locked: boolean;
  width: number;
  /** Auto-Labels whose list was put in the sidebar once: removed, it stays out. */
  autoOffered: AutoLabel[];
  /** The same for the user's own labels, by id. */
  labelOffered: number[];
}

export const RECENTS_MAX = 5;

/** Spark's label colors. */
export const FOLDER_COLORS = ["#ff5b5b", "#ff9f2e", "#f5c400", "#3ccb6e", "#2cc5d2", "#3d8bff", "#9a6bff", "#ff6bc6"];

export const DEFAULT_LAYOUT: SidebarLayout = {
  favorites: ["pins", "drafts", "sent", "trash"],
  folders: ["archive"],
  labels: [],
  recents: [],
  smartFolders: [
    { id: "attachments", name: "Attachments", query: "has:attachment" },
    { id: "today-unread", name: "Today's Unread", query: "is:unread date:today" },
  ],
  hiddenBadges: [],
  colors: {},
  icons: {},
  expanded: ["inbox"],
  recentsOpen: true,
  labelsOpen: true,
  tipHidden: false,
  locked: false,
  width: SIDEBAR_DEFAULT,
  autoOffered: [],
  labelOffered: [],
};

const STORAGE_KEY = "spark-rs.sidebar";

/** The saved layout, with defaults for anything missing or damaged. */
export function loadLayout(): SidebarLayout {
  try {
    const parsed = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null") as
      | (Partial<SidebarLayout> & { inboxOpen?: boolean })
      | null;
    if (!parsed || typeof parsed !== "object") return DEFAULT_LAYOUT;
    // Before `expanded`, only the Inbox could show its accounts.
    const { inboxOpen, ...saved } = parsed;
    const keys = (value: unknown, fallback: ListKey[]) =>
      Array.isArray(value) ? value.filter((k): k is ListKey => typeof k === "string") : fallback;
    const folders = keys(saved.folders, DEFAULT_LAYOUT.folders);
    // Before the Auto-Labels section, their lists were in Folders.
    const labels = [...keys(saved.labels, []), ...folders].filter(isLabelList);
    return {
      ...DEFAULT_LAYOUT,
      ...saved,
      expanded: keys(saved.expanded, inboxOpen === false ? [] : DEFAULT_LAYOUT.expanded),
      favorites: keys(saved.favorites, DEFAULT_LAYOUT.favorites),
      folders: folders.filter((k) => !isLabelList(k)),
      labels: [...new Set(labels)],
      recents: keys(saved.recents, []),
      hiddenBadges: keys(saved.hiddenBadges, []),
      smartFolders: Array.isArray(saved.smartFolders) ? saved.smartFolders : DEFAULT_LAYOUT.smartFolders,
      colors: saved.colors && typeof saved.colors === "object" ? saved.colors : {},
      icons: loadIcons(saved.icons),
      autoOffered: Array.isArray(saved.autoOffered) ? saved.autoOffered.filter((l) => l in AUTO_LABELS) : [],
      labelOffered: Array.isArray(saved.labelOffered) ? saved.labelOffered.filter((id) => typeof id === "number") : [],
    };
  } catch {
    return DEFAULT_LAYOUT;
  }
}

export function saveLayout(layout: SidebarLayout) {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(layout));
}

export const folderKey = (id: number): ListKey => `folder:${id}`;
export const smartKey = (id: string): ListKey => `smart:${id}`;

export function folderIdOf(key: ListKey): number | undefined {
  return key.startsWith("folder:") ? Number(key.slice(7)) : undefined;
}

export function smartIdOf(key: ListKey): string | undefined {
  return key.startsWith("smart:") ? key.slice(6) : undefined;
}

export const autoKey = (label: AutoLabel): ListKey => `auto:${label}`;

export function autoLabelOf(key: ListKey): AutoLabel | undefined {
  const label = key.startsWith("auto:") ? key.slice(5) : undefined;
  return label !== undefined && label in AUTO_LABELS ? (label as AutoLabel) : undefined;
}

export const labelKey = (id: number): ListKey => `label:${id}`;

/** The user's label a list is for, by id. */
export function labelIdOf(key: ListKey): number | undefined {
  return key.startsWith("label:") ? Number(key.slice(6)) : undefined;
}

/** The list of an Auto-Label or of one of the user's labels. */
export const isLabelList = (key: ListKey) => autoLabelOf(key) !== undefined || labelIdOf(key) !== undefined;

/**
 * Brings the sidebar in line with the user's labels: a new one's list goes in the Labels section the
 * first time (one the user took out stays out), and a deleted one's leaves. The same layout if nothing
 * changed.
 */
export function syncLabels(layout: SidebarLayout, labels: readonly Label[]): SidebarLayout {
  const ids = new Set(labels.map((l) => l.id));
  const gone = [...sidebarKeys(layout), ...layout.hiddenBadges].filter((k) => {
    const id = labelIdOf(k);
    return id !== undefined && !ids.has(id);
  });
  let next = gone.length ? forget(layout, new Set(gone)) : layout;
  if (next.labelOffered.some((id) => !ids.has(id))) {
    next = { ...next, labelOffered: next.labelOffered.filter((id) => ids.has(id)) };
  }
  for (const { id } of labels) {
    if (next.labelOffered.includes(id)) continue;
    next = { ...next, labelOffered: [...next.labelOffered, id] };
    if (inSidebar(next, labelKey(id))) continue;
    // After the user's other labels, before the Auto-Labels.
    const at = Math.max(-1, ...next.labels.map((k, i) => (labelIdOf(k) === undefined ? -1 : i))) + 1;
    const placed = [...next.labels.slice(0, at), labelKey(id), ...next.labels.slice(at)];
    next = { ...next, labels: placed, recents: without(next.recents, labelKey(id)) };
  }
  return next;
}

/**
 * Lists for Auto-Labels that mail has now: each goes in the sidebar's Labels section the first
 * time, as Spark adds them. One the user took out stays out.
 */
export function offerAutoLabels(layout: SidebarLayout, labels: Iterable<AutoLabel>): SidebarLayout {
  let next = layout;
  for (const label of labels) {
    if (next.autoOffered.includes(label)) continue;
    next = { ...addToSidebar(next, autoKey(label)), autoOffered: [...next.autoOffered, label] };
  }
  return next;
}

export function isSystemList(key: ListKey): key is SystemList {
  return key in SYSTEM_LISTS;
}

/** Added to the sidebar (top section, Folders or Labels), not just recent. */
export function inSidebar(layout: SidebarLayout, key: ListKey) {
  return layout.favorites.includes(key) || layout.folders.includes(key) || layout.labels.includes(key);
}

/** Every list placed in the sidebar, Recents included. */
export function sidebarKeys(layout: SidebarLayout): ListKey[] {
  return [...layout.favorites, ...layout.folders, ...layout.labels, ...layout.recents];
}

/** The lists the sidebar has rows for: those placed in it, and the subfolders open under them. */
export function shownKeys(layout: SidebarLayout, folders: FolderView[]): ListKey[] {
  const placed = sidebarKeys(layout);
  return [...new Set([...placed, ...placed.flatMap((k) => openSubfolders(layout, k, folders))])];
}

/** Where a list goes below the top section: a label's in Labels, any other in Folders. */
export const homeSection = (key: ListKey): "folders" | "labels" => (isLabelList(key) ? "labels" : "folders");

/** Whether a list can be put in a section. The top section takes any. */
export const accepts = (section: SidebarSection, key: ListKey) =>
  section === "favorites" || section === homeSection(key);

const without = (keys: ListKey[], key: ListKey) => keys.filter((k) => k !== key);

/** Adds a list to the end of Folders or Labels (out of Recents); no change if it's already there. */
export function addToSidebar(layout: SidebarLayout, key: ListKey): SidebarLayout {
  if (inSidebar(layout, key)) return layout;
  const section = homeSection(key);
  return { ...layout, [section]: [...layout[section], key], recents: without(layout.recents, key) };
}

export function removeFromSidebar(layout: SidebarLayout, key: ListKey): SidebarLayout {
  return {
    ...layout,
    favorites: without(layout.favorites, key),
    folders: without(layout.folders, key),
    labels: without(layout.labels, key),
    recents: without(layout.recents, key),
  };
}

/** Moves a list to the end of the top section. */
export function pinToTop(layout: SidebarLayout, key: ListKey): SidebarLayout {
  const rest = removeFromSidebar(layout, key);
  return { ...rest, favorites: [...rest.favorites, key] };
}

/** Moves a list from the top section to the start of Folders or Labels. */
export function removeFromTop(layout: SidebarLayout, key: ListKey): SidebarLayout {
  const rest = removeFromSidebar(layout, key);
  const section = homeSection(key);
  return { ...rest, [section]: [key, ...rest[section]] };
}

/** The sections a list can be dragged into. */
export type SidebarSection = "favorites" | "folders" | "labels";

/**
 * Dragging a list to position `index` of a section, counted before the move.
 * It leaves wherever it was, Recents included. No change if the section doesn't take it.
 */
export function moveInSidebar(layout: SidebarLayout, key: ListKey, section: SidebarSection, index: number): SidebarLayout {
  if (!accepts(section, key)) return layout;
  const from = layout[section].indexOf(key);
  const at = from >= 0 && from < index ? index - 1 : index;
  const rest = removeFromSidebar(layout, key);
  const list = [...rest[section]];
  list.splice(at, 0, key);
  return { ...rest, [section]: list };
}

/** A list opened from the folder picker: it goes to the top of Recents unless it's in the sidebar. */
export function visit(layout: SidebarLayout, key: ListKey): SidebarLayout {
  if (inSidebar(layout, key)) return layout;
  return { ...layout, recents: [key, ...without(layout.recents, key)].slice(0, RECENTS_MAX) };
}

/** The Inbox and the shared lists can show a row per account; folders belong to one already. */
export function hasAccountRows(key: ListKey) {
  return key === "inbox" || (isSystemList(key) && key !== "seen" && !isPlannedList(key));
}

/**
 * The account a list opens narrowed to while the user is in `account`: that one, wherever they go
 * from its inbox, except that a server folder of another account takes them to its own.
 */
export function listAccount(key: ListKey, account: AccountId | "all", folders: FolderView[]): AccountId | "all" {
  if (account === "all") return "all";
  return folders.find((f) => f.id === folderIdOf(key))?.account ?? account;
}

export function toggleExpanded(layout: SidebarLayout, key: ListKey): SidebarLayout {
  const open = layout.expanded.includes(key);
  return { ...layout, expanded: open ? without(layout.expanded, key) : [...layout.expanded, key] };
}

export function toggleBadge(layout: SidebarLayout, key: ListKey): SidebarLayout {
  const hidden = layout.hiddenBadges.includes(key);
  return { ...layout, hiddenBadges: hidden ? without(layout.hiddenBadges, key) : [...layout.hiddenBadges, key] };
}

export function setColor(layout: SidebarLayout, key: ListKey, color: string | undefined): SidebarLayout {
  const colors = { ...layout.colors };
  if (color) colors[key] = color;
  else delete colors[key];
  return { ...layout, colors };
}

/** `icon` as saved in the layout; none goes back to the list's own. */
export function setIcon(layout: SidebarLayout, key: ListKey, icon: string | undefined): SidebarLayout {
  const icons = { ...layout.icons };
  if (icon) icons[key] = icon;
  else delete icons[key];
  return { ...layout, icons };
}

/** Saves a search as a smart folder in the Folders section. Returns its key too. */
export function addSmartFolder(layout: SidebarLayout, name: string, query: string): [SidebarLayout, ListKey] {
  const id = `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
  const key = smartKey(id);
  const next = { ...layout, smartFolders: [...layout.smartFolders, { id, name, query }] };
  return [addToSidebar(next, key), key];
}

export function renameSmartFolder(layout: SidebarLayout, id: string, name: string): SidebarLayout {
  return { ...layout, smartFolders: layout.smartFolders.map((f) => (f.id === id ? { ...f, name } : f)) };
}

/** Changes the search a smart folder shows. */
export function editSmartFolder(layout: SidebarLayout, id: string, query: string): SidebarLayout {
  return { ...layout, smartFolders: layout.smartFolders.map((f) => (f.id === id ? { ...f, query } : f)) };
}

export function removeSmartFolder(layout: SidebarLayout, id: string): SidebarLayout {
  const key = smartKey(id);
  return {
    ...forget(layout, new Set([key])),
    smartFolders: layout.smartFolders.filter((f) => f.id !== id),
  };
}

/**
 * Drops server folders that no longer exist (deleted, or their account removed), and Gmail labels that
 * are one of the user's labels now: those are listed under Labels. One in the top section stays there,
 * as its label's list.
 */
export function pruneLayout(before: SidebarLayout, folders: FolderView[]): SidebarLayout {
  const labels = new Map(folders.flatMap((f) => (f.label == null ? [] : [[folderKey(f.id), labelKey(f.label)] as const])));
  const layout = before.favorites.some((k) => labels.has(k))
    ? {
        ...before,
        favorites: [...new Set(before.favorites.map((k) => labels.get(k) ?? k))],
        labels: before.labels.filter((k) => !before.favorites.some((f) => labels.get(f) === k)),
      }
    : before;
  const exists = new Set(folders.filter((f) => f.label == null).map((f) => folderKey(f.id)));
  // A folder can have a color or an icon without being in the sidebar.
  const styled = [...Object.keys(layout.colors), ...Object.keys(layout.icons)] as ListKey[];
  const gone = new Set(
    [...sidebarKeys(layout), ...layout.expanded, ...styled].filter((k) => k.startsWith("folder:") && !exists.has(k)),
  );
  return gone.size ? forget(layout, gone) : layout;
}

function forget(layout: SidebarLayout, keys: Set<ListKey>): SidebarLayout {
  const keep = (list: ListKey[]) => list.filter((k) => !keys.has(k));
  const colors = { ...layout.colors };
  const icons = { ...layout.icons };
  for (const key of keys) {
    delete colors[key];
    delete icons[key];
  }
  return {
    ...layout,
    favorites: keep(layout.favorites),
    folders: keep(layout.folders),
    labels: keep(layout.labels),
    recents: keep(layout.recents),
    hiddenBadges: keep(layout.hiddenBadges),
    expanded: keep(layout.expanded),
    colors,
    icons,
  };
}

/**
 * The server folders a list shows mail from: a folder itself, or each
 * account's folder for a shared list (only `account`'s when it's narrowed).
 * For one of the user's labels, the Gmail labels it is, narrowed the same way.
 */
export function listFolderIds(key: ListKey, folders: FolderView[], account?: AccountId): number[] {
  const id = folderIdOf(key);
  if (id !== undefined) return [id];
  const own = folders.filter((f) => account === undefined || f.account === account);
  const label = labelIdOf(key);
  if (label !== undefined) return own.filter((f) => f.label === label).map((f) => f.id);
  const role = isSystemList(key) ? SYSTEM_LISTS[key].role : undefined;
  if (!role) return [];
  return own.filter((f) => f.role === role).map((f) => f.id);
}

/**
 * Server folders starred into the sidebar (its top section or Folders), in sidebar order. Their
 * unread mail shows in the Inbox as a card each (RiverCity fork): mail filed away by server rules
 * would otherwise never reach the Inbox.
 */
export function starredFolders(layout: SidebarLayout, folders: FolderView[]): ListKey[] {
  return [...layout.favorites, ...layout.folders].filter((key) => {
    const id = folderIdOf(key);
    const folder = id === undefined ? undefined : folders.find((f) => f.id === id);
    return folder !== undefined && folder.selectable && !folder.role;
  });
}

/** Folders to keep in sync: every list the sidebar shows, plus the open one. */
export function watchedFolderIds(layout: SidebarLayout, folders: FolderView[], open: ListKey): number[] {
  const keys = new Set([...shownKeys(layout, folders), open]);
  const ids = new Set([...keys].flatMap((k) => listFolderIds(k, folders)));
  return [...ids].sort((a, b) => a - b);
}

export interface ListInfo {
  label: string;
  Icon: LucideIcon;
  /** The account a server folder belongs to. */
  account?: AccountId;
  folder?: FolderView;
  smart?: SmartFolder;
  /** For a row's tooltip, e.g. "Projects / Q4 · Work". */
  detail?: string;
  /** Its icon's color unless the user chose one for its list: a label's. */
  color?: string;
}

/** How to show a list; `undefined` if it names a folder, smart folder or label that's gone. */
export function listInfo(
  key: ListKey,
  folders: FolderView[],
  smartFolders: SmartFolder[],
  accountLabel: (id: AccountId) => string = () => "",
  labels: readonly Label[] = [],
): ListInfo | undefined {
  if (key === "inbox") return { label: "Inbox", Icon: Folder };
  if (isSystemList(key)) return SYSTEM_LISTS[key];
  const folderId = folderIdOf(key);
  if (folderId !== undefined) {
    const folder = folders.find((f) => f.id === folderId);
    if (!folder) return undefined;
    const path = folderPath(folder, folders);
    const account = accountLabel(folder.account);
    return {
      label: folder.name,
      Icon: Folder,
      account: folder.account,
      folder,
      detail: [path, account].filter(Boolean).join(" · "),
    };
  }
  const label = autoLabelOf(key);
  if (label) return { label: AUTO_LABELS[label].name, Icon: Tag, color: AUTO_LABELS[label].color, detail: "Auto-Label" };
  const labelId = labelIdOf(key);
  if (labelId !== undefined) {
    const own = labels.find((l) => l.id === labelId);
    return own && { label: own.name, Icon: Tag, color: sidebarInk(own.color), detail: own.description || undefined };
  }
  const smart = smartFolders.find((f) => f.id === smartIdOf(key));
  return smart && { label: smart.name, Icon: FolderSearch, smart, detail: smart.query };
}

/** "Projects / Q4" for a nested folder. */
export function folderPath(folder: FolderView, folders: FolderView[]) {
  const names = [folder.name];
  let parent = folders.find((f) => f.id === folder.parent);
  for (let depth = 0; parent && depth < 20; depth++) {
    names.unshift(parent.name);
    parent = folders.find((f) => f.id === parent!.parent);
  }
  return names.join(" / ");
}

/**
 * Folders the user made: what the folder picker lists per account. Shared lists cover the rest, and
 * the Labels section the Gmail labels that are one of the user's labels.
 */
export const isUserFolder = (f: FolderView) => f.role == null && f.label == null;

/** How deep the sidebar shows subfolders. */
export const SUBFOLDER_DEPTH = 10;

/** A server folder's own folders, which its sidebar row can show under it. */
export function subfolders(key: ListKey, folders: FolderView[]): FolderView[] {
  const id = folderIdOf(key);
  return id === undefined ? [] : folders.filter((f) => f.parent === id && isUserFolder(f));
}

/** The subfolders showing under a sidebar list, theirs included, as far as each is expanded. */
export function openSubfolders(layout: SidebarLayout, key: ListKey, folders: FolderView[], depth = 1): ListKey[] {
  if (depth > SUBFOLDER_DEPTH || !layout.expanded.includes(key)) return [];
  return subfolders(key, folders).flatMap((f) => {
    const sub = folderKey(f.id);
    return [sub, ...openSubfolders(layout, sub, folders, depth + 1)];
  });
}

/**
 * What dropping a message on a sidebar list does, or `undefined` if the list
 * doesn't take it: a folder of another account, a list it's already in, or
 * one that can't be moved to (Sent, Snoozed, smart folders…). `account` is
 * an account row's.
 */
export function dropPatch(
  m: Message,
  key: ListKey,
  folders: FolderView[],
  account?: AccountId,
): MessagePatch | undefined {
  if (account !== undefined && account !== m.account) return undefined;
  // A draft can only be thrown away.
  if (isDraft(m, folders)) return key === "trash" ? { state: "deleted" } : undefined;
  switch (key) {
    case "inbox":
      return m.state === "inbox" ? undefined : { state: "inbox" };
    case "archive":
      // On one a reminder brought back, it ends the reminder.
      return m.state === "done" && !m.reminder ? undefined : { state: "done" };
    case "trash":
      return m.state === "deleted" ? undefined : { state: "deleted" };
    case "pins":
      return m.pinned ? undefined : { pinned: true };
    case "spam": {
      const spam = folders.find((f) => f.account === m.account && f.role === "spam");
      return !spam || (m.state === "filed" && m.folder === spam.id) ? undefined : { folder: spam.id };
    }
  }
  const folder = folders.find((f) => f.id === folderIdOf(key));
  if (!folder || !isUserFolder(folder) || !folder.selectable || folder.account !== m.account) return undefined;
  return m.state === "filed" && m.folder === folder.id ? undefined : { folder: folder.id };
}

/** The user's label that dropping a message on a sidebar list puts on it; undefined if it has it already. */
export function dropLabel(m: Message, key: ListKey, folders: FolderView[]): number | undefined {
  const label = labelIdOf(key);
  return label === undefined || hasLabel(m, label) || isDraft(m, folders) ? undefined : label;
}

/** Recently opened messages, newest first, for Recently Seen. */
const SEEN_KEY = "spark-rs.seen";
export const SEEN_MAX = 50;

export function loadSeen(): number[] {
  try {
    const saved = JSON.parse(localStorage.getItem(SEEN_KEY) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id): id is number => typeof id === "number") : [];
  } catch {
    return [];
  }
}

export function saveSeen(ids: number[]) {
  localStorage.setItem(SEEN_KEY, JSON.stringify(ids.slice(0, SEEN_MAX)));
}
