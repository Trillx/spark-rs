import assert from "node:assert/strict";
import { test } from "node:test";
import type { AccountView, FolderView, Label } from "../types.ts";
import {
  accountsNotMoved,
  cleanValues,
  distinctiveSubject,
  finished,
  matchCount,
  moved,
  newRule,
  ruleExtras,
  ruleFromMessage,
  ruleIssues,
  ruleSentence,
  sortsAlike,
  suggestName,
  whyNotAdd,
  withField,
  type RuleForm,
  type RuleNames,
  type RuleWorld,
} from "./rules.ts";

const account = (id: number, label: string) => ({ id, label, email: `${label.toLowerCase()}@x.com` }) as AccountView;
const folder = (id: number, account: number, name: string) => ({ id, account, name, selectable: true }) as FolderView;
const world: RuleWorld = {
  accounts: [account(1, "Personal"), account(2, "Work")],
  folders: [folder(10, 1, "PO Reports"), folder(11, 1, "Travel"), folder(20, 2, "Clients")],
  labels: [{ id: 5, name: "Money", color: "#3d8bff", description: "", ai: false } as Label],
};
const names: RuleNames = {
  account: (id) => world.accounts.find((a) => a.id === id)?.label,
  folder: (id) => {
    const f = world.folders!.find((x) => x.id === id);
    return f && { path: f.name, account: f.account };
  },
  label: (v) => (v === "label:5" ? "Money" : v === "auto:news" ? "News" : undefined),
};
const rule = (over: Partial<RuleForm>): RuleForm => ({
  ...newRule(),
  conditions: [{ field: "from", op: "contains", values: ["acme"] }],
  actions: [{ kind: "read" }],
  ...over,
});
const wrong = (form: RuleForm) => ruleIssues(form, world).filter((i) => i.kind === "wrong").map((i) => i.at);

