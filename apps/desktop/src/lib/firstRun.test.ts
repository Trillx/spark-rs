import assert from "node:assert/strict";
import { test } from "node:test";
import { accountsChanged, CHOICES, launchSetup, nextStep, parseSetup, previousStep, type SetupState } from "./firstRun.ts";

test("a new computer starts at the welcome; one that already has accounts never sees it", () => {
  assert.deepEqual(launchSetup(null, false), { step: "welcome", chosen: false });
  assert.deepEqual(launchSetup(null, true), { step: null, chosen: true });
});

test("quitting partway picks up at the same step", () => {
  assert.equal(launchSetup({ step: "alerts", chosen: false }, true).step, "alerts");
  // The account was added, then it quit before moving on.
  assert.equal(launchSetup({ step: "welcome", chosen: false }, true).step, "accounts");
  // Its account is gone: the choices are about one.
  assert.equal(launchSetup({ step: "alerts", chosen: false }, false).step, "welcome");
});

test("finished, or left for the sample mail, it doesn't come back by itself", () => {
  assert.equal(launchSetup({ step: null, chosen: true }, true).step, null);
  assert.equal(launchSetup({ step: null, chosen: false }, false).step, null);
});

test("Next goes through every step once, then closes", () => {
  let state: SetupState = { step: "accounts", chosen: false };
  const seen = [];
  while (state.step) {
    seen.push(state.step);
    state = nextStep(state);
  }
  assert.deepEqual(seen, ["accounts", ...CHOICES, "done"]);
  assert.deepEqual(state, { step: null, chosen: true });
});

test("Back stops at the accounts", () => {
  assert.equal(previousStep("agents"), "ai");
  assert.equal(previousStep("look"), "accounts");
  assert.equal(previousStep("accounts"), null);
  assert.equal(previousStep("welcome"), null);
});

test("removing the last account goes back to the welcome, and adding one again doesn't ask the choices again", () => {
  const done = { step: null, chosen: true };
  const welcome = accountsChanged(done, true, false);
  assert.equal(welcome.step, "welcome");
  const added = accountsChanged(welcome, false, true);
  assert.equal(added.step, "accounts");
  assert.deepEqual(nextStep(added), { step: null, chosen: true });
});

test("other changes to the accounts leave it where it is", () => {
  const exploring = { step: null, chosen: false };
  // Added in Settings while looking at the sample mail.
  assert.equal(accountsChanged(exploring, false, true), exploring);
  const adding: SetupState = { step: "accounts", chosen: false };
  assert.equal(accountsChanged(adding, true, true), adding);
});

test("a saved state that can't be read is as good as none", () => {
  assert.equal(parseSetup(null), null);
  assert.equal(parseSetup("{"), null);
  assert.equal(parseSetup("null"), null);
  assert.deepEqual(parseSetup('{"step":"gone","chosen":true}'), { step: null, chosen: true });
});
