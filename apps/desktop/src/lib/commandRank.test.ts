import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { RECENT_SHOWN, loadRecentCommands, rankCommands, recentCommands, rememberCommand } from "./commandRank.ts";

const store = new Map<string, string>();
Object.defineProperty(globalThis, "localStorage", {
  value: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) },
});
beforeEach(() => store.clear());

const COMMANDS = [
  { id: "done", label: "Done", keywords: "archive" },
  { id: "snooze-tomorrow", label: "Snooze until tomorrow", keywords: "later" },
  { id: "snooze", label: "Snooze…", keywords: "later" },
  { id: "aside", label: "Set Aside" },
  { id: "trash", label: "Move to Trash", keywords: "delete remove" },
  { id: "find", label: "Find in Conversation", keywords: "search text" },
  { id: "search", label: "Search", keywords: "find" },
  { id: "go-done", label: "Go to Done", keywords: "folder" },
  { id: "settings", label: "Settings", keywords: "preferences" },
];
const ids = (query: string, recent?: string[]) => rankCommands(COMMANDS, query, recent).map((c) => c.id);

test("a name typed whole comes first, then names that start with it", () => {
  assert.deepEqual(ids("search"), ["search", "find"]);
  assert.deepEqual(ids("snooze"), ["snooze", "snooze-tomorrow"]);
  assert.deepEqual(ids("done"), ["done", "go-done"]);
});

test("words match in any order, in the name or the keywords", () => {
  assert.deepEqual(ids("tomorrow snooze"), ["snooze-tomorrow"]);
  assert.deepEqual(ids("delete"), ["trash"]);
  assert.deepEqual(ids("  FIND  "), ["find", "search"]);
  assert.deepEqual(ids("nothing"), []);
});

test("equal matches go by last use, then as listed", () => {
  assert.deepEqual(ids("set"), ["aside", "settings"]);
  assert.deepEqual(ids("set", ["settings"]), ["settings", "aside"]);
  // Use doesn't beat a better match.
  assert.equal(ids("search", ["find"])[0], "search");
});

test("with nothing typed, every command is listed as given", () => {
  assert.deepEqual(ids(" "), COMMANDS.map((c) => c.id));
});

test("recent commands are the latest that are on offer", () => {
  assert.deepEqual(recentCommands(COMMANDS, ["gone", "search", "done"]).map((c) => c.id), ["search", "done"]);
  assert.equal(recentCommands(COMMANDS, COMMANDS.map((c) => c.id)).length, RECENT_SHOWN);
});

test("each command is remembered once, and none that sends, deletes or blocks", () => {
  for (const id of ["done", "search", "done", "trash", "draft-send", "send-again", "block-sender", "empty"]) rememberCommand(id);
  assert.deepEqual(loadRecentCommands(), ["done", "search"]);
});

test("what's saved can be broken", () => {
  store.set("spark-rs:recent-commands", "{");
  assert.deepEqual(loadRecentCommands(), []);
  store.set("spark-rs:recent-commands", '["done",3]');
  assert.deepEqual(loadRecentCommands(), ["done"]);
});
