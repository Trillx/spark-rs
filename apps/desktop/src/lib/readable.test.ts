// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import { readable } from "./readable.ts";

test("Ask AI is offered on files the assistant can open, or might", () => {
  for (const name of ["invoice.PDF", "photo.jpg", "a.b.xlsx", "quote.docx", "parts.zip", "README", "log.weird"])
    assert.ok(readable(name), name);
  for (const name of ["part.STEP", "IMG_1.HEIC", "old.doc", "call.mp4", "setup.exe"]) assert.ok(!readable(name), name);
});
