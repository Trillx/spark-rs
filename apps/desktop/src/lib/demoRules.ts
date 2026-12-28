import { listAccounts, listFolders, messageChanges, updateMessage } from "../api";
import type { Rule, RuleCondition, RuleDraft, RulePreview, RuleRun, RuleSuggestion } from "../rules";
import type { Message, MessagePatch } from "../types";
import { labelMessages, listLabels } from "./demoLabels";
import { folderPath } from "./sidebar";

// Rules in a plain browser (`npm run dev`): kept in memory and run on the
// demo mailbox, so the pages can be worked on without building the app. The
// real ones run on the Rust side. Loaded only outside the app.

const HOUR = 3_600_000;
const started = Date.now();
const on: Omit<RuleDraft, "name" | "conditions" | "actions"> = {
  enabled: true, accounts: [], match: "all", stop: false, notify: false,
};

let rules: Rule[] = [
  {
    ...on, id: 1, createdAt: started, name: "Statements", accounts: [1],
    conditions: [{ field: "from", op: "contains", values: ["firstbank.example"] }],
    actions: [{ kind: "move", folder: 102 }],
  },
  {
    ...on, id: 2, createdAt: started, name: "Priya comes first", stop: true, notify: true,
    conditions: [{ field: "from", op: "contains", values: ["priya@acme.example"] }],
    actions: [{ kind: "priority" }, { kind: "pin" }],
  },
  {
    ...on, id: 3, createdAt: started, name: "Offers", enabled: false,
    conditions: [
      { field: "category", op: "is", values: ["newsletters"] },
      { field: "subject", op: "contains", values: ["sale", "offer", "% off", "hours only"] },
    ],
    actions: [{ kind: "done" }, { kind: "read" }],
  },
  {
    ...on, id: 4, createdAt: started, name: "Old project",
    conditions: [{ field: "subject", op: "contains", values: ["Apollo"] }],
    actions: [{ kind: "move", folder: 999 }],
  },
];
let nextRule = 5;

/** A run, and how to put the email back; the seeded ones have nothing to put back. */
let runs: (RuleRun & { undo?: () => Promise<unknown> })[] = [
  run(3, 2, "Priya comes first", 26, "Priya Raman", "Invitation: Q4 planning sync", 0.6, ["Marked as Priority", "Pinned"]),
  run(2, 1, "Statements", 7, "First Bank", "Your October statement is ready", 27, ["Moved to Finance"]),
  { ...run(1, undefined, "Old offers", 12, "Deals Daily", "72 hours only — everything must go", 50, ["Marked as Done"]), undone: true },
];
let nextRun = 4;

function run(
  id: number, ruleId: number | undefined, ruleName: string, messageId: number,
  from: string, subject: string, hoursAgo: number, did: string[],
): RuleRun {
  return { id, ruleId, ruleName, messageId, from, subject, at: started - hoursAgo * HOUR, did, undone: false };
}

/** An email whose text the preview acts as if it hadn't downloaded, to show what happens then. */
const NO_TEXT = 17;

export async function listRules(): Promise<Rule[]> {
  const [folders, labels] = await Promise.all([listFolders(), listLabels()]);
  return structuredClone(rules).map((r) => {
    const gone = r.actions.some((a) => a.kind === "move" && !folders.some((f) => f.id === a.folder))
      ? "The folder it moves mail to was deleted. Edit the rule to pick another."
      : r.actions.some((a) => a.kind === "label" && !labels.some((l) => l.id === a.label))
        ? "The label it adds was deleted. Edit the rule to pick another."
        : undefined;
    return { ...r, problem: gone };
  });
}

export async function saveRule(id: number | null, rule: RuleDraft): Promise<Rule> {
  if (!rule.name.trim()) throw "Give the rule a name.";
  const saved: Rule = { ...structuredClone(rule), id: id ?? nextRule++, createdAt: Date.now() };
  rules = id === null ? [...rules, saved] : rules.map((r) => (r.id === id ? saved : r));
  return structuredClone(saved);
}

export async function deleteRule(id: number): Promise<void> {
  rules = rules.filter((r) => r.id !== id);
  runs = runs.map((r) => (r.ruleId === id ? { ...r, ruleId: undefined } : r));
}

export async function setRuleEnabled(id: number, enabled: boolean): Promise<void> {
  rules = rules.map((r) => (r.id === id ? { ...r, enabled } : r));
}

export async function reorderRules(ids: number[]): Promise<void> {
  rules = ids.flatMap((id) => rules.filter((r) => r.id === id));
}

/** The mail rules look at. Most demo mail doesn't say who it's to: it's to the account it's in. */
async function inbox(): Promise<Message[]> {
  const [{ messages }, accounts] = await Promise.all([messageChanges(null), listAccounts()]);
  return messages
    .filter((m) => m.state === "inbox" && !m.screening)
    .map((m) => ({ ...m, to: m.to ?? accounts.filter((a) => a.id === m.account).map((a) => a.email) }));
}

