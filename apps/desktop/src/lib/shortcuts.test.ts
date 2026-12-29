import assert from "node:assert/strict";
import { test } from "node:test";
import { ACTION_IDS, SHORTCUT_GROUPS, findShortcuts, undoCommand } from "./shortcuts.ts";

const press = (key: string, mods: Partial<Record<"ctrlKey" | "metaKey" | "altKey" | "shiftKey", boolean>> = {}) =>
  undoCommand({ key, ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, ...mods });

test("Ctrl+Z undoes; Ctrl+Shift+Z and Ctrl+Y redo", () => {
  assert.equal(press("z"), "undo");
  // Caps Lock.
  assert.equal(press("Z"), "undo");
  assert.equal(press("Z", { shiftKey: true }), "redo");
  assert.equal(press("y"), "redo");
});

test("other keys are left alone", () => {
  assert.equal(press("z", { ctrlKey: false }), null);
  assert.equal(press("z", { altKey: true }), null);
  assert.equal(press("z", { metaKey: true }), null);
  assert.equal(press("Y", { shiftKey: true }), null);
  assert.equal(press("a"), null);
});

test("every shortcut is listed, once", () => {
  const listed = SHORTCUT_GROUPS.flatMap((g) => g.rows.flatMap((r) => r.actions));
  assert.deepEqual([...listed].sort(), [...ACTION_IDS].sort());
});

test("finds rows by name, group or keys", () => {
  const found = (q: string) => findShortcuts(SHORTCUT_GROUPS, q).flatMap((g) => g.rows.map((r) => r.label));
  assert.deepEqual(found("domain accept"), ["Accept the domain"]);
  assert.ok(found("calendar").includes("Today"));
  assert.ok(found("shift+a").includes("Attach files"));
  assert.deepEqual(found("nothing like it"), []);
  assert.equal(findShortcuts(SHORTCUT_GROUPS, "").length, SHORTCUT_GROUPS.length);
});
