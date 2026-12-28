// Rules in words and in order: the sentence a rule reads as, what's wrong with
// one that's being built, a name for it, and a rule made from an email. Only
// type imports, so `npm test` can run it outside the app.

import type { RuleAction, RuleCondition, RuleDraft, RuleField, RuleOp } from "../rules";
import type { AccountId, AccountView, Category, FolderView, Label, Message } from "../types";

// ---- what a rule is made of ----

/** A move or label action in the builder can wait for its folder or label. */
export type ActionForm =
  | Exclude<RuleAction, { kind: "move" } | { kind: "label" }>
  /** `account`: whose folder to offer first, while there's none. */
  | { kind: "move"; folder: number | null; account?: AccountId }
  | { kind: "label"; label: number | null };

/** A rule in the builder. Any `RuleDraft` is one. */
export interface RuleForm extends Omit<RuleDraft, "actions"> {
  actions: ActionForm[];
}

export type ActionKind = RuleAction["kind"];

/** What the fields are called, in the builder's order. */
export const FIELD_NAMES: Record<RuleField, string> = {
  from: "From",
  to: "To or Cc",
  subject: "Subject",
  body: "Email text",
  attachment: "Attachment",
  fileName: "File name",
  category: "Category",
  label: "Label",
};

export const FIELD_ORDER = Object.keys(FIELD_NAMES) as RuleField[];

export const OP_NAMES: Record<RuleOp, string> = {
  contains: "contains",
  notContains: "doesn't contain",
  is: "is",
  isNot: "isn't",
};

export const CATEGORY_NAMES: Record<Category, string> = {
  people: "People",
  notifications: "Notifications",
  newsletters: "Newsletters",
};

export const CATEGORY_ORDER = Object.keys(CATEGORY_NAMES) as Category[];

/** Fields whose values are picked, or that have none, rather than typed. */
const isPicked = (field: RuleField) => field === "attachment" || field === "category" || field === "label";

export const isTyped = (field: RuleField) => !isPicked(field);

export const opsFor = (field: RuleField): RuleOp[] =>
  isPicked(field) ? ["is", "isNot"] : ["contains", "notContains", "is", "isNot"];

export const isNegative = (op: RuleOp) => op === "notContains" || op === "isNot";

export function newRule(): RuleForm {
  return {
    name: "",
    enabled: true,
    accounts: [],
    match: "all",
    conditions: [{ field: "from", op: "contains", values: [] }],
    actions: [],
    stop: false,
    notify: false,
  };
}

/** The condition with another field: typed values and the operator stay where they still make sense. */
export function withField(c: RuleCondition, field: RuleField): RuleCondition {
  if (field === c.field) return c;
  const typed = isTyped(field);
  const op = opsFor(field).includes(c.op) ? c.op : isNegative(c.op) ? "isNot" : "is";
  return { field, op: typed && !isTyped(c.field) ? "contains" : op, values: typed && isTyped(c.field) ? c.values : [] };
}

/** `list` with the item at `from` taken out and put back at `to`. */
export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item);
  return next;
}

/** Trimmed, without empty ones or repeats (capitals don't count, as when matching). */
export function cleanValues(values: readonly string[]): string[] {
  const seen = new Set<string>();
  return values
    .map((v) => v.trim())
    .filter((v) => {
      const key = v.toLowerCase();
      if (!key || seen.has(key)) return false;
      seen.add(key);
      return true;
    });
}

const isComplete = (c: RuleCondition) => c.field === "attachment" || cleanValues(c.values).length > 0;

/** The rule to save or preview: what's still empty is left out, and a missing name filled in. */
export function finished(form: RuleForm, names: RuleNames): RuleDraft {
  const conditions = form.conditions
    .filter(isComplete)
    .map((c) => ({ ...c, values: c.field === "attachment" ? [] : cleanValues(c.values) }));
  const actions = form.actions.flatMap((a): RuleAction[] => {
    if (a.kind === "move") return a.folder === null ? [] : [{ kind: "move", folder: a.folder }];
    if (a.kind === "label") return a.label === null ? [] : [{ kind: "label", label: a.label }];
    return [a];
  });
  return { ...form, name: form.name.trim() || suggestName(form.conditions, names), conditions, actions };
}

