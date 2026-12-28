// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Menu } from "./contextMenu.ts";
import { MENU_LABELS, emailMenu, labelMenu, reminderMenu, scheduledMenu, type EmailMenuRuns, type EmailMenuState } from "./emailMenu.ts";

const run = () => {};

const plain: EmailMenuState = {
  count: 1,
  draft: false,
  waiting: false,
  blocked: false,
  spam: false,
  deleted: false,
  done: false,
  aside: false,
  snoozed: false,
  unread: true,
  pinned: false,
  priority: false,
  muted: false,
  yours: false,
  canUnsubscribe: false,
};

/** What App gives for several emails. */
const several: EmailMenuRuns = {
  accept: run,
  block: run,
  done: run,
  read: run,
  pin: run,
  priority: run,
  aside: run,
  snooze: [{ key: "tomorrow", label: "Tomorrow", detail: "9:00 AM", run }],
  snoozeCustom: run,
  snoozeSomeday: run,
  unsnooze: run,
  remind: run,
  recentFolders: [{ id: "folder-4", label: "Receipts", run }],
  newFolder: run,
  moreFolders: run,
  notSpam: run,
  unsubscribe: run,
  trash: run,
};

const one: EmailMenuRuns = {
  ...several,
  reply: run,
  replyAll: run,
  forward: run,
  editDraft: run,
  sendDraft: run,
  acceptAndOpen: run,
  acceptAndDone: run,
  acceptDomain: run,
  blockDomain: run,
  mute: run,
  popOut: run,
  deleteForever: run,
};

const labels = (menu: Menu) => menu.map((group) => group.map((e) => e.label));
const flat = (menu: Menu) => labels(menu).flat();
const entry = (menu: Menu, id: string) => menu.flat().find((e) => e.id === id);

test("an email in the Inbox", () => {
  assert.deepEqual(labels(emailMenu(plain, one)), [
    ["Reply", "Reply All", "Forward"],
    ["Done", "Mark as Read", "Pin", "Mark as Priority", "Set Aside"],
    ["Snooze", "Remind Me…", "Mute Conversation", "Move to Folder"],
    ["Block Sender"],
    ["Open in a New Window"],
    ["Move to Trash"],
  ]);
});

test("the entries say what they'd change", () => {
  const menu = emailMenu(
    { ...plain, done: true, unread: false, pinned: true, priority: true, aside: true, muted: true, canUnsubscribe: true },
    one,
  );
  assert.deepEqual(labels(menu).slice(1, 4), [
    ["Move to Inbox", "Mark as Unread", "Unpin", "Remove from Priority", "Move back to Inbox"],
    ["Snooze", "Remind Me…", "Unmute Conversation", "Move to Folder"],
    ["Block Sender", "Unsubscribe"],
  ]);
});

test("a new sender's email asks about them first, and E is Accept and Done", () => {
  const menu = emailMenu({ ...plain, waiting: true, domain: "acme.com" }, one);
  assert.deepEqual(labels(menu)[0], ["Accept Sender", "Accept and Open", "Accept and Done", "Accept all from acme.com"]);
  assert.deepEqual(menu.flat().filter((e) => e.shortcut === "done").map((e) => e.id), ["accept-done"]);
  assert.ok(flat(menu).includes("Block all from acme.com"));
});

test("a blocked sender can be accepted, not blocked again", () => {
  const menu = emailMenu({ ...plain, blocked: true, domain: "acme.com" }, one);
  assert.deepEqual(labels(menu)[0], ["Accept Sender", "Accept all from acme.com"]);
  assert.ok(!flat(menu).some((l) => l.startsWith("Block")));
});

test("your own mail can't block you", () => {
  assert.equal(entry(emailMenu({ ...plain, yours: true }, one), "block-sender"), undefined);
});

test("spam and trash", () => {
  const spam = flat(emailMenu({ ...plain, spam: true }, one));
  assert.ok(spam.includes("Not Spam") && spam.includes("Move to Trash") && spam.includes("Delete Forever"));
  const trash = emailMenu({ ...plain, deleted: true }, one);
  assert.deepEqual(labels(trash)[5], ["Delete Forever"]);
  assert.equal(entry(trash, "trash")?.danger, true);
});

test("one email's card in a conversation trashes just that email", () => {
  const trash = entry(emailMenu({ ...plain, card: true }, one), "trash");
  assert.equal(trash?.label, "Move This Email to Trash");
  // Its key would take the whole conversation.
  assert.equal(trash?.shortcut, undefined);
});

