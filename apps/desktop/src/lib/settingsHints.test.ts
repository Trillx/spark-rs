// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import { HINTS, type HintText } from "./settingsHints.ts";

const all: [string, HintText][] = Object.entries(HINTS).flatMap(([page, hints]) =>
  Object.entries(hints).map(([key, hint]): [string, HintText] => [`${page}.${key}`, hint]),
);

test("every hint says something, and gives an example", () => {
  assert.ok(all.length > 0);
  for (const [key, { text, example }] of all) {
    for (const [part, words] of [["text", text], ["example", example]] as const) {
      assert.equal(words, words.trim(), `${key}: ${part} has spaces around it`);
      assert.match(words, /[.?!]["”]?$/, `${key}: ${part} is a whole sentence`);
    }
    // The tip puts "Example" above it.
    assert.doesNotMatch(example, /^example/i, `${key}: the example says "Example" itself`);
  }
});

test("hints are short enough to read in a tip", () => {
  for (const [key, { text, example }] of all) {
    assert.ok(text.length >= 30 && text.length <= 180, `${key}: text is ${text.length} characters`);
    assert.ok(example.length >= 30 && example.length <= 140, `${key}: example is ${example.length} characters`);
  }
});

test("hints have no em dashes", () => {
  for (const [key, { text, example }] of all) {
    assert.doesNotMatch(text + example, /[–—]/, key);
  }
});

test("addresses in hints are made up", () => {
  for (const [key, { text, example }] of all) {
    for (const [address] of `${text} ${example}`.matchAll(/[\w.]+@[\w.]*\w/g)) {
      assert.match(address, /@([\w-]+\.)*example\.com$/, `${key}: ${address}`);
    }
  }
});