/** Whether two rules sort the same mail the same way, whatever they're called. */
export function sortsAlike(a: RuleDraft, b: RuleDraft): boolean {
  const key = (r: RuleDraft) => JSON.stringify([[...r.accounts].sort(), r.match, r.conditions, r.actions]);
  return key(a) === key(b);
}

// ---- in words ----

/** How to call what a rule names by id. Undefined: it's gone, or not loaded. */
export interface RuleNames {
  account: (id: AccountId) => string | undefined;
  /** Its path, "Projects / Q4". */
  folder: (id: number) => { path: string; account: AccountId } | undefined;
  /** For a label condition's value: `auto:toRespond` or `label:12`. */
  label: (value: string) => string | undefined;
}

/** Several words are quoted, so it's clear where they end. */
const quoted = (value: string) => (/\s/.test(value) ? `“${value}”` : value);

/** "a", "a or b", "a, b or c", "a, b or 4 more". */
function anyOf(values: readonly string[]): string {
  const shown = values.length > 4 ? [...values.slice(0, 3), `${values.length - 3} more`] : values;
  if (shown.length < 2) return shown[0] ?? "";
  return `${shown.slice(0, -1).join(", ")} or ${shown[shown.length - 1]}`;
}

/** What a condition's value reads as. */
export function valueText(field: RuleField, value: string, names: RuleNames): string {
  if (field === "category") return CATEGORY_NAMES[value as Category] ?? value;
  if (field === "label") return names.label(value) ?? "a deleted label";
  return value;
}

export function conditionText(c: RuleCondition, names: RuleNames): string {
  if (c.field === "attachment") return c.op === "isNot" ? "Has no attachment" : "Has an attachment";
  const values = c.values.map((v) => {
    const text = valueText(c.field, v, names);
    return isTyped(c.field) ? quoted(text) : text;
  });
  return `${FIELD_NAMES[c.field]} ${OP_NAMES[c.op]} ${anyOf(values) || "…"}`;
}

function actionText(a: ActionForm, names: RuleNames, withAccount: boolean): string {
  switch (a.kind) {
    case "move": {
      const folder = a.folder === null ? undefined : names.folder(a.folder);
      if (!folder) return a.folder === null ? "move to a folder" : "move to a folder that's gone";
      const account = withAccount ? names.account(folder.account) : undefined;
      return `move to ${folder.path}${account ? ` in ${account}` : ""}`;
    }
    case "label":
      if (a.label === null) return "add a label";
      return `add the label ${names.label(`label:${a.label}`) ?? "that's gone"}`;
    case "done":
      return "mark as Done";
    case "priority":
      return "mark as Priority";
    case "pin":
      return "pin";
    case "read":
      return "mark as read";
    case "mute":
      return "mute";
  }
}

/** "From contains acme: move to PO Reports, mark as Priority". */
export function ruleSentence(rule: RuleForm, names: RuleNames): string {
  const conditions = rule.conditions.map((c) => conditionText(c, names)).join(rule.match === "all" ? " and " : " or ");
  const several = rule.actions.filter((a) => a.kind === "move").length > 1;
  const actions = rule.actions.map((a) => actionText(a, names, several)).join(", ");
  return `${conditions}: ${actions || (rule.notify ? "notify me" : rule.stop ? "leave as it is" : "nothing yet")}`;
}

/** The rest of what sets a rule apart, in short: "Only Work", "Stops here". */
export function ruleExtras(rule: RuleForm, names: RuleNames): string[] {
  const only = rule.accounts.map((id) => names.account(id) ?? "a removed account");
  return [
    ...(only.length ? [`Only ${only.join(", ")}`] : []),
    ...(rule.stop ? ["Stops here"] : []),
    ...(rule.notify ? ["Always notifies"] : []),
  ];
}

/** "28 emails in your Inbox match". */
export function matchCount(count: number): string {
  if (count === 0) return "No emails in your Inbox match right now";
  return count === 1 ? "1 email in your Inbox matches" : `${count.toLocaleString()} emails in your Inbox match`;
}

// ---- what's wrong ----

