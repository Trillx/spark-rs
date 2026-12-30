import { fieldHistory, type FieldState } from "./fieldHistory";
import { IS_LINUX, undoCommand } from "./shortcuts";

// Undo and redo in text fields and editors, on Linux: WebKitGTK leaves their keys to the app, where
// other web views have them built in. It does keep a history, but one for the whole window, frames
// included, that doesn't notice when the app changes a field. So text fields have one each here
// (`fieldHistory`), and WebKitGTK's is only used for the editors, which only the user changes.

type Field = HTMLInputElement | HTMLTextAreaElement;
type Command = "undo" | "redo";

const histories = new WeakMap<Field, ReturnType<typeof fieldHistory>>();
let before: { field: Field; state: FieldState; replacement?: boolean } | null = null;

/** By name: what's in a frame isn't one of this page's own elements, so `instanceof` won't do. */
function isField(target: EventTarget | null): target is Field {
  return /^(?:INPUT|TEXTAREA)$/.test((target as Element | null)?.tagName ?? "");
}

const stateOf = (f: Field): FieldState => ({ value: f.value, start: f.selectionStart, end: f.selectionEnd });

/** Makes undo and redo work in this window's text fields; an editor's frame calls `undoOnKey` itself. */
export function installUndoKeys() {
  if (!IS_LINUX) return;
  // Capturing, to come before the field's own handler, which may change it.
  window.addEventListener("beforeinput", (e) => (before = isField(e.target) ? { field: e.target, state: stateOf(e.target) } : null), true);
  window.addEventListener(
    "input",
    (e) => {
      const field = e.target;
      const kind = (e as InputEvent).inputType;
      if (!isField(field) || before?.field !== field || !kind || kind.startsWith("history")) return;
      let history = histories.get(field);
      if (!history) histories.set(field, (history = fieldHistory()));
      history.changed(before.state, stateOf(field), before.replacement ? "insertReplacementText" : kind);
      before = null;
    },
    true,
  );
  window.addEventListener("keydown", undoOnKey, true);
}

/** Replace text up to the caret in one undo step, including in Linux's per-field history. */
export function replaceFieldText(field: HTMLInputElement, start: number, text: string) {
  const end = field.selectionEnd!;
  const previous = before;
  if (IS_LINUX) before = { field, state: stateOf(field), replacement: true };
  field.setSelectionRange(start, end);
  if (field.ownerDocument.execCommand("insertText", false, text)) return true;
  field.setSelectionRange(end, end);
  before = previous;
  return false;
}

/** Undoes or redoes when that's what the key asks for, where it was pressed. Returns whether it was. */
export function undoOnKey(e: KeyboardEvent): boolean {
  const command = undoCommand(e);
  if (!IS_LINUX || !command || e.isComposing) return false;
  const target = e.target as HTMLElement;
  if (isField(target)) stepField(target, command);
  else if (target.isContentEditable) stepEditor(target, command);
  else return false;
  e.preventDefault();
  return true;
}

function stepField(field: Field, command: Command) {
  const state = histories.get(field)?.step(command, field.value);
  if (!state) return;
  // The element's own setter: React's, on this one field, would take the change for its own and not tell.
  const proto = field.tagName === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(field, state.value);
  if (state.start !== null) field.setSelectionRange(state.start, state.end);
  field.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: command === "undo" ? "historyUndo" : "historyRedo" }));
}

/**
 * Steps back (or forward) to the editor's own latest change in WebKitGTK's history. Changes to text
 * fields are passed over, and so are those to an editor that's gone, which show nothing. Another
 * editor's change, like the signature's, isn't undone from here.
 */
function stepEditor(editor: HTMLElement, command: Command) {
  const doc = editor.ownerDocument;
  const page = doc.defaultView!.parent;
  const windows = [page, ...[...page.document.querySelectorAll("iframe")].map((f) => f.contentWindow)];
  const heard: EventTarget[] = [];
  // Asked before each change is undone. Refused, it stays as it is, but counts as undone.
  const onAsked = (asked: Event) => {
    if (asked.target) heard.push(asked.target);
    if (asked.target === editor) return;
    asked.preventDefault();
    asked.stopImmediatePropagation();
  };
  for (const w of windows) w?.addEventListener("beforeinput", onAsked, true);
  try {
    for (let i = 0; i < 1000 && doc.queryCommandEnabled(command); i++) {
      heard.length = 0;
      doc.execCommand(command);
      if (heard.includes(editor)) break;
      if (heard.length && !isField(heard[0])) {
        // Back to where it was, for when it's undone from its own editor.
        doc.execCommand(command === "undo" ? "redo" : "undo");
        break;
      }
    }
  } finally {
    for (const w of windows) w?.removeEventListener("beforeinput", onAsked, true);
  }
}