test("a draft is finished, sent or discarded", () => {
  assert.deepEqual(labels(emailMenu({ ...plain, draft: true }, one)), [
    ["Edit Draft", "Send Draft"],
    ["Pin", "Mark as Priority"],
    ["Discard Draft"],
  ]);
});

test("several emails: nothing that's only for one", () => {
  assert.deepEqual(labels(emailMenu({ ...plain, count: 3 }, several)), [
    ["Done", "Mark as Read", "Pin", "Mark as Priority", "Set Aside"],
    ["Snooze", "Remind Me…", "Move to Folder"],
    ["Block Senders"],
    ["Move to Trash"],
  ]);
  assert.deepEqual(labels(emailMenu({ ...plain, count: 2, draft: true }, several)), [
    ["Pin", "Mark as Priority"],
    ["Discard Drafts"],
  ]);
  // New senders' mail, where only one email has Accept and Done.
  assert.ok(flat(emailMenu({ ...plain, count: 2, waiting: true }, several)).includes("Done"));
});

test("Snooze has the presets with their times, and Discard Snooze for snoozed mail", () => {
  const snooze = entry(emailMenu({ ...plain, snoozed: true }, one), "snooze")!.children!;
  assert.deepEqual(labels(snooze), [["Discard Snooze"], ["Tomorrow"], ["Someday", "Pick a time…"]]);
  assert.equal(entry(snooze, "tomorrow")?.detail, "9:00 AM");
});

test("Move to Folder has recent folders, a new one and the picker; only the picker across accounts", () => {
  const move = entry(emailMenu(plain, one), "move")!;
  assert.deepEqual(labels(move.children!), [["Receipts"], ["New Folder…", "More folders…"]]);
  const mixed = entry(emailMenu({ ...plain, count: 2 }, { ...several, newFolder: undefined }), "move")!;
  assert.equal(mixed.label, "Move to Folder…");
  assert.equal(mixed.run, several.moreFolders);
});

test("Label and Create Rule show once they're handed in, after Move to Folder", () => {
  const menu = emailMenu(plain, { ...one, labels: [[{ id: "label-1", label: "Family", run }]], createRule: run });
  assert.deepEqual(labels(menu)[2], [
    "Snooze",
    "Remind Me…",
    "Mute Conversation",
    "Move to Folder",
    "Label",
    "Create Rule from This Email…",
  ]);
  assert.deepEqual(labels(entry(menu, "label")!.children!), [["Family"]]);
});

test("the Label submenu checks what's on and leaves long lists to the picker", () => {
  const label = (id: number) => ({ id, name: `L${id}`, color: "#3d8bff", description: "", ai: false });
  const toggled: [number, boolean][] = [];
  const toggle = (l: { id: number }, on: boolean) => void toggled.push([l.id, on]);
  const few = labelMenu([label(1), label(2), label(3)], new Map([[1, "on"], [2, "mixed"]] as const), toggle, run);
  assert.deepEqual(few[0].map((e) => e.checked), [true, "mixed", false]);
  for (const e of few[0]) e.run!();
  assert.deepEqual(toggled, [[1, false], [2, true], [3, true]]);
  assert.deepEqual(labels(few)[1], ["New Label…"]);
  assert.deepEqual(labels(labelMenu([], new Map(), toggle, run)), [["New Label…"]]);
  const many = Array.from({ length: 20 }, (_, i) => label(i + 1));
  const long = labelMenu(many, new Map([[20, "on"]] as const), toggle, run);
  assert.equal(long[0].length, MENU_LABELS);
  assert.equal(long[0].at(-1)?.label, "L20");
  assert.deepEqual(labels(long)[1], ["New or more labels…"]);
});

test("ids are their own in every menu, and no group is empty", () => {
  for (const state of [plain, { ...plain, waiting: true, spam: true, domain: "acme.com" }, { ...plain, draft: true }]) {
    const menu = emailMenu(state, one);
    const ids = menu.flat().map((e) => e.id);
    assert.equal(new Set(ids).size, ids.length);
    assert.ok(menu.every((group) => group.length > 0));
  }
});

test("the planned lists' rows", () => {
  assert.deepEqual(labels(scheduledMenu({ edit: run, sendNow: run, reschedule: run, cancel: run })), [
    ["Edit", "Send Now", "Change the Time…"],
    ["Don't Send (Keep in Drafts)"],
  ]);
  assert.deepEqual(labels(reminderMenu({ change: run, remove: run })), [["Change the Time…"], ["Remove the Reminder"]]);
  assert.equal(labels(reminderMenu({ open: run, change: run, remove: run }))[0][0], "Open Email");
});
