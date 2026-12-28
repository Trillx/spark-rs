import assert from "node:assert/strict";
import { test } from "node:test";
import type { AccountView } from "../types.ts";
import { RULE_EXAMPLES, fromExample } from "./ruleExamples.ts";
import { ruleIssues } from "./rules.ts";

const world = { accounts: [{ id: 1, label: "Work" } as AccountView], folders: [], labels: [] };

test("every example opens with nothing wrong, only things to fill in", () => {
  for (const example of RULE_EXAMPLES) {
    const issues = ruleIssues(fromExample(example, ["me@x.com"]), world);
    assert.deepEqual(issues.filter((i) => i.kind !== "missing"), [], example.title);
  }
});

test("an example gets the user's addresses, and stays as it was itself", () => {
  const example = RULE_EXAMPLES.find((e) => e.key === "notToMe")!;
  assert.deepEqual(fromExample(example, ["a@x.com", "b@x.com"]).conditions[0].values, ["a@x.com", "b@x.com"]);
  assert.deepEqual(example.rule.conditions[0].values, ["{me}"]);
});
