// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import type { AccountView, Label, Message } from "../types.ts";
import { AUTO_LABELS } from "./autoLabels.ts";
import {
  CHIP_BACKDROPS,
  LABEL_COLORS,
  LABEL_QUERY,
  chipFill,
  chipInk,
  contrast,
  deleteText,
  findLabels,
  hexColor,
  inUserLabelList,
  labelQuery,
  labelStates,
  labelsOf,
  nameProblem,
  nextColor,
  nextState,
  rowLabels,
  searchedLabels,
  sidebarInk,
  threadLabels,
  withLabel,
} from "./userLabels.ts";

const mail = (id: number, labels?: number[], address = "dana@example.com"): Message => ({
  id,
  account: 1,
  category: "people",
  state: "inbox",
  unread: false,
  pinned: false,
  priority: false,
  screening: false,
  from: "Dana",
  address,
  timestamp: id,
  subject: "",
  snippet: "",
  labels,
});

const label = (id: number, name: string, color = LABEL_COLORS[0]): Label => ({ id, name, color, description: "", ai: false });
const LABELS = [label(1, "PO"), label(2, "Quotes"), label(3, "Purchase orders"), label(4, "Travel")];

test("a conversation shows the labels of all its emails, in the order they were made", () => {
  assert.deepEqual(threadLabels(mail(3, [4]), [mail(1, [2]), mail(2), mail(3, [4]), mail(4, [1, 2])]), [1, 2, 4]);
  assert.equal(threadLabels(mail(1), [mail(1), mail(2)]), undefined);
});

test("a row whose conversation adds no label keeps its own array", () => {
  const m = mail(2, [1, 2]);
  assert.equal(threadLabels(m, [mail(1, [2]), m]), m.labels);
  const none = mail(2, []);
  assert.equal(threadLabels(none, [none]), none.labels);
});

test("labels are put on in order, and the last one taken off leaves none", () => {
  assert.deepEqual(withLabel([1, 3], 2, true), [1, 2, 3]);
  assert.deepEqual(withLabel([1, 2], 2, true), [1, 2]);
  assert.deepEqual(withLabel([1, 2], 1, false), [2]);
  assert.equal(withLabel([1], 1, false), undefined);
  assert.equal(withLabel(undefined, 1, false), undefined);
});

test("rows show two labels and count the rest; deleted labels don't show", () => {
  const { shown, more } = rowLabels(labelsOf([4, 1, 99, 2], LABELS));
  assert.deepEqual(shown.map((l) => l.name), ["PO", "Quotes"]);
  assert.deepEqual(more.map((l) => l.name), ["Travel"]);
  assert.deepEqual(labelsOf(undefined, LABELS), []);
});

test("the picker checks what all have, and marks what some have", () => {
  const states = labelStates([mail(1, [1, 2]), mail(2, [1])], LABELS);
  assert.equal(states.get(1), "on");
  assert.equal(states.get(2), "mixed");
  assert.equal(states.get(3), "off");
  assert.equal(labelStates([], LABELS).get(1), "off");
  // A click on a mixed one puts it on the rest.
  assert.equal(nextState("mixed"), true);
  assert.equal(nextState("off"), true);
  assert.equal(nextState("on"), false);
});

test("a label's list has the conversation, without the user's own unlabeled replies", () => {
  const own = new Set(["me@example.com"]);
  assert.ok(inUserLabelList(1, mail(1, [1]), true, own));
  assert.ok(inUserLabelList(1, mail(2), true, own));
  assert.ok(!inUserLabelList(1, mail(3, undefined, "Me@example.com"), true, own));
  assert.ok(inUserLabelList(1, mail(4, [1], "me@example.com"), true, own));
  assert.ok(!inUserLabelList(1, mail(5, [2]), false, own));
});

