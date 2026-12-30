import { useSyncExternalStore } from "react";
import { mentionAt } from "./addresses";
import { replaceFieldText } from "./undoKeys";

// Settings → Composer. Like Reply in the conversation, this is a preference of this computer.
const KEY = "spark-rs.autocorrect";
const listeners = new Set<() => void>();

export function saveAutocorrect(on: boolean) {
  localStorage.setItem(KEY, on ? "on" : "off");
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  window.addEventListener("storage", listener);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", listener);
  };
}

export function useAutocorrect() {
  return useSyncExternalStore(subscribe, () => localStorage.getItem(KEY) !== "off");
}

interface Caret {
  node: HTMLInputElement | Text;
  offset: number;
}

/** Work within one run of text, so a correction never flattens formatting or crosses a chip. */
function caretIn(root: HTMLElement): Caret | null {
  if (root instanceof HTMLInputElement) {
    if (root.selectionStart === null || root.selectionStart !== root.selectionEnd) return null;
    return { node: root, offset: root.selectionStart };
  }
  const sel = root.ownerDocument.getSelection();
  const node = sel?.focusNode;
  if (!sel?.isCollapsed || node?.nodeType !== Node.TEXT_NODE || !root.contains(node)) return null;
  if (node.parentElement?.closest("a, code, pre, [contenteditable=false], [spellcheck=false]")) return null;
  return { node: node as Text, offset: sel.focusOffset };
}

// A format change can split an address or a word across two text nodes.
function joined(node: Text, side: "previousSibling" | "nextSibling") {
  let part: Node = node;
  while (!part[side] && part.parentElement?.matches("a,b,code,em,font,i,s,span,strong,sub,sup,u")) {
    part = part.parentElement;
  }
  const edge = side === "previousSibling" ? -1 : 0;
  return /\S/.test(part[side]?.textContent?.at(edge) ?? "");
}

function replace({ node, offset }: Caret, start: number, text: string) {
  if (node instanceof HTMLInputElement) return replaceFieldText(node, start, text);
  const doc = node.ownerDocument;
  const sel = doc.getSelection()!;
  sel.setBaseAndExtent(node, start, node, offset);
  if (doc.execCommand("insertText", false, text)) return true;
  sel.collapse(node, offset);
  return false;
}

// Both editors share one local dictionary. Keep it out of startup, and never
// replay a keystroke if the dictionary wasn't ready when it was typed.
let correctionAt: typeof import("./autocorrect").correctionAt | undefined;

/** For the subject and the editable body. Leave pastes, dictation, IME and restored drafts alone. */
export function installAutocorrect(element: HTMLElement | null) {
  if (!element) return;
  if (!correctionAt) {
    void import("./autocorrect").then(
      (module) => (correctionAt = module.correctionAt),
      (error) => console.warn("Couldn't load the spelling dictionary", error),
    );
  }
  const root = element;
  let typed: Caret | null = null;
  let undo: { at: Caret; original: string; length: number } | null = null;

  function clear() {
    typed = undo = null;
  }

  function input(event: Event) {
    const previous = typed;
    clear();
    const e = event as InputEvent;
    if (e.inputType !== "insertText" || e.isComposing || e.data?.length !== 1) return;
    const at = caretIn(root);
    // Punctuation can finish a word we were typing, but mustn't start a
    // correction of a word just pasted or deliberately restored.
    if (/[a-z]/i.test(e.data) || (at && previous?.node === at.node && previous.offset + 1 === at.offset)) typed = at;
  }

  function correct(separator: string) {
    if (!typed) return false;
    const at = caretIn(root);
    if (at?.node !== typed.node || at.offset !== typed.offset) return false;
    const { node, offset } = at;
    const text = node instanceof HTMLInputElement ? node.value : node.data;
    const fix = correctionAt?.(text, offset);
    if (!fix) return false;
    if (!(node instanceof HTMLInputElement)) {
      if (mentionAt(text, offset)) return false;
      if (fix.start === 0 && joined(node, "previousSibling")) return false;
      if (offset === text.length && joined(node, "nextSibling")) return false;
    }
    const replacement = fix.replacement + separator;
    if (!replace(at, fix.start, replacement)) return false;
    const after = caretIn(root);
    if (after && separator && after.offset >= replacement.length) {
      undo = { at: after, original: text.slice(fix.start, offset), length: replacement.length };
    }
    return true;
  }

  function beforeInput(e: InputEvent) {
    if (e.defaultPrevented || !e.cancelable || e.isComposing) return;
    if (e.inputType === "deleteContentBackward" && undo) {
      const at = caretIn(root);
      if (at?.node === undo.at.node && at.offset === undo.at.offset && replace(at, at.offset - undo.length, undo.original)) {
        e.preventDefault();
      }
    } else if (e.inputType === "insertParagraph" || e.inputType === "insertLineBreak") {
      // Let the editor itself start the next paragraph or list item.
      correct("");
    } else if (e.inputType === "insertText" && e.data && /^[ ,!?;:]$/.test(e.data)) {
      // Wait past a period: "teh." could still be the start of a file name or address.
      if (correct(e.data)) e.preventDefault();
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key.startsWith("Arrow") || e.key === "Home" || e.key === "End") clear();
    // Enter in the subject moves straight to the body, without a beforeinput.
    if (root instanceof HTMLInputElement && e.key === "Enter" && !e.isComposing && !e.ctrlKey && !e.metaKey && !e.altKey) {
      correct("");
    }
  }

  root.addEventListener("keydown", onKey);
  root.addEventListener("beforeinput", beforeInput);
  root.addEventListener("input", input);
  root.addEventListener("blur", clear);
  root.addEventListener("pointerdown", clear);
  return () => {
    root.removeEventListener("keydown", onKey);
    root.removeEventListener("beforeinput", beforeInput);
    root.removeEventListener("input", input);
    root.removeEventListener("blur", clear);
    root.removeEventListener("pointerdown", clear);
  };
}
