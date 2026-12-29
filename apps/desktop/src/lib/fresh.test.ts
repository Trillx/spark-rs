// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import type { Message } from "../types.ts";

// The lists' own imports leave out ".ts", as Vite allows and Node doesn't.
registerHooks({
  resolve: (specifier, context, next) =>
    /^\.\.?\//.test(specifier) && !/\.\w+$/.test(specifier) ? next(`${specifier}.ts`, context) : next(specifier, context),
});
Object.assign(globalThis, { localStorage: { getItem: () => null, setItem: () => {} } });
const { buildList } = await import("./layout.ts");

const mail = (id: number, more: Partial<Message> = {}) =>
  ({
    id,
    account: 1,
    conversation: "a",
    category: "people",
    from: "Sam",
    address: "sam@x.test",
    subject: "",
    snippet: "",
    timestamp: 1_700_000_000_000 + id,
    state: "inbox",
    unread: false,
    pinned: false,
    priority: false,
    ...more,
  }) as Message;

/** What the Inbox's one row for these emails lights up for. */
const fresh = (...messages: Message[]) => {
  const list = buildList(messages, { account: "all", folder: "inbox", mode: "cards", showDone: true, search: null } as never, new Set());
  assert.equal(list.threads.size, 1);
  return [...list.threads.values()][0].fresh;
};

test("a reply lights up a Priority or pinned conversation, until it's read", () => {
  assert.deepEqual(fresh(mail(1, { priority: true }), mail(2, { priority: true, unread: true })), { count: 1, newest: 2 });
  assert.deepEqual(fresh(mail(1, { pinned: true }), mail(2, { unread: true }), mail(3, { unread: true })), {
    count: 2,
    newest: 3,
  });
  assert.equal(fresh(mail(1, { priority: true }), mail(2, { priority: true })), undefined);
});

test("the rest of the list keeps to its unread dot", () => {
  assert.equal(fresh(mail(1), mail(2, { unread: true })), undefined);
  assert.equal(fresh(mail(1, { priority: true, muted: true, unread: true })), undefined);
  assert.equal(fresh(mail(1, { priority: true, state: "done", unread: true })), undefined);
});