export async function previewRule(rule: RuleDraft): Promise<RulePreview> {
  // Long enough to see that the count is on its way.
  await new Promise((done) => setTimeout(done, 150));
  const found = (await inbox()).map((m) => ({ m, fits: fits(rule, m) }));
  return {
    messages: found.filter((x) => x.fits).sort((a, b) => b.m.timestamp - a.m.timestamp).map((x) => x.m.id),
    unknown: found.filter((x) => x.fits === undefined).length,
  };
}

/** Undefined when it takes text that isn't here to tell. */
function fits(rule: RuleDraft, m: Message): boolean | undefined {
  if (rule.accounts.length && !rule.accounts.includes(m.account)) return false;
  const each = rule.conditions.map((c) => holds(c, m));
  const settles = rule.match === "any";
  if (each.includes(settles)) return settles;
  return each.includes(undefined) || !each.length ? undefined : !settles;
}

function holds({ field, op, values }: RuleCondition, m: Message): boolean | undefined {
  const negative = op === "notContains" || op === "isNot";
  if (field === "attachment") return !!m.attachment !== negative;
  if (field === "body" && m.id === NO_TEXT) return undefined;
  const texts = {
    from: [m.from, m.address],
    to: m.to ?? [],
    subject: [m.subject],
    body: [(m.body ?? []).join("\n")],
    fileName: m.attachment ? [m.attachment] : [],
    category: [m.category],
    label: [...(m.autoLabel ? [`auto:${m.autoLabel}`] : []), ...(m.labels ?? []).map((id) => `label:${id}`)],
  }[field].map((t) => t.toLowerCase());
  const whole = op === "is" || op === "isNot";
  const any = values.some((v) => texts.some((t) => (whole ? t === v.toLowerCase() : t.includes(v.toLowerCase()))));
  return any !== negative;
}

export async function applyRule(id: number, messages: number[]): Promise<number[]> {
  const rule = rules.find((r) => r.id === id);
  if (!rule) throw "That rule was deleted.";
  const [mail, folders, labels] = await Promise.all([inbox(), listFolders(), listLabels()]);
  const made: number[] = [];
  for (const m of mail.filter((x) => messages.includes(x.id))) {
    const patch: MessagePatch = {};
    const did: string[] = [];
    const added: number[] = [];
    for (const a of rule.actions) {
      if (a.kind === "move") {
        const folder = folders.find((f) => f.id === a.folder && f.account === m.account);
        if (!folder) continue;
        patch.folder = folder.id;
        did.push(`Moved to ${folderPath(folder, folders)}`);
      } else if (a.kind === "label") {
        if (m.labels?.includes(a.label)) continue;
        labelMessages([m.id], a.label, true);
        added.push(a.label);
        did.push(`Labeled ${labels.find((l) => l.id === a.label)?.name ?? "it"}`);
      } else if (a.kind === "done") {
        patch.state = "done";
        did.push("Marked as Done");
      } else if (a.kind === "priority") {
        patch.priority = true;
        did.push("Marked as Priority");
      } else if (a.kind === "pin") {
        patch.pinned = true;
        did.push("Pinned");
      } else if (a.kind === "read") {
        patch.unread = false;
        did.push("Marked as read");
      } else {
        did.push("Muted");
      }
    }
    if (!did.length) continue;
    await updateMessage(m.id, patch);
    const undo = async () => {
      await updateMessage(m.id, { state: m.state, unread: m.unread, pinned: m.pinned, priority: m.priority });
      for (const label of added) labelMessages([m.id], label, false);
    };
    runs = [{ ...run(nextRun, id, rule.name, m.id, m.from, m.subject, 0, did), at: Date.now(), undo }, ...runs];
    made.push(nextRun++);
  }
  return made;
}

export async function undoRuleRuns(ids: number[]): Promise<void> {
  for (const r of runs) if (ids.includes(r.id) && !r.undone) await r.undo?.();
  runs = runs.map((r) => (ids.includes(r.id) ? { ...r, undone: true } : r));
}

export async function listRuleRuns(rule: number | null, limit: number): Promise<RuleRun[]> {
  return runs.filter((r) => rule === null || r.ruleId === rule).slice(0, limit).map(({ undo: _undo, ...r }) => ({ ...r }));
}

/** Not AI: the same answer to everything, but for "fail", which shows an error. */
export async function suggestRule(text: string): Promise<RuleSuggestion> {
  await new Promise((done) => setTimeout(done, 700));
  if (/\bfail\b/i.test(text)) throw "Add an AI provider in Settings, AI, so spark-rs can write rules for you.";
  const [account] = await listAccounts();
  return {
    rule: {
      ...on, accounts: [account.id], name: "Flights",
      conditions: [
        { field: "from", op: "contains", values: ["skyway.example"] },
        { field: "subject", op: "contains", values: ["check in", "flight", "boarding"] },
      ],
      actions: [{ kind: "priority" }],
    },
    newFolder: { account: account.id, name: "Flights" },
    newLabel: "Flying",
    note: "Rules can't delete mail, so this one leaves out “delete it after the trip”.",
  };
}
