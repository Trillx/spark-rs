// What Ctrl+Z steps back through: the user's last changes, newest first. A toast shows only the
// latest one, for a few seconds; marking several emails Done in a row leaves the others here.

/** How long a change can be undone with Ctrl+Z, unless it's final sooner (an email that goes out). */
export const UNDO_MS = 60_000;

export interface UndoStep {
  /** Its toast's. */
  id: number;
  /** What was done, in the toast's words: "Marked as Done". */
  text: string;
  undo: () => unknown;
  /** From then on it's final. */
  until: number;
}

export interface UndoHistory {
  add(step: UndoStep): void;
  /** The latest change that can still be undone. It stays until it's dropped. */
  newest(now: number): UndoStep | undefined;
  /** Takes out a change that was undone. */
  drop(id: number): void;
  clear(): void;
}

export function undoHistory(): UndoHistory {
  let steps: UndoStep[] = [];
  return {
    add: (step) => void steps.push(step),
    newest(now) {
      // Each has its own time: a send made final can have older changes behind it that aren't.
      steps = steps.filter((s) => s.until > now);
      return steps.at(-1);
    },
    drop: (id) => void (steps = steps.filter((s) => s.id !== id)),
    clear: () => void (steps = []),
  };
}
