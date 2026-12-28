// The rules Settings → Rules offers to start from. Each opens the builder
// filled in; the folder, the label and whose mail it is stay the user's to say.

import type { RuleForm } from "./rules";

export interface RuleExample {
  key: "receipts" | "autoReplies" | "shipping" | "reports" | "newsletters" | "calendar" | "vip" | "notToMe";
  title: string;
  detail: string;
  /** `{me}` in a value stands for the user's addresses. */
  rule: RuleForm;
}

const base = { enabled: true, accounts: [], match: "all", stop: false, notify: false } satisfies Partial<RuleForm>;

export const RULE_EXAMPLES: RuleExample[] = [
  {
    key: "receipts",
    title: "Receipts and invoices",
    detail: "Keep them together in a folder",
    rule: {
      ...base,
      name: "Receipts and invoices",
      conditions: [
        { field: "subject", op: "contains", values: ["receipt", "invoice", "order confirmation", "payment received"] },
      ],
      actions: [{ kind: "move", folder: null }],
    },
  },
  {
    key: "autoReplies",
    title: "Automatic replies",
    detail: "Out of office notes leave the Inbox",
    rule: {
      ...base,
      name: "Automatic replies",
      conditions: [
        { field: "subject", op: "contains", values: ["automatic reply", "auto-reply", "autoreply", "out of office"] },
      ],
      actions: [{ kind: "done" }, { kind: "read" }],
    },
  },
  {
    key: "shipping",
    title: "Shipping notices",
    detail: "Label what's on its way",
    rule: {
      ...base,
      name: "Shipping notices",
      conditions: [
        { field: "subject", op: "contains", values: ["shipped", "on its way", "out for delivery", "delivered", "tracking"] },
      ],
      actions: [{ kind: "label", label: null }],
    },
  },
  {
    key: "reports",
    title: "Reports from one sender",
    detail: "File them by themselves, already read",
    rule: {
      ...base,
      name: "",
      conditions: [
        { field: "from", op: "contains", values: [] },
        { field: "subject", op: "contains", values: ["report"] },
      ],
      actions: [{ kind: "move", folder: null }, { kind: "read" }],
    },
  },
  {
    key: "newsletters",
    title: "Newsletters",
    detail: "A folder to read them from when you like",
    rule: {
      ...base,
      name: "Newsletters",
      conditions: [{ field: "category", op: "is", values: ["newsletters"] }],
      actions: [{ kind: "move", folder: null }],
    },
  },
  {
    key: "calendar",
    title: "Answers to invitations",
    detail: "“Accepted” and “Declined” notices are Done",
    rule: {
      ...base,
      name: "Answers to invitations",
      conditions: [{ field: "subject", op: "contains", values: ["Accepted:", "Declined:", "Tentative:"] }],
      actions: [{ kind: "done" }, { kind: "read" }],
    },
  },
  {
    key: "vip",
    title: "Someone important",
    detail: "On top of the Inbox, and it always notifies",
    rule: {
      ...base,
      name: "",
      conditions: [{ field: "from", op: "contains", values: [] }],
      actions: [{ kind: "priority" }],
      notify: true,
    },
  },
  {
    key: "notToMe",
    title: "Not addressed to me",
    detail: "Mail to a list or group, without your address",
    rule: {
      ...base,
      name: "Not addressed to me",
      conditions: [{ field: "to", op: "notContains", values: ["{me}"] }],
      actions: [{ kind: "label", label: null }],
    },
  },
];

/** The example's rule, ready for the builder, with the user's own addresses in it. */
export function fromExample(example: RuleExample, addresses: string[]): RuleForm {
  const rule = structuredClone(example.rule);
  for (const c of rule.conditions) c.values = c.values.flatMap((v) => (v === "{me}" ? addresses : [v]));
  return rule;
}
