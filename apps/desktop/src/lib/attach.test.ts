// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Attach } from "../assistant.ts";
import { addFiles, copiedPictures, pastedName, readable } from "./attach.ts";

const local = (name: string, size = 10): Attach => ({ kind: "file", path: `/home/me/${name}`, name, size });
const ofEmail = (email: number, index: number): Attach => ({ kind: "email", email, index, name: "terms.pdf", size: 10 });

test("Ask AI is offered on files the assistant can open, or might", () => {
  for (const name of ["invoice.PDF", "photo.jpg", "a.b.xlsx", "quote.docx", "parts.zip", "README", "log.weird"])
    assert.ok(readable(name), name);
  for (const name of ["part.STEP", "IMG_1.HEIC", "old.doc", "call.mp4", "setup.exe"]) assert.ok(!readable(name), name);
});

test("a file goes in the chat box once", () => {
  const first = addFiles([], [local("a.pdf"), ofEmail(1, 0)]);
  assert.equal(first.problem, null);
  const again = addFiles(first.files, [local("a.pdf"), ofEmail(1, 0), ofEmail(1, 1), ofEmail(2, 0)]);
  assert.equal(again.files.length, 4);
  assert.equal(again.problem, null);
});

test("two pasted pictures are two files", () => {
  const shot = (): Attach => ({ kind: "pasted", name: "Pasted picture.png", size: 3, data: "QUJD" });
  assert.equal(addFiles([shot()], [shot()]).files.length, 2);
});

test("files the assistant can't take are left out, with why", () => {
  const { files, problem } = addFiles([], [local("part.step"), local("a.pdf"), local("big.pdf", 41 * 1024 * 1024)]);
  assert.deepEqual(files.map((f) => f.name), ["a.pdf"]);
  assert.match(problem!, /part\.step/);
  assert.match(addFiles([], [local("big.pdf", 41 * 1024 * 1024)]).problem!, /40 MB/);
  const many = Array.from({ length: 12 }, (_, i) => local(`${i}.txt`));
  assert.equal(addFiles([], many).files.length, 10);
  assert.match(addFiles([], many).problem!, /up to 10/);
});

test("a copied picture gets a name, and a copied file keeps its own", () => {
  assert.equal(pastedName("image.png", "image/png"), "Pasted picture.png");
  assert.equal(pastedName("", "image/jpeg"), "Pasted picture.jpg");
  assert.equal(pastedName("quote.pdf", "application/pdf"), "quote.pdf");
  assert.equal(pastedName("", ""), "Pasted file");
});

test("pictures come off the clipboard, and nothing else does", async () => {
  const item = (...types: string[]) => ({ types, getType: async (type: string) => new Blob(["ABC"], { type }) });
  const files = await copiedPictures([item("text/html", "image/png"), item("text/plain")]);
  assert.deepEqual(files.map((f) => [f.type, f.size, pastedName(f.name, f.type)]), [["image/png", 3, "Pasted picture.png"]]);
});