test("a rule reads as a sentence", () => {
  assert.equal(
    ruleSentence(rule({ actions: [{ kind: "move", folder: 10 }, { kind: "priority" }] }), names),
    "From contains acme: move to PO Reports, mark as Priority",
  );
  assert.equal(
    ruleSentence(
      rule({
        conditions: [
          { field: "subject", op: "contains", values: ["invoice", "past due", "receipt"] },
          { field: "attachment", op: "is", values: [] },
          { field: "label", op: "isNot", values: ["label:5"] },
        ],
        actions: [{ kind: "label", label: 5 }, { kind: "mute" }],
      }),
      names,
    ),
    "Subject contains invoice, “past due” or receipt and Has an attachment and Label isn't Money: add the label Money, mute",
  );
  assert.match(ruleSentence(rule({ match: "any", conditions: [
    { field: "category", op: "is", values: ["newsletters"] },
    { field: "to", op: "notContains", values: ["a", "b", "c", "d", "e"] },
  ] }), names), /^Category is Newsletters or To or Cc doesn't contain a, b, c or 2 more: /);
});

test("moves in several accounts say which, and missing things say so", () => {
  const both = rule({ actions: [{ kind: "move", folder: 10 }, { kind: "move", folder: 20 }] });
  assert.match(ruleSentence(both, names), /move to PO Reports in Personal, move to Clients in Work$/);
  assert.match(ruleSentence(rule({ actions: [{ kind: "move", folder: 99 }] }), names), /a folder that's gone$/);
  assert.deepEqual(ruleExtras(rule({ accounts: [2], stop: true, notify: true }), names), ["Only Work", "Stops here", "Always notifies"]);
});

test("an empty rule only has things to fill in", () => {
  const issues = ruleIssues(newRule(), world);
  assert.deepEqual(issues.map((i) => [i.at, i.kind]), [["condition:0", "missing"], ["actions", "missing"]]);
  assert.deepEqual(ruleIssues(rule({}), world), []);
  // Notifying is something to do too.
  assert.deepEqual(ruleIssues(rule({ actions: [], notify: true }), world), []);
  // And so is keeping mail from the rules below.
  assert.deepEqual(ruleIssues(rule({ actions: [], stop: true }), world), []);
});

test("a rule that rules out a label says it doesn't wait for one", () => {
  const without = rule({ conditions: [{ field: "label", op: "isNot", values: ["label:5"] }] });
  assert.deepEqual(ruleIssues(without, world).map((i) => [i.at, i.kind]), [["condition:0", "note"]]);
});

test("contradictions are caught", () => {
  assert.deepEqual(wrong(rule({ actions: [{ kind: "done" }, { kind: "move", folder: 10 }] })), ["action:1"]);
  assert.deepEqual(wrong(rule({ actions: [{ kind: "move", folder: 10 }, { kind: "move", folder: 11 }] })), ["action:1"]);
  assert.deepEqual(wrong(rule({ actions: [{ kind: "move", folder: 10 }, { kind: "move", folder: 20 }] })), []);
  assert.deepEqual(wrong(rule({ accounts: [2], actions: [{ kind: "move", folder: 10 }] })), ["action:0"]);
  assert.deepEqual(wrong(rule({ actions: [{ kind: "label", label: 6 }] })), ["action:0"]);
  assert.deepEqual(wrong(rule({ accounts: [9] })), ["accounts"]);
  // Not loaded yet isn't deleted.
  assert.deepEqual(ruleIssues(rule({ actions: [{ kind: "move", folder: 99 }] }), { ...world, folders: null }), []);
  const mute = ruleIssues(rule({ actions: [{ kind: "mute" }], notify: true }), world);
  assert.deepEqual(mute.map((i) => [i.at, i.kind]), [["notify", "note"]]);
});

test("conditions no email can meet together are caught, only when all must match", () => {
  const conditions = [
    { field: "subject", op: "contains", values: ["Invoice"] },
    { field: "subject", op: "notContains", values: ["invoice", "draft"] },
  ] as RuleForm["conditions"];
  assert.deepEqual(wrong(rule({ conditions })), ["condition:1"]);
  assert.deepEqual(wrong(rule({ conditions, match: "any" })), []);
  // "contains invoice" but isn't just "invoice", or contains something else as well.
  assert.deepEqual(wrong(rule({ conditions: [conditions[0], { ...conditions[1], op: "isNot" }] })), []);
  assert.deepEqual(wrong(rule({ conditions: [{ ...conditions[0], values: ["invoice", "bill"] }, conditions[1]] })), []);
});

test("Add offers only what fits what's there", () => {
  const moving = rule({ actions: [{ kind: "move", folder: 10 }] });
  assert.deepEqual(accountsNotMoved(moving, world).map((a) => a.label), ["Work"]);
  assert.equal(whyNotAdd("move", moving, world), undefined);
  assert.match(whyNotAdd("done", moving, world)!, /folder already/);
  assert.match(whyNotAdd("move", { ...moving, accounts: [1] }, world)!, /one folder/);
  assert.match(whyNotAdd("move", rule({ actions: [{ kind: "done" }] }), world)!, /Done/);
  assert.equal(whyNotAdd("read", rule({}), world), "Added already");
  // Until a new move has its folder, whose mail it's for isn't known.
  assert.deepEqual(accountsNotMoved(rule({ actions: [{ kind: "move", folder: null }] }), world), []);
});

test("a rule is tidied before it's saved", () => {
  const form = rule({
    conditions: [
      { field: "from", op: "contains", values: [" a@b.com ", "A@B.com", ""] },
      { field: "subject", op: "contains", values: ["  "] },
      { field: "attachment", op: "is", values: ["stale"] },
    ],
    actions: [{ kind: "move", folder: null, account: 1 }, { kind: "label", label: 5 }],
  });
  const saved = finished(form, names);
  assert.deepEqual(saved.conditions, [
    { field: "from", op: "contains", values: ["a@b.com"] },
    { field: "attachment", op: "is", values: [] },
  ]);
  assert.deepEqual(saved.actions, [{ kind: "label", label: 5 }]);
  assert.equal(saved.name, "B: With attachments");
  assert.ok(sortsAlike(saved, { ...saved, name: "Other", stop: true }));
  assert.ok(!sortsAlike(saved, { ...saved, match: "any" }));
  assert.deepEqual(cleanValues(["a", " A", "b"]), ["a", "b"]);
});

test("changing a condition's field keeps what still fits", () => {
  const c = { field: "from", op: "notContains", values: ["x"] } as const;
  assert.deepEqual(withField({ ...c, values: ["x"] }, "subject"), { field: "subject", op: "notContains", values: ["x"] });
  assert.deepEqual(withField({ ...c, values: ["x"] }, "category"), { field: "category", op: "isNot", values: [] });
  assert.deepEqual(withField({ field: "category", op: "is", values: ["people"] }, "from"), { field: "from", op: "contains", values: [] });
});

test("names come from the conditions", () => {
  const from = (value: string) => suggestName([{ field: "from", op: "contains", values: [value] }], names);
  assert.equal(from("reports@mail.acme.example"), "Acme");
  assert.equal(from("billing@acme.co.uk"), "Acme");
  assert.equal(from("ann@gmail.com"), "ann@gmail.com");
  assert.equal(from("acme"), "Acme");
  assert.equal(
    suggestName([
      { field: "from", op: "contains", values: ["reports@acme.example"] },
      { field: "subject", op: "contains", values: ["PO Report"] },
    ], names),
    "Acme: PO Report",
  );
  assert.equal(suggestName([{ field: "subject", op: "contains", values: ["invoice", "receipt"] }], names), "Invoice or receipt");
  assert.equal(suggestName([{ field: "label", op: "is", values: ["auto:news"] }], names), "News");
  assert.equal(suggestName([{ field: "from", op: "notContains", values: ["x"] }], names), "New rule");
  assert.ok(suggestName([{ field: "subject", op: "contains", values: ["long words ".repeat(9)] }], names).length <= 48);
});

test("a subject's distinctive part leaves out what changes", () => {
  const cases: [string, string][] = [
    ["Re: Fwd: PO Report 4482 for 12/28/2026", "PO Report"],
    ["RE: [EXTERNAL] Daily sales, Monday December 28", "Daily sales"],
    ["Invoice #1042", "Invoice"],
    ["[spark-rs] CI passed on main", "[spark-rs] CI passed on main"],
    ["Your October statement is ready", "statement is ready"],
    ["Order (ref 8841) shipped", "shipped"],
    ["Weekly report 28 Dec 9:00 AM", "Weekly report"],
    ["You may now book", "You may now book"],
    ["2026-12-28", ""],
    ["", ""],
    ["Re: Q4", ""],
    ["Backup finished on server-07 (OK)", "Backup finished"],
  ];
  for (const [subject, part] of cases) {
    assert.equal(distinctiveSubject(subject), part, subject);
    // "contains" has to find it.
    assert.ok(subject.includes(part), subject);
  }
});

test("a rule from an email looks for its sender and subject, in its account", () => {
  const made = ruleFromMessage({ account: 2, address: "po@acme.example", from: "Acme", subject: "PO Report 12/28" });
  assert.deepEqual(made.accounts, [2]);
  assert.deepEqual(made.conditions, [
    { field: "from", op: "is", values: ["po@acme.example"] },
    { field: "subject", op: "contains", values: ["PO Report"] },
  ]);
  assert.equal(finished(made, names).name, "Acme: PO Report");
  assert.equal(ruleFromMessage({ account: 2, address: "po@acme.example", from: "W", subject: "" }).conditions.length, 1);
});

test("counting and moving", () => {
  assert.equal(matchCount(0), "No emails in your Inbox match right now");
  assert.equal(matchCount(1), "1 email in your Inbox matches");
  assert.equal(matchCount(28), "28 emails in your Inbox match");
  assert.deepEqual(moved(["a", "b", "c"], 0, 2), ["b", "c", "a"]);
  assert.deepEqual(moved(["a", "b", "c"], 2, 0), ["c", "a", "b"]);
});
