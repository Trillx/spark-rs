// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import { copiedPictures } from "./clipboard.ts";

test("pictures come off the clipboard, and nothing else does", async () => {
  const item = (...types: string[]) => ({ types, getType: async (type: string) => new Blob(["ABC"], { type }) });
  const files = await copiedPictures([item("text/html", "image/png"), item("text/plain")]);
  assert.deepEqual(files.map((f) => [f.type, f.size]), [["image/png", 3]]);
});
