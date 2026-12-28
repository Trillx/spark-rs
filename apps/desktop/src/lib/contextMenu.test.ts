// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import { openMenus, placeMenu, placeSubmenu, pressKey, typeAhead, type Menu, type MenuPath } from "./contextMenu.ts";

const run = () => {};
const menu: Menu = [
  [
    { id: "reply", label: "Reply", run },
    { id: "reply-all", label: "Reply All", run },
  ],
  [
    {
      id: "snooze",
      label: "Snooze",
      children: [
        [
          { id: "tomorrow", label: "Tomorrow", run },
          { id: "custom", label: "Pick a time…", run },
        ],
      ],
    },
    { id: "mute", label: "Mute Conversation", run },
    { id: "move", label: "Move to Folder…", run },
  ],
];

const after = (path: MenuPath, ...keys: string[]) =>
  keys.reduce<MenuPath>((at, key) => {
    const step = pressKey(menu, at, key);
    assert.ok(step && step !== "close" && "path" in step, `${key} moves`);
    return step.path;
  }, path);

test("arrows go through every group, and around", () => {
  assert.deepEqual(after([null], "ArrowDown"), ["reply"]);
  assert.deepEqual(after([null], "ArrowUp"), ["move"]);
  assert.deepEqual(after(["reply-all"], "ArrowDown"), ["snooze"]);
  assert.deepEqual(after(["move"], "ArrowDown"), ["reply"]);
  assert.deepEqual(after(["reply"], "ArrowUp"), ["move"]);
  assert.deepEqual(after(["snooze"], "End"), ["move"]);
  assert.deepEqual(after(["snooze"], "Home"), ["reply"]);
});

test("right and Enter go into a submenu, left and Esc come back out", () => {
  assert.deepEqual(after(["snooze"], "ArrowRight"), ["snooze", "tomorrow"]);
  assert.deepEqual(after(["snooze"], "Enter", "ArrowDown"), ["snooze", "custom"]);
  assert.deepEqual(after(["snooze", "custom"], "ArrowLeft"), ["snooze"]);
  assert.deepEqual(after(["snooze", "custom"], "Escape"), ["snooze"]);
  assert.deepEqual(after(["reply"], "ArrowRight"), ["reply"]);
  assert.equal(pressKey(menu, ["snooze"], "Escape"), "close");
});

test("a submenu the pointer opened leaves the keyboard on its entry", () => {
  assert.deepEqual(after(["snooze", null], "ArrowDown"), ["mute"]);
  assert.deepEqual(after(["snooze", null], "ArrowRight"), ["snooze", "tomorrow"]);
  assert.equal(pressKey(menu, ["snooze", null], "Escape"), "close");
});

test("Enter chooses, and other keys aren't the menu's", () => {
  assert.deepEqual(pressKey(menu, ["reply"], "Enter"), { choose: menu[0][0] });
  assert.deepEqual(pressKey(menu, ["snooze", "custom"], " "), { choose: menu[1][0].children![0][1] });
  assert.deepEqual(pressKey(menu, [null], "Enter"), { path: [null] });
  assert.equal(pressKey(menu, ["reply"], "Delete"), null);
});

test("typing finds an entry by its start", () => {
  assert.deepEqual(typeAhead(menu, [null], "m"), ["mute"]);
  assert.deepEqual(typeAhead(menu, ["mute"], "mo"), ["move"]);
  assert.deepEqual(typeAhead(menu, ["mute"], "mm"), ["move"]);
  assert.deepEqual(typeAhead(menu, ["move"], "m"), ["mute"]);
  assert.deepEqual(typeAhead(menu, ["reply"], "reply a"), ["reply-all"]);
  assert.deepEqual(typeAhead(menu, ["reply"], "x"), ["reply"]);
  assert.deepEqual(typeAhead(menu, ["snooze", "tomorrow"], "P"), ["snooze", "custom"]);
});

test("a submenu whose entry is gone isn't open, and keys still work", () => {
  assert.equal(openMenus(menu, ["snooze", "custom"]).length, 2);
  assert.equal(openMenus(menu, ["gone", "custom"]).length, 1);
  assert.deepEqual(after(["gone", "custom"], "ArrowDown"), ["reply"]);
});

test("menus stay inside the window", () => {
  const room = { width: 1000, height: 600 };
  const size = { width: 200, height: 300 };
  assert.deepEqual(placeMenu({ x: 100, y: 50 }, size, room), { left: 100, top: 50 });
  assert.deepEqual(placeMenu({ x: 900, y: 500 }, size, room), { left: 700, top: 292 });
  // Too tall for the window, it starts at the top (and scrolls).
  assert.equal(placeMenu({ x: 100, y: 50 }, { width: 200, height: 900 }, room).top, 8);
  assert.deepEqual(placeSubmenu({ left: 100, right: 300, top: 200 }, size, room), { left: 302, top: 195 });
  assert.deepEqual(placeSubmenu({ left: 700, right: 900, top: 500 }, size, room), { left: 498, top: 292 });
});
