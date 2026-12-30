import assert from "node:assert/strict";
import { test } from "node:test";
import { correctionAt } from "./autocorrect.ts";

function fixed(text: string, caret = text.length) {
  const fix = correctionAt(text, caret);
  return fix ? text.slice(0, fix.start) + fix.replacement + text.slice(caret) : text;
}

test("common misspellings, contractions and initial capitals", () => {
  assert.equal(fixed("Teh"), "The");
  assert.equal(fixed("Can you recieve"), "Can you receive");
  assert.equal(fixed("Tommorow"), "Tomorrow");
  assert.equal(fixed("Our adress"), "Our address");
  assert.equal(fixed("im"), "I'm");
  assert.equal(fixed("Dont"), "Don't");
  assert.equal(fixed("definately"), "definitely");
  assert.equal(fixed("mispelled"), "misspelled");
});

test("swapped or repeated keys in common email words, only when one word fits", () => {
  assert.equal(fixed("udpate"), "update");
  assert.equal(fixed("Meeeting"), "Meeting");
  assert.equal(fixed("attacchment"), "attachment");
  assert.equal(fixed("thansk"), "thanks");
  assert.equal(correctionAt("includde", 8), null);
  assert.equal(correctionAt("responsse", 9), null);
});

test("only the word at the caret changes, keeping punctuation and surrounding text", () => {
  assert.equal(fixed("teh 📩 “Recieve.”"), "teh 📩 “Receive.”");
  assert.equal(fixed("One\u00a0(pleese)"), "One\u00a0(please)");
  assert.equal(fixed("send teh report", 8), "send the report");
  assert.equal(fixed("😀 recieve today", 10), "😀 receive today");
  assert.equal(fixed("a".repeat(1000) + " teh"), "a".repeat(1000) + " the");
  assert.equal(correctionAt("tehran", 3), null);
  assert.equal(correctionAt("teh@example.org", 3), null);
  assert.equal(correctionAt("teh.pdf", 3), null);
});

test("leave addresses, mentions, links, file names and identifiers alone", () => {
  for (const token of [
    "@teh", "ana@teh", "ana+teh", "https://example.org/teh", "www.teh", "report.teh", "notes/teh",
    "C:\\teh", "v2teh", "#teh", "foo-teh", "draft_teh", "élèveTeh", "‘teh’s", "TeH", "TEH", "IM",
  ]) {
    assert.equal(correctionAt(token, token.length), null, token);
  }
});

test("avoid guesses about real words and unfamiliar names", () => {
  for (const token of [
    "three", "their", "untied", "files", "flies", "form", "from", "well", "its", "were", "thee",
    "toady", "addressees", "minuets", "signed", "singed", "potion", "invitee", "Ana", "constructor",
  ]) {
    assert.equal(correctionAt(token, token.length), null, token);
  }
});