/** Where in the builder an issue shows: a condition or action by its place, or a whole section. */
export type IssuePlace = "accounts" | "conditions" | "actions" | "notify" | `condition:${number}` | `action:${number}`;

export interface RuleIssue {
  at: IssuePlace;
  text: string;
  /**
   * `missing`: not filled in yet, so there's no need to say so before Save. `wrong`: it can't work like this.
   * `note`: it works, but maybe not as meant; it can be saved.
   */
  kind: "missing" | "wrong" | "note";
}

/** What the builder has loaded. Null: not yet, so nothing is called gone. */
export interface RuleWorld {
  accounts: AccountView[];
  folders: FolderView[] | null;
  labels: Label[] | null;
}

/** The accounts whose mail the rule sorts. */
export const accountsOf = (form: Pick<RuleForm, "accounts">, accounts: AccountView[]) =>
  form.accounts.length ? accounts.filter((a) => form.accounts.includes(a.id)) : accounts;

export function ruleIssues(form: RuleForm, world: RuleWorld): RuleIssue[] {
  const issues: RuleIssue[] = [];
  const add = (at: IssuePlace, kind: RuleIssue["kind"], text: string) => issues.push({ at, kind, text });
  const label = (id: AccountId) => world.accounts.find((a) => a.id === id)?.label ?? "a removed account";

  const scope = accountsOf(form, world.accounts);
  if (world.accounts.length && !scope.length) {
    add("accounts", "wrong", "The account this rule was for is gone. Pick another, or all of them.");
  }

  // Conditions.
  if (!form.conditions.length) add("conditions", "missing", "Add at least one condition, so the rule knows which emails it's for.");
  form.conditions.forEach((c, i) => {
    const at = `condition:${i}` as const;
    if (!isComplete(c)) {
      add(at, "missing", isTyped(c.field) ? "Type what to look for." : `Pick a ${FIELD_NAMES[c.field].toLowerCase()}.`);
      return;
    }
    if (c.field === "label" && world.labels) {
      const gone = c.values.some((v) => v.startsWith("label:") && !world.labels!.some((l) => `label:${l.id}` === v));
      if (gone) add(at, "wrong", "This label was deleted. Remove it, or pick another.");
    }
    if (c.field === "label" && c.op === "isNot") {
      add(at, "note", "New mail has no labels yet: AI adds them a moment later. This rule won't wait, so it takes an email even if it's about to get this label.");
    }
    if (form.match === "all" && form.conditions.slice(0, i).some((other) => excludes(other, c))) {
      add(at, "wrong", "This is the opposite of a condition above, so no email can match both. Remove one, or match any of these.");
    }
  });

  // Actions.
  // Stopping alone is worth a rule: it keeps this mail from those below.
  if (!form.actions.length && !form.notify && !form.stop) add("actions", "missing", "Add something for the rule to do.");
  const movedAlready = new Set<AccountId>();
  form.actions.forEach((a, i) => {
    const at = `action:${i}` as const;
    const before = form.actions.slice(0, i);
    if ((a.kind === "done" && before.some((b) => b.kind === "move")) || (a.kind === "move" && before.some((b) => b.kind === "done"))) {
      add(at, "wrong", "An email can go to a folder or be marked Done, not both. Remove one of the two.");
    }
    if (a.kind === "label") {
      if (a.label === null) add(at, "missing", "Pick a label.");
      else if (world.labels && !world.labels.some((l) => l.id === a.label)) add(at, "wrong", "This label was deleted. Pick another.");
      else if (before.some((b) => b.kind === "label" && b.label === a.label)) add(at, "wrong", "This label is added above already.");
    }
    if (a.kind !== "move") return;
    if (a.folder === null) return add(at, "missing", "Pick a folder.");
    if (!world.folders) return;
    const folder = world.folders.find((f) => f.id === a.folder);
    if (!folder) return add(at, "wrong", "This folder was deleted. Pick another.");
    if (!scope.some((s) => s.id === folder.account)) {
      add(at, "wrong", `This folder is in ${label(folder.account)}, whose mail this rule leaves alone. Pick another folder, or add the account above.`);
    } else if (movedAlready.has(folder.account)) {
      add(at, "wrong", `Mail in ${label(folder.account)} goes to a folder above already, and an email can only go to one.`);
    }
    movedAlready.add(folder.account);
  });

  if (form.notify && form.actions.some((a) => a.kind === "mute")) {
    add("notify", "note", "This rule also mutes the conversation, which keeps later replies quiet. You'll hear about the first email only.");
  }
  return issues;
}

