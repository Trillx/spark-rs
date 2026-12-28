// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import type { FolderView } from "../types.ts";
import {
  EMOJI_CHOICES,
  LIST_ICONS,
  firstEmoji,
  folderInitials,
  isListIcon,
  listIcon,
  loadIcons,
  searchIcons,
} from "./listIcons.ts";

// The sidebar's own imports leave out ".ts", as Vite allows and Node doesn't.
registerHooks({
  resolve: (specifier, context, next) =>
    /^\.\.?\//.test(specifier) && !/\.\w+$/.test(specifier) ? next(`${specifier}.ts`, context) : next(specifier, context),
});
const saved = new Map<string, string>();
Object.assign(globalThis, {
  localStorage: { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => void saved.set(k, v) },
});
const sidebar = await import("./sidebar.ts");

const folder = (id: number): FolderView => ({
  id,
  account: 1,
  name: `Folder ${id}`,
  selectable: true,
  synced: true,
  hasOlder: false,
});

test("typed or pasted text gives its first emoji, whole", () => {
  assert.equal(firstEmoji("📦"), "📦");
  assert.equal(firstEmoji("  📦🚚 Orders"), "📦");
  assert.equal(firstEmoji("👨‍👩‍👧‍👦 home"), "👨‍👩‍👧‍👦");
  assert.equal(firstEmoji("👍🏽"), "👍🏽");
  assert.equal(firstEmoji("🇺🇸🇫🇷"), "🇺🇸");
  assert.equal(firstEmoji("1️⃣"), "1️⃣");
});

test("a symbol that can be text or emoji is saved as an emoji", () => {
  assert.equal(firstEmoji("❤"), "❤️");
  assert.equal(firstEmoji("❤️"), "❤️");
  assert.equal(firstEmoji("⭐"), "⭐");
});

test("text that doesn't start with an emoji gives none", () => {
  for (const text of ["", "  ", "a", "7", "#", "Orders 📦", "é", "日", "🇺", `📦${"\u0301".repeat(200)}`]) {
    assert.equal(firstEmoji(text), undefined, JSON.stringify(text));
  }
});

test("only icons this version can draw are valid", () => {
  assert.ok(isListIcon("icon:truck"));
  assert.ok(isListIcon("emoji:📦"));
  for (const value of ["icon:nope", "icon:constructor", "icon:", "emoji:", "emoji:abc", "emoji:📦📦", "truck", 7, null]) {
    assert.ok(!isListIcon(value), String(value));
  }
});

test("the picker's icons have an id of their own, and its emoji can be saved", () => {
  assert.equal(new Set(LIST_ICONS.map((c) => c.id)).size, LIST_ICONS.length);
  for (const { emoji } of EMOJI_CHOICES) assert.ok(isListIcon(`emoji:${emoji}`), emoji);
});

test("search finds icons by name and keyword", () => {
  const ids = (query: string) => searchIcons(query).map((c) => c.id);
  assert.ok(ids("TRUCK").includes("truck"));
  assert.ok(ids("invoice").includes("receipt"));
  assert.deepEqual(ids("credit pay"), ["credit-card"]);
  assert.deepEqual(ids("zzz"), []);
  assert.equal(ids(" ").length, LIST_ICONS.length);
});

test("saved icons are kept for folders, smart folders and Auto-Labels only", () => {
  assert.deepEqual(
    loadIcons({ "folder:1": "icon:truck", "smart:a": "emoji:📦", "auto:invoice": "icon:receipt", sent: "icon:star", "folder:2": "icon:gone" }),
    { "folder:1": "icon:truck", "smart:a": "emoji:📦", "auto:invoice": "icon:receipt" },
  );
  for (const damaged of [undefined, null, "x", 3, []]) assert.deepEqual(loadIcons(damaged), {});
});

test("a list's look is the user's icon, or its own", () => {
  const own = LIST_ICONS.find((c) => c.id === "folder")!.Icon;
  const layout = { icons: { "folder:1": "icon:truck", "folder:2": "emoji:📦", "folder:4": "icon:gone" }, colors: { "folder:1": "#ff5b5b" } };
  const look = (key: `folder:${number}`) => listIcon(key, layout, { Icon: own, color: "#123456" });
  assert.deepEqual(look("folder:1"), { Icon: LIST_ICONS.find((c) => c.id === "truck")!.Icon, color: "#ff5b5b", chosen: true });
  assert.deepEqual(look("folder:2"), { Icon: own, emoji: "📦", color: "#123456", chosen: true });
  assert.deepEqual(look("folder:3"), { Icon: own, color: "#123456", chosen: false });
  assert.deepEqual(look("folder:4"), look("folder:3"));
});

test("initials tell plain folders apart", () => {
  assert.equal(folderInitials("Purchase Orders 2026"), "PO");
  assert.equal(folderInitials("finance"), "Fi");
  assert.equal(folderInitials("📦 Shipping"), "Sh");
  assert.equal(folderInitials("R&D"), "RD");
  assert.equal(folderInitials("X"), "X");
  assert.equal(folderInitials("📦"), "");
});

test("the layout saves icons, and loads without the damaged ones", () => {
  sidebar.saveLayout(sidebar.setIcon(sidebar.loadLayout(), "folder:1", "icon:truck"));
  assert.deepEqual(sidebar.loadLayout().icons, { "folder:1": "icon:truck" });
  const [key, value] = [...saved][0];
  saved.set(key, value.replace("icon:truck", "icon:gone"));
  assert.deepEqual(sidebar.loadLayout().icons, {});
  // A layout saved before icons.
  saved.set(key, JSON.stringify({ favorites: ["pins"] }));
  assert.deepEqual(sidebar.loadLayout().icons, {});
});

test("an icon can be removed, and goes with its list", () => {
  let layout = sidebar.setIcon(sidebar.DEFAULT_LAYOUT, "folder:1", "icon:truck");
  layout = sidebar.setIcon(layout, "folder:2", "emoji:📦");
  assert.deepEqual(sidebar.setIcon(layout, "folder:1", undefined).icons, { "folder:2": "emoji:📦" });
  // Folder 1 isn't in the sidebar; its icon still goes when the folder does.
  assert.deepEqual(sidebar.pruneLayout(layout, [folder(2)]).icons, { "folder:2": "emoji:📦" });
  const [added, key] = sidebar.addSmartFolder(layout, "Big", "has:attachment");
  const id = sidebar.smartIdOf(key)!;
  assert.ok(!(key in sidebar.removeSmartFolder(sidebar.setIcon(added, key, "icon:star"), id).icons));
});

test("a smart folder's search can be changed", () => {
  const layout = sidebar.editSmartFolder(sidebar.DEFAULT_LAYOUT, "attachments", "from:dana");
  assert.deepEqual(layout.smartFolders[0], { id: "attachments", name: "Attachments", query: "from:dana" });
  assert.equal(layout.smartFolders[1], sidebar.DEFAULT_LAYOUT.smartFolders[1]);
});
