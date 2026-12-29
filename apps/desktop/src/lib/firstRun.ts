// The first-run setup: what a new user goes through before their first mailbox opens
// (components/FirstRunSetup.tsx). Which step it's at is kept, so quitting partway picks up there. Like
// the view settings it's in localStorage: it's about this machine's window, not the mail.

export type SetupStep = "welcome" | "accounts" | "look" | "senders" | "alerts" | "ai" | "agents" | "done";

/** The choices after the accounts, each of which can be skipped. */
export const CHOICES = ["look", "senders", "alerts", "ai", "agents"] as const satisfies SetupStep[];

export interface SetupState {
  /** The step it's at, or null when it isn't showing. */
  step: SetupStep | null;
  /** The choices were made or skipped once, so adding a first account again doesn't ask them again. */
  chosen: boolean;
}

const STEPS: readonly SetupStep[] = ["welcome", "accounts", ...CHOICES, "done"];
const KEY = "spark-rs.setup";

export function parseSetup(text: string | null): SetupState | null {
  if (text === null) return null;
  try {
    const { step, chosen } = JSON.parse(text) as Partial<SetupState>;
    return { step: STEPS.includes(step as SetupStep) ? (step as SetupStep) : null, chosen: chosen === true };
  } catch {
    return null;
  }
}

/** What was saved; null on a computer that never showed the setup. */
export const loadSetup = () => parseSetup(localStorage.getItem(KEY));

export function saveSetup(state: SetupState) {
  localStorage.setItem(KEY, JSON.stringify(state));
}

/** Where the setup stands at launch, once it's known whether there's a real account. */
export function launchSetup(saved: SetupState | null, hasAccount: boolean): SetupState {
  // Accounts but no setup: they were added before spark-rs had one.
  if (!saved) return hasAccount ? { step: null, chosen: true } : { step: "welcome", chosen: false };
  if (saved.step === null) return saved;
  // Every other step is about an account; one at the welcome may have been added just before quitting.
  if (!hasAccount) return { ...saved, step: "welcome" };
  return saved.step === "welcome" ? { ...saved, step: "accounts" } : saved;
}

/** Accounts came or went. The last one removed goes back to the welcome, and the first one added leaves it. */
export function accountsChanged(state: SetupState, had: boolean, has: boolean): SetupState {
  if (had && !has) return { ...state, step: "welcome" };
  if (!had && has && state.step === "welcome") return { ...state, step: "accounts" };
  return state;
}

export function nextStep({ step, chosen }: SetupState): SetupState {
  if (step === null || step === "done") return { step: null, chosen: true };
  if (step === "accounts" && chosen) return { step: null, chosen };
  const next = STEPS[STEPS.indexOf(step) + 1];
  return { step: next, chosen: chosen || next === "done" };
}

/** Null when there's nothing to go back to: the accounts are the first step once there are any. */
export function previousStep(step: SetupStep): SetupStep | null {
  return step === "welcome" || step === "accounts" ? null : STEPS[STEPS.indexOf(step) - 1];
}
