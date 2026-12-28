import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AccountId } from "./types";

// Mirrors src-tauri/src/rules.rs and the store's rules.rs: the user's own
// rules, which sort new mail as it arrives. They run in the app, in every
// kind of account, top to bottom.

/** What a condition looks at. */
export type RuleField =
  /** The sender's name or address. */
  | "from"
  /** Anyone it's to or copied to, by name or address. */
  | "to"
  | "subject"
  /** The email's text. */
  | "body"
  /** Whether it has files: `is` or `isNot`, with no values. */
  | "attachment"
  /** A file's name. */
  | "fileName"
  /** A `Category`: people, notifications, newsletters. */
  | "category"
  /** `auto:toRespond` (an Auto-Label) or `label:12` (one of the user's, by id). */
  | "label";

/** `attachment`, `category` and `label` take only `is` and `isNot`. */
export type RuleOp = "contains" | "notContains" | "is" | "isNot";

/** True if any of `values` matches (for `notContains` and `isNot`: if none does). Capitals don't count. */
export interface RuleCondition {
  field: RuleField;
  op: RuleOp;
  values: string[];
}

/** Everything a rule can do can be undone. */
export type RuleAction =
  /** For mail of the folder's own account only: a rule for several accounts has one of these per account. */
  | { kind: "move"; folder: number }
  | { kind: "done" }
  /** One of the user's labels, by id. */
  | { kind: "label"; label: number }
  | { kind: "priority" }
  | { kind: "pin" }
  | { kind: "read" }
  | { kind: "mute" };

/** A rule as the builder edits it. */
export interface RuleDraft {
  name: string;
  enabled: boolean;
  /** Only these accounts' mail; empty for every account's. */
  accounts: AccountId[];
  match: "all" | "any";
  conditions: RuleCondition[];
  actions: RuleAction[];
  /** Rules below this one don't run on mail it matches. */
  stop: boolean;
  /** Notifies about mail it matches, even mail it moves out of the Inbox. */
  notify: boolean;
}

export interface Rule extends RuleDraft {
  id: number;
  createdAt: number;
  /** What stops part of it from working, e.g. its folder was deleted. */
  problem?: string;
}

/** The Inbox's mail a rule would match now. */
export interface RulePreview {
  /** Newest first. */
  messages: number[];
  /** Emails it can't tell about, whose text isn't downloaded yet. */
  unknown: number;
}

/** What a rule did to one email. */
export interface RuleRun {
  id: number;
  /** Left out once the rule is deleted. */
  ruleId?: number;
  ruleName: string;
  messageId: number;
  from: string;
  subject: string;
  at: number;
  /** In words: "Moved to PO Reports", "Marked as Priority". */
  did: string[];
  undone: boolean;
}

/** A rule AI wrote from the user's words, for the builder to show before it's saved. */
export interface RuleSuggestion {
  rule: RuleDraft;
  /** A folder it should move mail to that doesn't exist yet; the user creates it first. */
  newFolder?: { account: AccountId; name: string };
  /** A label it should add that doesn't exist yet. */
  newLabel?: string;
  /** What it couldn't do of what was asked. */
  note?: string;
}

/** In a plain browser the rules are made up and sort the demo mailbox, in memory. */
const demo = () => import("./lib/demoRules");

/** In the order they run. */
export function listRules(): Promise<Rule[]> {
  if (isTauri()) return invoke("list_rules");
  return demo().then((d) => d.listRules());
}

/** Creates a rule (`id` null, at the end) or changes one. It sorts mail that arrives from now on. */
export function saveRule(id: number | null, rule: RuleDraft): Promise<Rule> {
  if (isTauri()) return invoke("save_rule", { id, rule });
  return demo().then((d) => d.saveRule(id, rule));
}

export function deleteRule(id: number): Promise<void> {
  if (isTauri()) return invoke("delete_rule", { id });
  return demo().then((d) => d.deleteRule(id));
}

export function setRuleEnabled(id: number, enabled: boolean): Promise<void> {
  if (isTauri()) return invoke("set_rule_enabled", { id, enabled });
  return demo().then((d) => d.setRuleEnabled(id, enabled));
}

/** Every rule's id, in the order they should run. */
export function reorderRules(ids: number[]): Promise<void> {
  if (isTauri()) return invoke("reorder_rules", { ids });
  return demo().then((d) => d.reorderRules(ids));
}

/** What an unsaved rule would match in the Inbox now. Changes nothing. */
export function previewRule(rule: RuleDraft): Promise<RulePreview> {
  if (isTauri()) return invoke("preview_rule", { rule });
  return demo().then((d) => d.previewRule(rule));
}

/** Runs a saved rule on mail that's here already. Resolves to the runs, for `undoRuleRuns`. */
export function applyRule(id: number, messages: number[]): Promise<number[]> {
  if (isTauri()) return invoke("apply_rule", { id, messages });
  return demo().then((d) => d.applyRule(id, messages));
}

/** Puts mail back as it was before these runs. */
export function undoRuleRuns(runs: number[]): Promise<void> {
  if (isTauri()) return invoke("undo_rule_runs", { runs });
  return demo().then((d) => d.undoRuleRuns(runs));
}

/** The log, newest first: every rule's, or one's. */
export function listRuleRuns(rule: number | null, limit: number): Promise<RuleRun[]> {
  if (isTauri()) return invoke("list_rule_runs", { rule, limit });
  return demo().then((d) => d.listRuleRuns(rule, limit));
}

/** Asks AI for a rule in the user's own words. Saves nothing. */
export function suggestRule(text: string): Promise<RuleSuggestion> {
  if (isTauri()) return invoke("suggest_rule", { text });
  return demo().then((d) => d.suggestRule(text));
}

/** The rules changed, or one ran on new mail: reload `listRules` and `listRuleRuns`. Returns the unsubscribe. */
export function onRulesChanged(handler: () => void): () => void {
  if (!isTauri()) return () => {};
  const off = listen<null>("rules-changed", () => handler());
  return () => void off.then((unlisten) => unlisten());
}