/** Whether no email can match both: one asks for what the other rules out. */
function excludes(a: RuleCondition, b: RuleCondition): boolean {
  if (a.field !== b.field || isNegative(a.op) === isNegative(b.op)) return false;
  if (a.field === "attachment") return true;
  const [asks, rules] = isNegative(a.op) ? [b, a] : [a, b];
  // "contains x" and "isn't x" can both be true.
  if (asks.op === "contains" && rules.op === "isNot") return false;
  const out = new Set(cleanValues(rules.values).map((v) => v.toLowerCase()));
  // Any other value would still do.
  return asks.values.length > 0 && cleanValues(asks.values).every((v) => out.has(v.toLowerCase()));
}

/** The rule's accounts whose mail stays where it is, though the rule moves another's: a folder holds one account's mail. */
export function accountsNotMoved(form: RuleForm, world: RuleWorld): AccountView[] {
  const moves = form.actions.filter((a) => a.kind === "move");
  if (!moves.length || !world.folders) return [];
  const covered = new Set(
    moves.map((a) => (a.folder === null ? a.account : world.folders!.find((f) => f.id === a.folder)?.account)),
  );
  // One that still waits for its folder can turn out to be any account's.
  return covered.has(undefined) ? [] : accountsOf(form, world.accounts).filter((a) => !covered.has(a.id));
}

/** Why an action can't be added next to those that are there; undefined if it can. */
export function whyNotAdd(kind: ActionKind, form: RuleForm, world: RuleWorld): string | undefined {
  const has = (k: ActionKind) => form.actions.some((a) => a.kind === k);
  if (kind === "label") return undefined;
  if (kind === "move") {
    if (has("done")) return "This rule marks mail Done, which takes it out of the Inbox already";
    return has("move") && !accountsNotMoved(form, world).length ? "An email can only go to one folder" : undefined;
  }
  if (kind === "done" && has("move")) return "This rule moves mail to a folder already";
  return has(kind) ? "Added already" : undefined;
}

// ---- names ----

const NAME_MAX = 48;
const FALLBACK_NAME = "New rule";

/** Mail providers anyone can have an address at: their name says nothing about who wrote. For names only. */
const FREE_MAIL = /^(gmail|googlemail|outlook|hotmail|live|yahoo|icloud|me|aol|gmx|proton|protonmail|yandex|mail)$/;

const capitalized = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** "Acme" for reports@mail.acme.example; a free mail provider's address stays whole. */
function senderName(value: string): string {
  const at = value.lastIndexOf("@");
  if (at < 0 && !/^[\w-]+(\.[\w-]+)+$/.test(value)) return capitalized(value);
  const parts = value.slice(at + 1).toLowerCase().split(".").filter(Boolean);
  if (parts.length > 1) parts.pop();
  // "acme.co.uk"
  if (parts.length > 1 && /^(co|com|org|net|ac|gov|edu)$/.test(parts[parts.length - 1])) parts.pop();
  const name = parts[parts.length - 1] ?? value;
  return at > 0 && FREE_MAIL.test(name) ? value : capitalized(name);
}

function conditionName(c: RuleCondition, names: RuleNames): string {
  if (c.field === "attachment") return "With attachments";
  const values = cleanValues(c.values);
  if (!values.length) return "";
  switch (c.field) {
    case "from":
      return anyOf(values.map(senderName));
    case "to":
      return `To ${anyOf(values)}`;
    case "fileName":
      return `Files named ${anyOf(values)}`;
    case "category":
    case "label":
      return anyOf(values.map((v) => valueText(c.field, v, names)));
    default:
      return capitalized(anyOf(values));
  }
}

/** A name from what the rule looks for: "Acme: PO Report". */
export function suggestName(conditions: readonly RuleCondition[], names: RuleNames): string {
  const parts = conditions.filter((c) => !isNegative(c.op)).map((c) => conditionName(c, names)).filter(Boolean);
  const name = parts.slice(0, 2).join(": ");
  if (!name) return FALLBACK_NAME;
  return name.length > NAME_MAX ? `${name.slice(0, NAME_MAX - 1).trimEnd()}…` : name;
}

