// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import type { AccountView, FolderView, Message } from "../types.ts";

// The lists' own imports leave out ".ts", as Vite allows and Node doesn't.
registerHooks({
  resolve: (specifier, context, next) =>
    /^\.\.?\//.test(specifier) && !/\.\w+$/.test(specifier) ? next(`${specifier}.ts`, context) : next(specifier, context),
});
Object.assign(globalThis, { localStorage: { getItem: () => null, setItem: () => {} } });
const { buildList, listCount, sidebarCounts } = await import("./layout.ts");
const { listAccount, listFolderIds } = await import("./sidebar.ts");

const WORK = 1;
const HOME = 2;
const accounts = [
  { id: WORK, email: "me@work.test", label: "Work" },
  { id: HOME, email: "me@home.test", label: "Home" },
] as AccountView[];
const folder = (id: number, account: number, more: Partial<FolderView> = {}): FolderView => ({
  id,
  account,
  name: `Folder ${id}`,
  selectable: true,
  synced: true,
  hasOlder: false,
  ...more,
});
const folders = [
  folder(10, WORK),
  folder(20, HOME),
  folder(11, WORK, { role: "trash" }),
  folder(21, HOME, { role: "trash" }),
  folder(12, WORK, { label: 5 }),
  folder(22, HOME, { label: 5 }),
];
const mail = (id: number, account: number, more: Partial<Message>) =>
  ({
    id,
    account,
    from: "Sam",
    address: "sam@x.test",
    subject: `Email ${id}`,
    snippet: "",
    timestamp: 1_700_000_000_000 + id,
    state: "inbox",
    unread: true,
    pinned: false,
    ...more,
  }) as Message;
const messages = [
  mail(1, WORK, { state: "aside" }),
  mail(2, HOME, { state: "aside" }),
  mail(3, HOME, { state: "aside" }),
  mail(4, WORK, { pinned: true, attachment: true }),
  mail(5, HOME, { pinned: true, attachment: true }),
];
const ctx = {
  accounts,
  folders,
  smartFolders: [{ id: "files", name: "Files", query: "has:attachment" }],
  seen: [5, 4],
} as unknown as NonNullable<Parameters<typeof buildList>[3]>;
const list = (key: Parameters<typeof listAccount>[0], account: number | "all") =>
  buildList(messages, { folder: key, account, mode: "simple", sub: null, search: null, showDone: false }, new Set(), ctx);

test("in one account, the other lists show only its mail", () => {
  assert.deepEqual(list("aside", WORK).order, [1]);
  assert.equal(list("aside", WORK).title, "Set Aside · Work");
  assert.deepEqual(list("aside", "all").order.toSorted(), [1, 2, 3]);
  assert.deepEqual(list("pins", HOME).order, [5]);
  assert.deepEqual(list("smart:files", WORK).order, [4]);
  assert.deepEqual(list("seen", WORK).order, [4]);
});

test("the account stays from list to list, and a folder of another account changes it", () => {
  assert.equal(listAccount("aside", WORK, folders), WORK);
  assert.equal(listAccount("reminders", WORK, folders), WORK);
  assert.equal(listAccount("folder:10", WORK, folders), WORK);
  assert.equal(listAccount("folder:20", WORK, folders), HOME);
  assert.equal(listAccount("folder:20", "all", folders), "all");
});

test("the sidebar counts the account's mail; a folder has one count", () => {
  const counts = sidebarCounts(messages, ["aside", "folder:20"], ctx);
  assert.equal(listCount(counts, "aside", "all"), 3);
  assert.equal(listCount(counts, "aside", WORK), 1);
  assert.equal(listCount({ ...counts, lists: { "folder:20": 4 } }, "folder:20", WORK), 4);
  // None there, rather than the total.
  assert.equal(listCount({ ...counts, listAccounts: { aside: { [HOME]: 2 } } }, "aside", WORK), 0);
});

test("only the account's server folders are behind a narrowed list", () => {
  assert.deepEqual(listFolderIds("trash", folders, WORK), [11]);
  assert.deepEqual(listFolderIds("label:5", folders, HOME), [22]);
  assert.deepEqual(listFolderIds("label:5", folders), [12, 22]);
});
