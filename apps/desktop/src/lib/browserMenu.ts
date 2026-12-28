// The browser's own right-click menu (Back, Refresh, Save as, Print) has no
// place on the app's chrome. It stays where it's of use: in text fields, on
// selected text, and on the links, pictures and text of an email's body, for
// copying them.

const FIELDS =
  "textarea, [contenteditable='true'], [contenteditable=''], [contenteditable='plaintext-only'], " +
  "input:not([type='checkbox'], [type='radio'], [type='range'], [type='color'], [type='button'], [type='submit'], [type='file'])";

/** An email's plain-text body (`TextBody`). */
const BODY = "[data-body]";
/** An email's picture opened over the window (`ImageViewer`). */
const VIEWED = "[role='dialog'][aria-modal] img";

/** Whether a right-click at a point (of the target's own document) gets the browser's menu. */
export function keepsBrowserMenu(target: EventTarget | null, x: number, y: number): boolean {
  const el = elementOf(target);
  if (!el) return false;
  if (el.closest(FIELDS) || el.matches(VIEWED)) return true;
  if (onSelection(el.ownerDocument, x, y)) return true;
  // Emails' HTML shows in a frame of its own; the app itself never is in one.
  const inFrame = el.ownerDocument !== document;
  if (!inFrame && !el.closest(BODY)) return false;
  return el.closest("a[href], img, picture, video") !== null || onText(el, x, y);
}

/** Whether text is selected in the document `target` is in, or in the frame it is. */
export function hasSelectedText(target: EventTarget | null): boolean {
  const el = elementOf(target);
  const doc = el instanceof HTMLIFrameElement ? el.contentDocument : el?.ownerDocument;
  const selection = doc?.getSelection();
  return selection !== null && selection !== undefined && !selection.isCollapsed && selection.toString().trim() !== "";
}

/** `instanceof` knows only this window's elements, not a frame's. */
function elementOf(target: EventTarget | null): Element | null {
  const node = target as Node | null;
  if (node?.nodeType === Node.ELEMENT_NODE) return node as Element;
  return node?.nodeType === Node.TEXT_NODE ? node.parentElement : null;
}

function onSelection(doc: Document, x: number, y: number) {
  const selection = doc.getSelection();
  if (!selection || selection.isCollapsed) return false;
  for (let i = 0; i < selection.rangeCount; i++) if (covers(selection.getRangeAt(i), x, y)) return true;
  return false;
}

/** The target is the innermost element, so the text under the pointer is one of its own nodes. */
function onText(el: Element, x: number, y: number) {
  const range = el.ownerDocument.createRange();
  return [...el.childNodes].some((node) => {
    if (node.nodeType !== Node.TEXT_NODE || !node.nodeValue?.trim()) return false;
    range.selectNodeContents(node);
    return covers(range, x, y);
  });
}

function covers(range: Range, x: number, y: number) {
  return [...range.getClientRects()].some((r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom);
}

/** Keeps the browser's menu off this window's chrome. Called once, as the window starts. */
export function limitBrowserMenu() {
  const wired = new WeakSet<Document>();
  const onMenu = (e: MouseEvent) => {
    // Asked for with the keyboard, it's for what's selected, wherever its point is.
    const byKey = (e as PointerEvent).pointerType === "";
    if (byKey && hasSelectedText(e.target)) return;
    if (!keepsBrowserMenu(e.target, e.clientX, e.clientY)) e.preventDefault();
  };
  // A frame's right-clicks stay in it. A press in an email's frame reaches its <iframe> here
  // (`MessageBody`), before the menu it asks for: that's when the frame's document is listened to.
  // Each email it shows is a new document.
  const wire = (e: Event) => {
    const doc = e.target instanceof HTMLIFrameElement ? e.target.contentDocument : null;
    if (!doc || wired.has(doc)) return;
    wired.add(doc);
    doc.addEventListener("contextmenu", onMenu);
  };
  // Capturing, so it holds for clicks a component keeps to itself, too.
  window.addEventListener("contextmenu", onMenu, true);
  window.addEventListener("pointerdown", wire, true);
  document.addEventListener("load", wire, true);
}
