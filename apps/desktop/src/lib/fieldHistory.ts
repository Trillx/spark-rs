/** What's in a text field, and what's selected (null in fields that don't say, like a number's). */
export interface FieldState {
  value: string;
  start: number | null;
  end: number | null;
}

/** The kinds of change (`inputType`) that go on as one step while the caret stays with them. */
const TYPING = new Set(["insertText", "deleteContentBackward", "deleteContentForward"]);

/**
 * A text field's undo history. It starts over when the app changes the field itself, as To does
 * once an address is complete and the chat once a message is sent: what came before no longer fits.
 */
export function fieldHistory() {
  let past: FieldState[] = [];
  let future: FieldState[] = [];
  let now: FieldState | null = null;
  let last = "";
  return {
    /** The user changed the field, by `kind` (its `inputType`). */
    changed(before: FieldState, after: FieldState, kind: string) {
      if (now?.value !== before.value) past = [];
      const goesOn = kind === last && TYPING.has(kind) && before.start === now?.start && before.end === now?.end;
      if (!goesOn || !past.length) past.push(before);
      future = [];
      now = after;
      last = kind;
    },
    /** What the field, now holding `value`, goes back (or forward again) to; null when there's nothing. */
    step(command: "undo" | "redo", value: string): FieldState | null {
      if (now?.value !== value) return null;
      const [from, to] = command === "undo" ? [past, future] : [future, past];
      const state = from.pop();
      if (!state) return null;
      to.push(now);
      now = state;
      last = "";
      return state;
    },
  };
}