test("a name that's empty, taken or an Auto-Label's is refused", () => {
  const auto = Object.values(AUTO_LABELS).map((l) => l.name);
  assert.equal(nameProblem("Invoices", LABELS, auto), null);
  assert.match(nameProblem("  ", LABELS, auto)!, /name/);
  assert.match(nameProblem(" po ", LABELS, auto)!, /already a label called “PO”/);
  assert.equal(nameProblem("Po", LABELS, auto, 1), null);
  assert.match(nameProblem("fyi", LABELS, auto)!, /Auto-Label/);
});

test("the picker finds labels by any words of their name", () => {
  assert.deepEqual(findLabels("ord pur", LABELS).map((l) => l.id), [3]);
  assert.deepEqual(findLabels(" ", LABELS), LABELS);
});

test("deleting says what goes in Gmail and Outlook", () => {
  const account = (kind: AccountView["kind"], demo = false) => ({ kind, demo }) as AccountView;
  assert.match(deleteText("PO", [account("gmail"), account("microsoft")]), /label in Gmail and the category in Outlook are deleted/);
  assert.match(deleteText("PO", [account("gmail"), account("imap")]), /emails, and the label in Gmail is deleted/);
  assert.doesNotMatch(deleteText("PO", [account("imap"), account("gmail", true)]), /Gmail|Outlook/);
});

test("label: finds by name, the user's and Auto-Labels", () => {
  const asked = (query: string) => {
    const [, quoted, word] = query.match(LABEL_QUERY) ?? [];
    return searchedLabels(quoted ?? word ?? "", LABELS, AUTO_LABELS);
  };
  // The exact name wins over ones that start with it.
  assert.deepEqual(asked("label:po"), { labels: [1], auto: [] });
  assert.deepEqual(asked("label:p"), { labels: [1, 3], auto: [] });
  assert.deepEqual(asked('steel label:"purchase orders"'), { labels: [3], auto: [] });
  assert.deepEqual(asked("label:purchase-orders"), { labels: [3], auto: [] });
  assert.deepEqual(asked("label:FYI"), { labels: [], auto: ["fyi"] });
  assert.deepEqual(asked("label:nothing"), { labels: [], auto: [] });
  assert.equal("mislabel:po".match(LABEL_QUERY), null);
  for (const l of LABELS) assert.deepEqual(asked(labelQuery(l.name)).labels, [l.id]);
});

test("a new label gets the next unused color", () => {
  assert.equal(nextColor([]), LABEL_COLORS[0]);
  assert.equal(nextColor([label(1, "a", LABEL_COLORS[0]), label(2, "b", LABEL_COLORS[2])]), LABEL_COLORS[1]);
  const all = LABEL_COLORS.map((c, i) => label(i, c, c));
  assert.equal(nextColor([...all, label(50, "x", LABEL_COLORS[0].toUpperCase())]), LABEL_COLORS[1]);
});

test("colors are read as typed", () => {
  assert.equal(hexColor("#FFCC00"), "#ffcc00");
  assert.equal(hexColor("fc0"), "#ffcc00");
  assert.equal(hexColor("yellow"), null);
});

test("chip text reads in both themes, whatever the color", () => {
  const colors = [...LABEL_COLORS, "#ffffff", "#fff8b0", "#ffff00", "#e8e8e8", "#c0ffee", "#000000", "#101040", "#808080"];
  for (const color of colors) {
    for (const theme of ["light", "dark"] as const) {
      for (const behind of CHIP_BACKDROPS[theme]) {
        const reads = contrast(chipInk(color)[theme], chipFill(color, behind));
        assert.ok(reads >= 4.5, `${color} on ${behind} (${theme}): ${reads.toFixed(2)}`);
      }
    }
  }
  // A color that already reads is left as the user chose it.
  assert.equal(chipInk("#101040").light, "#101040");
  assert.equal(chipInk("#fff8b0").dark, "#fff8b0");
});

test("a dark label can be seen in the sidebar", () => {
  for (const color of ["#000000", "#101040", ...LABEL_COLORS]) assert.ok(contrast(sidebarInk(color), "#282a2e") >= 2.2);
  assert.equal(sidebarInk("#f5c400"), "#f5c400");
});