// ---- from an email ----

const PREFIX = /^\s*(?:(?:re|fwd?|aw|wg|sv|vs|antw|tr|rv)(?:\[\d+\])?\s*:|\[ext(?:ernal)?\]|ext(?:ernal)?\s*:)\s*/i;
/** What changes from one email of a kind to the next: anything with a digit in it, weekdays and months. */
const VARIES =
  /\S*\d\S*(?:\s*(?:am|pm)\b)?|\b(?:mon|tues|wednes|thurs|fri|satur|sun)day\b|\b(?:january|february|april|june|july|september|october|november|december)\b|\b(?:jan|feb|mar|march|apr|may|jun|jul|aug|august|sept?|oct|nov|dec)\b\.?(?=\s*\d)/gi;
/** A month's short name, or May and March, after a number: "28 Dec". Kept apart, as they're words on their own. */
const DAY_FIRST = /\d+(?:st|nd|rd|th)?\s+(?:jan|feb|mar|march|apr|may|jun|jul|aug|august|sept?|oct|nov|dec)\b\.?/gi;
const EDGES = /^[\s\-–—:;,.|/\\#&+*)\]]+|[\s\-–—:;,.|/\\#&+*([]+$/g;
const LOOSE_START = /^(?:for|of|on|the|to|from|at|in|by|and|with)\s+/i;
const LOOSE_END = /\s+(?:for|of|on|the|to|from|at|in|by|and|with|no|nr|a|an|is)\.?$/i;

/**
 * The part of a subject that the next email like it will have too: without
 * Re and Fwd, dates and numbers. It's one unbroken piece of the subject, so
 * "contains" finds it. "" when nothing of use is left.
 */
export function distinctiveSubject(subject: string): string {
  let rest = subject;
  while (PREFIX.test(rest)) rest = rest.replace(PREFIX, "");
  const pieces = rest.replace(DAY_FIRST, "\n").replace(VARIES, "\n").split("\n").map(tidied);
  const letters = (text: string) => text.match(/\p{L}/gu)?.length ?? 0;
  const best = pieces.reduce((a, b) => (letters(b) > letters(a) ? b : a), "");
  return letters(best) >= 3 ? best : "";
}

/** Without loose punctuation, brackets that aren't closed, and small words at either end. */
function tidied(piece: string): string {
  let text = piece;
  for (let before = ""; before !== text; ) {
    before = text;
    text = text.trim();
    // "[spark-rs] CI passed" keeps its brackets; "Order (ref" loses what's after the open one.
    const open = Math.max(text.lastIndexOf("("), text.lastIndexOf("["));
    if (open > 0 && !/[)\]]/.test(text.slice(open))) text = text.slice(0, open);
    if (!/^[([]/.test(text) && /^[^([]*[)\]]/.test(text)) text = text.replace(/^[^([]*?[)\]]/, "");
    text = text.replace(EDGES, (edge, at: number) => (at > 0 && /^\]|^\)/.test(edge) ? edge : ""));
    text = text.replace(LOOSE_START, "").replace(LOOSE_END, "");
  }
  return text;
}

/**
 * A rule for mail like this one: from its sender, with the same kind of
 * subject, in its account. What to do with it is left to the user, and so is
 * the name, which the builder suggests. The sender is matched whole, as
 * "contains ann@x.com" would take joann@x.com's mail too.
 */
export function ruleFromMessage(m: Pick<Message, "account" | "address" | "from" | "subject">): RuleDraft {
  const subject = distinctiveSubject(m.subject);
  const sender = m.address.trim() || m.from.trim();
  return {
    name: "",
    enabled: true,
    accounts: [m.account],
    match: "all",
    conditions: [
      ...(sender ? [{ field: "from", op: "is", values: [sender] } as const] : []),
      ...(subject ? [{ field: "subject", op: "contains", values: [subject] } as const] : []),
    ].map((c) => ({ ...c, values: [...c.values] })),
    actions: [],
    stop: false,
    notify: false,
  };
}
