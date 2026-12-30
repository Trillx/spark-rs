import {
  ALargeSmall,
  Baseline,
  Bold,
  Check,
  Heading,
  Highlighter,
  IndentDecrease,
  IndentIncrease,
  Italic,
  Link,
  List,
  ListOrdered,
  RemoveFormatting,
  Strikethrough,
  TextQuote,
  Type,
  Underline,
  type LucideIcon,
} from "lucide-react";
import {
  forwardRef,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { mentionAt } from "../lib/addresses";
import { pastedPictures } from "../lib/editorFrame";
import { FRAME_SANDBOX } from "../lib/frameSandbox";
import {
  COLORS,
  DEFAULT_FONT_SIZE,
  FONT_FAMILIES,
  FONT_SIZES,
  bodyText,
  escapeHtml,
  fitImage,
  htmlText,
  linkUrl,
  loadRecentFonts,
  noteFont,
  textOffset,
  type ImageSize,
} from "../lib/richText";
import { IS_MAC } from "../lib/shortcuts";
import { undoDarkMode } from "../lib/signatures";
import { TERMINAL_FONT, TERMINAL_FONT_FACE, contrast, useTerminalPrefs } from "../lib/terminal";
import { useDarkTheme, useTerminalTheme } from "../lib/theme";
import { tipAttrs, type Tip } from "../lib/tooltip";
import { installAutocorrect } from "../lib/typing";
import { undoOnKey } from "../lib/undoKeys";
import { forwardWheelZoom } from "../lib/wheelZoom";
import { AiEditPanel, type AiEdit } from "./AiMenu";
import AiMark from "./AiMark";

// The body is HTML anyone may have pasted from anywhere, so like a
// signature it's edited in a sandboxed frame (`FRAME_SANDBOX`) under its own
// CSP, which allows no scripts. `allow-same-origin` lets this side size it,
// read what's typed and run the editing commands; with scripts off, the
// content can't use it. It takes the app's colors, and unlike a signature's,
// its own colors aren't adapted: what's typed has none, so the recipient
// reads it in theirs.

/** Shortcuts the editor keeps; other ones with Ctrl/Cmd, and Esc, go to the app. */
const EDITING_KEYS = new Set(["a", "b", "c", "i", "u", "v", "x", "y", "z"]);
/** How a quote looks wherever it's read: the same as a reply's quoted original. */
const QUOTE_STYLE = "margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex";
const MOD = IS_MAC ? "⌘" : "Ctrl+";
const SHIFT_MOD = IS_MAC ? "⇧⌘" : "Ctrl+Shift+";

/** Pictures put in the body, as they came, for going back to Actual Size. */
const originals = new Map<string, string>();

/** The @mention being typed, and where its "@" is on screen. */
export interface MentionQuery {
  query: string;
  rect: DOMRect;
}

export interface RichEditorHandle {
  focus: (at?: "start" | "end") => void;
  /** The selection as offsets in the body's text (see `bodyText`); null with nothing selected. */
  selection: () => [number, number] | null;
  /** Replaces the @mention being typed with `name`, linked to `address`, in one undo step. */
  completeMention: (name: string, address: string) => void;
  /** How many links to `address` the body has. */
  mentions: (address: string) => number;
  /** Puts pictures (data URLs) in at the caret, or where `at` (window px) is. */
  insertImages: (urls: string[], at?: { x: number; y: number }) => Promise<void>;
  /** Sizes the body's pictures again. */
  resizeImages: (size: ImageSize) => Promise<void>;
  /** Whether a window point (px) is over the body. */
  covers: (x: number, y: number) => boolean;
  /** Puts HTML in at the caret, or at the end with none there (a template, a placeholder). */
  insertHtml: (html: string) => void;
}

type Block = "div" | "h1" | "h2";
type Panel = "ai" | "link" | "color" | "highlight" | "heading" | "font" | "size";

interface Bar {
  /** The selection's middle, and its top and bottom, in window px. */
  x: number;
  top: number;
  bottom: number;
  active: ReadonlySet<string>;
  block: string;
  /** The link the selection is in, if any. */
  href: string | null;
  /** There's text selected, not just a caret (a link's bar) or a picture. */
  text: boolean;
}

/**
 * The composer's body: rich text in a sandboxed frame that grows with it,
 * with Spark's formatting bar over a selection and its shortcuts. A new
 * `html` that isn't what was typed replaces what's there.
 */
const RichEditor = forwardRef<
  RichEditorHandle,
  {
    html: string;
    /** The HTML as it changes ("" when emptied), its text, and the input's type (historyUndo…). */
    onChange: (html: string, text: string, inputType: string) => void;
    placeholder?: string;
    readOnly?: boolean;
    autocorrect?: boolean;
    /** Smallest height, in px. */
    minHeight?: number;
    /** Where the caret goes once it's loaded, if anywhere. */
    autoFocus?: "start" | "end";
    /** The area the editor scrolls in, kept on the caret. */
    scroller?: RefObject<HTMLElement | null>;
    /** How big new pictures go in. */
    imageSize: ImageSize;
    onMention?: (mention: MentionQuery | null) => void;
    /** Keys, first: true takes the key (the mention list's arrows and Enter). */
    onKey?: (e: KeyboardEvent) => boolean;
    onError?: (text: string) => void;
    /** +AI on the bar: changes the selected text, given as offsets in the body's text. */
    onAi?: (edit: AiEdit, range: [number, number]) => void;
  }
>(function RichEditor(
  {
    html,
    onChange,
    placeholder = "",
    readOnly = false,
    autocorrect = false,
    minHeight = 0,
    autoFocus,
    scroller,
    imageSize,
    onMention,
    onKey,
    onError,
    onAi,
  },
  handle,
) {
  const frameRef = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(0);
  const dark = useDarkTheme();
  const terminal = useTerminalTheme();
  const { accent } = useTerminalPrefs();
  /** What the editor holds: the HTML it was given, then what's typed. */
  const held = useRef<string | null>(null);
  const latest = useRef({ html, onChange, onMention, onKey, onError, onAi, readOnly, imageSize, scroller, placeholder });
  latest.current = { html, onChange, onMention, onKey, onError, onAi, readOnly, imageSize, scroller, placeholder };
  const [wired, setWired] = useState<HTMLElement | null>(null);
  const mention = useRef<{ node: Text; start: number; caret: number } | null>(null);
  const [bar, setBar] = useState<Bar | null>(null);
  const [panel, setPanel] = useState<Panel | null>(null);
  const panelRef = useRef<Panel | null>(null);
  panelRef.current = panel;
  /** The selection while a panel has focus, to format once it's chosen. */
  const saved = useRef<Range | null>(null);
  const plainPaste = useRef(false);
  /** The picture under the pointer, which the resize handles are on. */
  const hovered = useRef<HTMLImageElement | null>(null);
  const resizing = useRef(false);

  const root = () => frameRef.current?.contentDocument?.getElementById("body") ?? null;
  const doc = () => frameRef.current?.contentDocument ?? null;

  function selectionIn(r: HTMLElement) {
    const sel = r.ownerDocument.getSelection();
    if (!sel?.rangeCount) return null;
    const range = sel.getRangeAt(0);
    return r.contains(range.commonAncestorContainer) ? { sel, range } : null;
  }

  /** Placeholders are chips: typed over or deleted whole, never typed into. */
  function arm(r: HTMLElement) {
    for (const chip of r.querySelectorAll<HTMLElement>("span[data-placeholder]")) chip.contentEditable = "false";
  }

  /** The caret in the body: where it was, else at the end. */
  function caretIn(r: HTMLElement) {
    const d = r.ownerDocument;
    d.defaultView?.focus();
    if (selectionIn(r)) return;
    const end = d.createRange();
    end.selectNodeContents(r);
    end.collapse(false);
    d.getSelection()?.removeAllRanges();
    d.getSelection()?.addRange(end);
  }

  function empty(r: HTMLElement) {
    return !r.textContent?.trim() && !r.querySelector("img, li, hr, table");
  }

  function emit(inputType = "") {
    const r = root();
    if (!r) return;
    const blank = empty(r);
    r.toggleAttribute("data-empty", blank);
    // An emptied editor keeps a stray <br>; it's empty.
    const next = blank ? "" : r.innerHTML;
    held.current = next;
    latest.current.onChange(next, blank ? "" : bodyText(r), inputType);
  }

  /** The @mention just before the caret, if one's being typed. */
  function trackMention() {
    const r = root();
    const found = r && !latest.current.readOnly ? selectionIn(r) : null;
    const node = found?.sel.isCollapsed ? found.sel.focusNode : null;
    const m =
      r && node instanceof r.ownerDocument.defaultView!.Text && !node.parentElement?.closest("a")
        ? mentionAt(node.data, found!.sel.focusOffset)
        : null;
    if (!r || !m || !node) {
      mention.current = null;
      latest.current.onMention?.(null);
      return;
    }
    mention.current = { node: node as Text, start: m.start, caret: found!.sel.focusOffset };
    const at = r.ownerDocument.createRange();
    at.setStart(node, m.start);
    at.setEnd(node, m.start + 1);
    latest.current.onMention?.({ query: m.query, rect: toWindow(at.getBoundingClientRect()) });
  }

  /** The element a range starts in. */
  function startElement(range: Range) {
    const start = range.startContainer;
    return start.nodeType === 1 ? (start as Element) : start.parentElement;
  }

  /** Where a range is on screen; a caret on an empty line has no box, so its line's. */
  function rectOf(range: Range) {
    const rect = range.getBoundingClientRect();
    return toWindow(rect.height ? rect : (startElement(range)?.getBoundingClientRect() ?? rect));
  }

  function toWindow(rect: DOMRect) {
    const frame = frameRef.current!.getBoundingClientRect();
    return new DOMRect(frame.left + rect.left, frame.top + rect.top, rect.width, rect.height);
  }

  /** The formatting bar over a selection, with what's on in it. */
  function trackBar() {
    if (panelRef.current) return;
    const r = root();
    const found = r && !latest.current.readOnly && r.ownerDocument.hasFocus() ? selectionIn(r) : null;
    if (!found || found.sel.isCollapsed) return setBar(null);
    showBar(found.range);
  }

  function showBar(range: Range) {
    const d = range.startContainer.ownerDocument!;
    const rect = rectOf(range);
    const active = new Set(
      ["bold", "italic", "underline", "strikeThrough", "insertUnorderedList", "insertOrderedList"].filter((c) =>
        d.queryCommandState(c),
      ),
    );
    const element = startElement(range);
    if (element?.closest("blockquote")) active.add("quote");
    setBar({
      x: rect.left + rect.width / 2,
      top: rect.top,
      bottom: rect.bottom,
      active,
      block: d.queryCommandValue("formatBlock").toLowerCase(),
      href: element?.closest("a")?.getAttribute("href") ?? null,
      text: !range.collapsed && !!range.toString().trim(),
    });
  }

  /** Keeps the caret in view as the frame grows inside the composer's scrolling area. */
  function followCaret() {
    const r = root();
    const area = latest.current.scroller?.current;
    const found = r && area ? selectionIn(r) : null;
    if (!found || !found.sel.isCollapsed) return;
    const caret = rectOf(found.range);
    if (!caret.height) return;
    const box = area!.getBoundingClientRect();
    if (caret.bottom > box.bottom - 8) area!.scrollTop += caret.bottom - box.bottom + 8;
    else if (caret.top < box.top + 8) area!.scrollTop -= box.top + 8 - caret.top;
  }

  /** Runs an editing command on the selection (or the one saved while a panel was open). */
  function run(command: string, value?: string) {
    const r = root();
    const d = doc();
    if (!r || !d) return;
    d.defaultView?.focus();
    if (saved.current) {
      const sel = d.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(saved.current);
      saved.current = null;
    }
    d.execCommand("styleWithCSS", false, "true");
    d.execCommand(command, false, value);
    emit();
    trackBar();
  }

  /** Takes a style off what's selected: a color, a font. */
  function clearStyle(property: string, attribute: string) {
    const r = root();
    const range = saved.current ?? (r && selectionIn(r)?.range);
    if (!r || !range) return;
    for (const el of r.querySelectorAll<HTMLElement>("[style], font")) {
      if (!range.intersectsNode(el)) continue;
      el.style.removeProperty(property);
      if (!el.getAttribute("style")?.trim()) el.removeAttribute("style");
      if (el.tagName === "FONT" && attribute) el.removeAttribute(attribute);
    }
    emit();
    restore();
  }

  /** The frame back in focus, with the selection a panel saved. */
  function restore() {
    const d = doc();
    const range = saved.current;
    saved.current = null;
    if (!d || !range) return;
    d.defaultView?.focus();
    d.getSelection()?.removeAllRanges();
    d.getSelection()?.addRange(range);
  }

  function fontSize(px: number) {
    const r = root();
    if (!r) return;
    // The browser sizes in seven steps; the largest one stands in for the size.
    run("fontSize", "7");
    for (const el of r.querySelectorAll<HTMLElement>('[style*="xxx-large"], font[size="7"]')) {
      el.removeAttribute("size");
      el.style.fontSize = `${px}px`;
    }
    emit();
    setRecent((recent) => noteFont(recent, { size: px }));
  }

  function toggleQuote() {
    const r = root();
    const range = saved.current ?? (r && selectionIn(r)?.range);
    if (!r || !range) return;
    const quote = startElement(range)?.closest("blockquote");
    if (quote && r.contains(quote)) {
      run("outdent");
      return;
    }
    run("formatBlock", "<blockquote>");
    for (const q of r.querySelectorAll("blockquote:not([style])")) q.setAttribute("style", QUOTE_STYLE);
    emit();
  }

  function setBlock(block: Block) {
    run("formatBlock", `<${block}>`);
  }

  function toggleBlock(block: Block) {
    setBlock(doc()?.queryCommandValue("formatBlock").toLowerCase() === block ? "div" : block);
  }

  function openPanel(next: Panel) {
    const r = root();
    const found = r && selectionIn(r);
    if (!found) return;
    saved.current = found.range.cloneRange();
    // A link can go in at the caret: the bar comes up there for it.
    showBar(found.range);
    panelRef.current = next;
    setPanel(next);
  }

  /** Closes the open panel; `back` returns to the text as it was selected. */
  function closePanel(back = false) {
    panelRef.current = null;
    setPanel(null);
    if (back) restore();
    saved.current = null;
    trackBar();
  }

  /** Links the selection, or with none, puts the link in as its own text; a link it's in changes. */
  function link(typed: string) {
    const url = linkUrl(typed);
    const r = root();
    const range = saved.current;
    if (!url || !r || !range) {
      if (typed.trim() && !url) latest.current.onError?.("That isn't a web, email or phone link.");
      closePanel(true);
      return;
    }
    panelRef.current = null;
    setPanel(null);
    const existing = startElement(range)?.closest("a");
    if (existing && r.contains(existing)) {
      existing.setAttribute("href", url);
      emit();
      restore();
    } else if (range.collapsed) {
      run("insertHTML", `<a href="${escapeHtml(url)}">${escapeHtml(url)}</a>`);
    } else {
      run("createLink", url);
    }
  }

  /** Hands the text selected when +AI was opened to AI, which then has the body. */
  function aiEdit(edit: AiEdit) {
    const r = root();
    const range = saved.current;
    closePanel();
    if (!r || !range || range.collapsed || !range.toString().trim()) return;
    const start = textOffset(r, range.startContainer, range.startOffset);
    const end = textOffset(r, range.endContainer, range.endOffset);
    if (end > start) latest.current.onAi?.(edit, [start, end]);
  }

  function unlink() {
    const r = root();
    const existing = saved.current && startElement(saved.current)?.closest("a");
    if (r && existing && r.contains(existing)) {
      const whole = r.ownerDocument.createRange();
      whole.selectNodeContents(existing);
      saved.current = whole;
    }
    panelRef.current = null;
    setPanel(null);
    run("unlink");
  }

  const [recent, setRecent] = useState(loadRecentFonts);

  /** A picture as it goes in: as it came, or no bigger than the size chosen. */
  async function sized(original: string, size: ImageSize) {
    const img = await loadImage(original);
    const fit = fitImage(original, img.naturalWidth, img.naturalHeight, size);
    if (!fit.width || !fit.redraw) return { url: original, width: fit.width };
    const canvas = document.createElement("canvas");
    canvas.width = fit.width;
    canvas.height = Math.max(1, Math.round(img.naturalHeight * (fit.width / img.naturalWidth)));
    canvas.getContext("2d")!.drawImage(img, 0, 0, canvas.width, canvas.height);
    // Screenshots and logos stay sharp as PNG; photos are smaller as JPEG.
    const png = /^data:image\/png/i.test(original);
    return { url: canvas.toDataURL(png ? "image/png" : "image/jpeg", 0.9), width: canvas.width };
  }

  async function insertImages(urls: string[], at?: { x: number; y: number }) {
    const r = root();
    const d = doc();
    if (!r || !d) return;
    const pictures = await Promise.all(
      urls.map(async (url) => {
        const key = crypto.randomUUID();
        originals.set(key, url);
        const fitted = await sized(url, latest.current.imageSize);
        const width = fitted.width ? ` width="${fitted.width}"` : "";
        return `<img src="${escapeHtml(fitted.url)}" data-original="${key}"${width}>`;
      }),
    );
    d.defaultView?.focus();
    const frame = frameRef.current!.getBoundingClientRect();
    const dropped = at && d.caretRangeFromPoint(at.x - frame.left, at.y - frame.top);
    if (dropped && r.contains(dropped.startContainer)) {
      d.getSelection()?.removeAllRanges();
      d.getSelection()?.addRange(dropped);
    } else {
      caretIn(r);
    }
    run("insertHTML", pictures.join(""));
  }

  async function resizeImages(size: ImageSize) {
    const r = root();
    if (!r) return;
    for (const img of r.querySelectorAll("img")) {
      const original = originals.get(img.dataset.original ?? "") ?? img.getAttribute("src") ?? "";
      if (!original.startsWith("data:image/")) continue;
      try {
        const fitted = await sized(original, size);
        img.setAttribute("src", fitted.url);
        if (fitted.width) img.setAttribute("width", String(fitted.width));
        else img.removeAttribute("width");
        img.removeAttribute("height");
      } catch {
        // One that doesn't load stays as it is.
      }
    }
    emit();
  }

  /** Spark's handles on a picture's left and right edges, or none. */
  function placeHandles(img: HTMLImageElement | null) {
    const d = doc();
    const box = d?.getElementById("handles");
    if (!d || !box) return;
    hovered.current = img;
    box.toggleAttribute("data-on", !!img);
    if (!img) return;
    const rect = img.getBoundingClientRect();
    const view = d.defaultView!;
    Object.assign(box.style, {
      left: `${rect.left + view.scrollX}px`,
      top: `${rect.top + view.scrollY}px`,
      width: `${rect.width}px`,
      height: `${rect.height}px`,
    });
  }

  /** Drags a handle: the picture keeps its shape, from 50px wide to as wide as its line. */
  function startResize(e: PointerEvent, side: 1 | -1) {
    const img = hovered.current;
    const handle = e.target as HTMLElement;
    if (!img || latest.current.readOnly) return;
    const html = img.ownerDocument.documentElement;
    const from = e.clientX;
    const start = img.getBoundingClientRect().width;
    resizing.current = true;
    html.toggleAttribute("data-resizing", true);
    handle.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      const wanted = Math.max(50, Math.round(start + side * (ev.clientX - from)));
      img.setAttribute("width", String(wanted));
      img.removeAttribute("height");
      img.style.removeProperty("width");
      img.style.removeProperty("height");
      if (!img.getAttribute("style")?.trim()) img.removeAttribute("style");
      // No wider than it shows: its line may be narrower.
      const shown = Math.round(img.getBoundingClientRect().width);
      if (shown < wanted) img.setAttribute("width", String(shown));
      placeHandles(img);
    };
    const end = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", end);
      handle.removeEventListener("pointercancel", end);
      resizing.current = false;
      html.removeAttribute("data-resizing");
      // Bigger than an Image Size made it: the picture as it came, so it stays sharp.
      const original = originals.get(img.dataset.original ?? "");
      if (original && img.getAttribute("src") !== original && img.getBoundingClientRect().width > img.naturalWidth) {
        img.setAttribute("src", original);
      }
      emit();
      placeHandles(img);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", end);
    handle.addEventListener("pointercancel", end);
  }

  useImperativeHandle(handle, () => ({
    focus(at = "end") {
      const r = root();
      const d = doc();
      if (!r || !d) return;
      d.defaultView?.focus();
      r.focus();
      const range = d.createRange();
      range.selectNodeContents(r);
      range.collapse(at === "start");
      d.getSelection()?.removeAllRanges();
      d.getSelection()?.addRange(range);
    },
    selection() {
      const r = root();
      const found = r && selectionIn(r);
      if (!found || found.sel.isCollapsed || !found.range.toString().trim()) return null;
      const start = textOffset(r!, found.range.startContainer, found.range.startOffset);
      const end = textOffset(r!, found.range.endContainer, found.range.endOffset);
      return end > start ? [start, end] : null;
    },
    completeMention(name, address) {
      const m = mention.current;
      const d = doc();
      if (!m || !d || !m.node.isConnected) return;
      const data = m.node.data;
      const end = m.caret + (/^[\p{L}\p{N}._-]*/u.exec(data.slice(m.caret))?.[0].length ?? 0);
      const gap = /^[\s\p{P}]/u.test(data.slice(end)) ? "" : "&nbsp;";
      const range = d.createRange();
      range.setStart(m.node, m.start);
      range.setEnd(m.node, end);
      d.defaultView?.focus();
      d.getSelection()?.removeAllRanges();
      d.getSelection()?.addRange(range);
      mention.current = null;
      latest.current.onMention?.(null);
      run("insertHTML", `<a href="mailto:${escapeHtml(address)}">${escapeHtml(name)}</a>${gap}`);
    },
    mentions(address) {
      const wanted = `mailto:${address}`.toLowerCase();
      return [...(root()?.querySelectorAll("a[href]") ?? [])].filter(
        (a) => a.getAttribute("href")!.toLowerCase() === wanted,
      ).length;
    },
    insertImages,
    resizeImages,
    covers(x, y) {
      const rect = frameRef.current?.getBoundingClientRect();
      return !!rect && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
    },
    insertHtml(html) {
      const r = root();
      if (!r || latest.current.readOnly) return;
      r.focus();
      caretIn(r);
      run("insertHTML", html);
      arm(r);
      // Ending on a placeholder leaves the caret in it, where nothing can be typed: it goes after.
      const sel = r.ownerDocument.getSelection();
      const anchor = sel?.anchorNode;
      const chip = (anchor?.nodeType === 1 ? (anchor as Element) : anchor?.parentElement)?.closest("[contenteditable='false']");
      if (sel && chip && r.contains(chip)) {
        const after = r.ownerDocument.createRange();
        after.setStartAfter(chip);
        after.collapse(true);
        sel.removeAllRanges();
        sel.addRange(after);
      }
      emit();
    },
  }));

  const shortcuts: Record<string, () => void> = {
    "shift+KeyX": () => run("strikeThrough"),
    "shift+Digit8": () => run("insertUnorderedList"),
    "shift+Digit7": () => run("insertOrderedList"),
    "shift+Digit9": toggleQuote,
    "shift+Comma": () => toggleBlock("h1"),
    "shift+Period": () => toggleBlock("h2"),
    "shift+KeyK": () => openPanel("link"),
    Backslash: () => run("removeFormat"),
    "shift+BracketLeft": () => run("outdent"),
    "shift+BracketRight": () => run("indent"),
  };
  const commands = useRef(shortcuts);
  commands.current = shortcuts;

  // The theme's colors, as the frame can't read the app's.
  useEffect(() => {
    const d = wired?.ownerDocument;
    const style = d?.getElementById("theme");
    if (!style || !frameRef.current) return;
    const color = getComputedStyle(frameRef.current).color;
    style.textContent =
      `:root { color-scheme: ${dark ? "dark" : "light"}; } body { color: ${color}; }` +
      ` a { color: ${dark ? "#4da3ff" : "#0062cc"}; }` +
      // Only how it shows here: what's sent keeps the fonts it has.
      (terminal
        ? TERMINAL_FONT_FACE +
          ` body { font-family: ${TERMINAL_FONT}; font-variant-ligatures: none; caret-color: ${accent}; }` +
          ` a { color: ${accent}; } ::selection { background: ${accent}; color: ${contrast(accent)}; }`
        : "");
  }, [wired, dark, terminal, accent]);

  useEffect(() => {
    const r = wired;
    if (!r) return;
    if (html !== held.current) {
      held.current = html;
      r.innerHTML = html;
      arm(r);
      r.toggleAttribute("data-empty", empty(r));
      placeHandles(null);
    }
  }, [wired, html]);

  useEffect(() => {
    if (!wired) return;
    wired.contentEditable = readOnly ? "false" : "true";
    if (readOnly) {
      setBar(null);
      placeHandles(null);
    }
  }, [wired, readOnly]);

  useEffect(() => {
    if (wired && autocorrect && !readOnly) return installAutocorrect(wired);
  }, [wired, autocorrect, readOnly]);

  useEffect(() => {
    wired?.setAttribute("data-placeholder", placeholder);
  }, [wired, placeholder]);

  useEffect(() => {
    const frameEl = frameRef.current;
    if (!frameEl) return;
    let done: Document | null = null;
    let unwire = () => {};
    let raf = 0;
    let polls = 0;

    // As soon as the srcdoc has a body: `load` waits for every image.
    function wire() {
      const d = frameEl!.contentDocument;
      const r = d?.getElementById("body");
      if (!d || d === done || d.URL !== "about:srcdoc" || !r) return;
      unwire();
      done = d;
      const host = frameEl!;
      const view = d.defaultView!;
      held.current = latest.current.html;
      r.innerHTML = latest.current.html;
      arm(r);
      r.toggleAttribute("data-empty", empty(r));
      r.setAttribute("data-placeholder", latest.current.placeholder);
      const measure = () => setHeight(Math.ceil(r.getBoundingClientRect().height));
      const observer = new ResizeObserver(measure);
      observer.observe(r);
      measure();

      const onKey = (e: KeyboardEvent) => {
        if (e.key === "Escape" && panelRef.current) {
          e.preventDefault();
          closePanel(true);
          return;
        }
        if (latest.current.onKey?.(e)) {
          e.preventDefault();
          e.stopPropagation();
          return;
        }
        const mod = IS_MAC ? e.metaKey : e.ctrlKey;
        const key = e.key.toLowerCase();
        const command = mod && !e.altKey && commands.current[`${e.shiftKey ? "shift+" : ""}${e.code}`];
        if (command) {
          e.preventDefault();
          command();
          return;
        }
        if (mod && e.shiftKey && key === "v") {
          // The paste comes during this key's default action.
          plainPaste.current = true;
          setTimeout(() => (plainPaste.current = false));
          return;
        }
        if (undoOnKey(e)) return;
        // Undo and redo stay; the composer's own shortcuts (Send, Cc, Bcc, Attach…) go to it.
        const kept = e.shiftKey ? key === "z" : EDITING_KEYS.has(key);
        if (e.key !== "Escape" && !(mod && !kept)) return;
        const forwarded = new KeyboardEvent("keydown", {
          key: e.key,
          code: e.code,
          ctrlKey: e.ctrlKey,
          metaKey: e.metaKey,
          altKey: e.altKey,
          shiftKey: e.shiftKey,
          bubbles: true,
          cancelable: true,
        });
        if (!host.dispatchEvent(forwarded)) e.preventDefault();
      };
      // Ctrl+wheel over the draft zooms the app, as it does everywhere else.
      const onWheel = forwardWheelZoom(host);
      const onInput = (e: Event) => {
        const type = (e as InputEvent).inputType ?? "";
        // What's pasted may be from Outlook in dark mode.
        if (type.startsWith("insertFrom")) undoDarkMode(r);
        emit(type);
        trackMention();
        trackBar();
        followCaret();
        // What's typed may move the picture the handles are on, or delete it.
        placeHandles(hovered.current?.isConnected ? hovered.current : null);
      };
      const onSelection = () => {
        trackMention();
        trackBar();
        followCaret();
      };
      const onPaste = (e: ClipboardEvent) => {
        const plain = plainPaste.current;
        plainPaste.current = false;
        const data = e.clipboardData;
        if (!data) return;
        const pasted = plain ? null : pastedPictures(data, view);
        if (pasted) {
          e.preventDefault();
          pasted.files
            .then((files) => Promise.all(files.map(fileUrl)))
            .then((urls) => (urls.length ? insertImages(urls) : pasted.html ? run("insertHTML", pasted.html) : undefined))
            .catch((error: Error) => latest.current.onError?.(error.message));
          return;
        }
        // Paste and Match Style: the text alone, in the body's own style.
        if (plain) {
          e.preventDefault();
          // The web view on Linux leaves the text out when there's a picture of it too.
          d.execCommand("insertText", false, data.getData("text/plain") || htmlText(data.getData("text/html")));
        }
      };
      // Below the text is still the body's; and a link would open in the frame.
      const onPointerDown = (e: MouseEvent) => {
        host.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
        // A resize handle leaves the caret where it is.
        if ((e.target as Element).closest?.("#handles")) e.preventDefault();
        else if (e.target === d.documentElement || e.target === d.body) {
          e.preventDefault();
          view.focus();
          r.focus();
          const end = d.createRange();
          end.selectNodeContents(r);
          end.collapse(false);
          d.getSelection()?.removeAllRanges();
          d.getSelection()?.addRange(end);
        }
      };
      const onClick = (e: MouseEvent) => {
        const target = e.target as Element | null;
        if (target?.closest?.("a[href]")) e.preventDefault();
        // A placeholder is filled by typing over it.
        const chip = target?.closest?.("span[data-placeholder]");
        if (chip && r.contains(chip) && !latest.current.readOnly) {
          const range = d.createRange();
          range.selectNode(chip);
          d.getSelection()?.removeAllRanges();
          d.getSelection()?.addRange(range);
        }
      };
      const onBlur = () => {
        if (!panelRef.current) setBar(null);
        mention.current = null;
        latest.current.onMention?.(null);
      };
      const onScroll = () => trackBar();
      // Handles come up on the picture under the pointer, as Spark's do.
      const onHover = (e: MouseEvent) => {
        const target = e.target as Element;
        if (resizing.current || target.closest?.("#handles")) return;
        const img = target.closest?.("img");
        placeHandles(img && r.contains(img) && !latest.current.readOnly ? (img as HTMLImageElement) : null);
      };
      const onLeave = () => {
        if (!resizing.current) placeHandles(null);
      };
      const onHandle = (e: PointerEvent) => {
        const handle = (e.target as Element).closest?.("#handles span");
        if (handle && e.button === 0) startResize(e, handle.classList.contains("left") ? -1 : 1);
      };
      d.addEventListener("keydown", onKey);
      d.addEventListener("wheel", onWheel, { passive: false });
      d.addEventListener("input", onInput);
      d.addEventListener("selectionchange", onSelection);
      d.addEventListener("paste", onPaste);
      d.addEventListener("mousedown", onPointerDown);
      d.addEventListener("click", onClick);
      d.addEventListener("mousemove", onHover);
      d.addEventListener("pointerdown", onHandle);
      d.documentElement.addEventListener("mouseleave", onLeave);
      r.addEventListener("blur", onBlur);
      window.addEventListener("scroll", onScroll, true);
      unwire = () => {
        observer.disconnect();
        d.removeEventListener("keydown", onKey);
        d.removeEventListener("wheel", onWheel);
        d.removeEventListener("input", onInput);
        d.removeEventListener("selectionchange", onSelection);
        d.removeEventListener("paste", onPaste);
        d.removeEventListener("mousedown", onPointerDown);
        d.removeEventListener("click", onClick);
        d.removeEventListener("mousemove", onHover);
        d.removeEventListener("pointerdown", onHandle);
        d.documentElement.removeEventListener("mouseleave", onLeave);
        r.removeEventListener("blur", onBlur);
        window.removeEventListener("scroll", onScroll, true);
      };
      r.contentEditable = latest.current.readOnly ? "false" : "true";
      setWired(r);
      if (autoFocus) {
        view.focus();
        r.focus();
        const range = d.createRange();
        range.selectNodeContents(r);
        range.collapse(autoFocus === "start");
        d.getSelection()?.removeAllRanges();
        d.getSelection()?.addRange(range);
      }
    }
    const poll = () => {
      wire();
      if (!done && ++polls < 600) raf = requestAnimationFrame(poll);
    };
    poll();
    frameEl.addEventListener("load", wire);
    return () => {
      cancelAnimationFrame(raf);
      frameEl.removeEventListener("load", wire);
      unwire();
    };
  }, []);

  // Panels close on a click outside them.
  useEffect(() => {
    if (!panel) return;
    const onPointer = (e: PointerEvent) => {
      if (!(e.target as Element | null)?.closest?.("[data-format-bar]")) closePanel();
    };
    // Esc in the panel's own field closes it, back to the text.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !(e.target as Element | null)?.closest?.("[data-format-bar]")) return;
      e.preventDefault();
      e.stopPropagation();
      closePanel(true);
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointer);
    return () => {
      window.removeEventListener("pointerdown", onPointer);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [panel]);

  return (
    <>
      <iframe
        ref={frameRef}
        title="Message"
        sandbox={FRAME_SANDBOX}
        referrerPolicy="no-referrer"
        srcDoc={SRC_DOC}
        className="block w-full border-0"
        style={{ height: Math.max(height, minHeight) }}
      />
      {bar && (
        <FormatBar
          bar={bar}
          panel={panel}
          recent={recent}
          onPanel={(p) => (p === panel ? closePanel(true) : openPanel(p))}
          onClose={() => closePanel(true)}
          run={run}
          clearStyle={clearStyle}
          toggleQuote={toggleQuote}
          setBlock={setBlock}
          fontFamily={(family) => {
            run("fontName", family);
            setRecent((r) => noteFont(r, { family }));
            closePanel();
          }}
          fontSize={(px) => {
            fontSize(px);
            closePanel();
          }}
          link={link}
          unlink={unlink}
          aiEdit={onAi && aiEdit}
        />
      )}
    </>
  );
});

export default RichEditor;

const SRC_DOC =
  "<!doctype html><html><head>" +
  `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: cid: https: http:; style-src 'unsafe-inline'; font-src data:">` +
  `<meta name="referrer" content="no-referrer"><style>
html, body { margin: 0; background: transparent; }
body { font: 14px/1.57 -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, Roboto, sans-serif; overflow-wrap: break-word; }
#body { position: relative; padding: 12px 16px 8px; min-height: 1.57em; outline: none; }
#body[data-empty]::before { content: attr(data-placeholder); position: absolute; opacity: .6; pointer-events: none; }
img { max-width: 100%; height: auto; }
p { margin: 0; }
ul, ol { margin: 0; padding-left: 25px; }
h1 { font-size: 1.6em; line-height: 1.3; margin: 0; }
h2 { font-size: 1.25em; line-height: 1.35; margin: 0; }
span[data-placeholder] { background: rgba(255, 184, 0, .28); border-radius: 4px; padding: 0 3px; cursor: pointer; }
#handles { display: none; position: absolute; pointer-events: none; user-select: none; }
#handles[data-on] { display: block; }
#handles span { position: absolute; top: 50%; width: 6px; height: 60px; max-height: 40%; transform: translateY(-50%); box-sizing: border-box; border: 1px solid #fff; border-radius: 20px; background: rgba(0, 0, 0, .45); cursor: ew-resize; pointer-events: auto; }
#handles span::before { content: ""; position: absolute; inset: -6px -8px; }
#handles .left { left: 8px; }
#handles .right { right: 8px; }
html[data-resizing], html[data-resizing] * { cursor: ew-resize !important; user-select: none; }
</style><style id="theme"></style></head><body><div id="body" spellcheck="true"></div>` +
  `<div id="handles"><span class="left"></span><span class="right"></span></div></body></html>`;

function loadImage(url: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Couldn't read the picture."));
    img.src = url;
  });
}

function fileUrl(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(new Error("Couldn't read the picture."));
    reader.readAsDataURL(file);
  });
}

/** Spark's bar over a selection: Bold through Clear Formatting, in its order. */
function FormatBar({
  bar,
  panel,
  recent,
  onPanel,
  onClose,
  run,
  clearStyle,
  toggleQuote,
  setBlock,
  fontFamily,
  fontSize,
  link,
  unlink,
  aiEdit,
}: {
  bar: Bar;
  panel: Panel | null;
  recent: { families: string[]; size?: number };
  onPanel: (panel: Panel) => void;
  onClose: () => void;
  run: (command: string, value?: string) => void;
  clearStyle: (property: string, attribute: string) => void;
  toggleQuote: () => void;
  setBlock: (block: Block) => void;
  fontFamily: (family: string) => void;
  fontSize: (px: number) => void;
  link: (url: string) => void;
  unlink: () => void;
  /** Offers +AI over selected text; without it, no +AI. */
  aiEdit?: (edit: AiEdit) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [style, setStyle] = useState<{ left: number; top: number }>({ left: -9999, top: -9999 });

  // Over the selection, centered, kept in the window; under it when there's no room above.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    const left = Math.max(8, Math.min(bar.x - width / 2, window.innerWidth - width - 8));
    const top = bar.top - height - 8 >= 8 ? bar.top - height - 8 : bar.bottom + 8;
    setStyle({ left, top });
  }, [bar.x, bar.top, bar.bottom]);

  const button = (key: string, tip: Tip, Icon: LucideIcon, onClick: () => void, on = bar.active.has(key)) => (
    <button
      key={key}
      {...tipAttrs(tip)}
      aria-label={typeof tip === "string" ? tip : tip.label}
      aria-pressed={on}
      // The frame keeps its selection: the button doesn't take focus.
      onMouseDown={(e) => e.preventDefault()}
      onClick={onClick}
      className={`grid size-7 shrink-0 place-items-center rounded-md ${
        on ? "bg-primary/10 text-primary" : "text-text-2 hover:bg-base-content/10 hover:text-base-content"
      }`}
    >
      <Icon size={15} />
    </button>
  );

  return (
    <div
      ref={ref}
      data-format-bar
      role="toolbar"
      aria-label="Formatting"
      className="fixed z-[2010] flex items-center gap-px rounded-lg border border-hairline bg-popover p-1 shadow-popup"
      style={style}
    >
      {aiEdit && bar.text && (
        <>
          <Anchor open={panel === "ai"} panel={<AiEditPanel onRun={aiEdit} />}>
            <button
              {...tipAttrs("Edit with +AI")}
              aria-label="Edit with +AI"
              aria-haspopup="dialog"
              aria-expanded={panel === "ai"}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => onPanel("ai")}
              className={`flex h-7 shrink-0 items-center rounded-md px-1.5 ${
                panel === "ai" ? "bg-primary/10" : "hover:bg-base-content/10"
              }`}
            >
              <AiMark className="text-xs" />
            </button>
          </Anchor>
          <Divider />
        </>
      )}
      {button("bold", { label: "Bold", keys: `${MOD}B` }, Bold, () => run("bold"))}
      {button("italic", { label: "Italic", keys: `${MOD}I` }, Italic, () => run("italic"))}
      {button("underline", { label: "Underline", keys: `${MOD}U` }, Underline, () => run("underline"))}
      {button("strikeThrough", { label: "Strikethrough", keys: `${SHIFT_MOD}X` }, Strikethrough, () => run("strikeThrough"))}
      <Anchor open={panel === "link"} panel={<LinkPanel href={bar.href} onSave={link} onRemove={unlink} onCancel={onClose} />}>
        {button("link", { label: "Hyperlink", keys: `${SHIFT_MOD}K` }, Link, () => onPanel("link"), bar.href !== null || panel === "link")}
      </Anchor>
      <Anchor
        open={panel === "color"}
        panel={
          <Colors
            onPick={(color) => {
              if (color) run("foreColor", color);
              else clearStyle("color", "color");
              onClose();
            }}
          />
        }
      >
        {button("color", "Text color", Baseline, () => onPanel("color"), panel === "color")}
      </Anchor>
      <Anchor
        open={panel === "highlight"}
        panel={
          <Colors
            onPick={(color) => {
              if (color) run("hiliteColor", color);
              else clearStyle("background-color", "");
              onClose();
            }}
          />
        }
      >
        {button("highlight", "Highlight color", Highlighter, () => onPanel("highlight"), panel === "highlight")}
      </Anchor>
      <Divider />
      {button("insertUnorderedList", { label: "Bullet list", keys: `${SHIFT_MOD}8` }, List, () => run("insertUnorderedList"))}
      {button("insertOrderedList", { label: "Numbered list", keys: `${SHIFT_MOD}7` }, ListOrdered, () => run("insertOrderedList"))}
      {button("quote", { label: "Quote", keys: `${SHIFT_MOD}9` }, TextQuote, toggleQuote)}
      {button("outdent", { label: "Decrease indent", keys: `${SHIFT_MOD}[` }, IndentDecrease, () => run("outdent"), false)}
      {button("indent", { label: "Increase indent", keys: `${SHIFT_MOD}]` }, IndentIncrease, () => run("indent"), false)}
      <Divider />
      <Anchor
        open={panel === "heading"}
        panel={
          <Choices
            items={[
              { key: "div", label: "Paragraph" },
              { key: "h1", label: "Heading", keys: `${SHIFT_MOD},` },
              { key: "h2", label: "Subheading", keys: `${SHIFT_MOD}.` },
            ]}
            current={bar.block === "h1" || bar.block === "h2" ? bar.block : "div"}
            onPick={(block) => {
              setBlock(block as Block);
              onClose();
            }}
          />
        }
      >
        {button("heading", "Heading", Heading, () => onPanel("heading"), bar.block === "h1" || bar.block === "h2")}
      </Anchor>
      <Anchor
        open={panel === "font"}
        panel={
          <Choices
            items={[
              ...recent.families.map((f) => ({ key: `recent:${f}`, label: f, font: f })),
              ...FONT_FAMILIES.map((f) => ({ key: f, label: f, font: f, divided: recent.families.length > 0 && f === FONT_FAMILIES[0] })),
              { key: "", label: "Default font", divided: true },
            ]}
            onPick={(key) => {
              if (key) fontFamily(key.replace(/^recent:/, ""));
              else {
                clearStyle("font-family", "face");
                onClose();
              }
            }}
          />
        }
      >
        {button("font", "Font", Type, () => onPanel("font"), panel === "font")}
      </Anchor>
      <Anchor
        open={panel === "size"}
        panel={
          <Choices
            items={FONT_SIZES.map((px) => ({
              key: String(px),
              label: px === DEFAULT_FONT_SIZE ? `${px} (Default)` : String(px),
              detail: px === recent.size ? "Recent" : undefined,
            }))}
            onPick={(px) => fontSize(Number(px))}
          />
        }
      >
        {button("size", "Font size", ALargeSmall, () => onPanel("size"), panel === "size")}
      </Anchor>
      {button("removeFormat", { label: "Clear Formatting", keys: `${MOD}\\` }, RemoveFormatting, () => run("removeFormat"), false)}
    </div>
  );
}

function Divider() {
  return <span role="separator" className="mx-0.5 h-5 w-px shrink-0 bg-hairline" />;
}

/** A bar button with its panel under it, or over it where there's no room below, kept in the window. */
function Anchor({ open, panel, children }: { open: boolean; panel: ReactNode; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  // Every render: the bar settles where it goes after its panel is open.
  useLayoutEffect(() => {
    const box = ref.current;
    const anchor = box?.parentElement?.getBoundingClientRect();
    if (!box || !anchor) return;
    const { offsetWidth: width, offsetHeight: height } = box;
    const centered = anchor.left + anchor.width / 2 - width / 2;
    const left = Math.max(8, Math.min(centered, window.innerWidth - width - 8));
    const up = anchor.bottom + 8 + height > window.innerHeight - 8 && anchor.top - 8 - height >= 8;
    box.style.left = `${left - anchor.left}px`;
    box.style.top = up ? "" : `${anchor.height + 8}px`;
    box.style.bottom = up ? `${anchor.height + 8}px` : "";
  });
  return (
    <div className="relative">
      {children}
      {open && (
        <div ref={ref} className="absolute z-10">
          {panel}
        </div>
      )}
    </div>
  );
}

function Colors({ onPick }: { onPick: (color: string | null) => void }) {
  return (
    <div className="w-[172px] rounded-xl border border-hairline bg-popover p-2 shadow-popup">
      <button
        className="mb-2 flex w-full items-center gap-2 rounded-md px-1.5 py-1 text-left text-[13px] hover:bg-row-hover"
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => onPick(null)}
      >
        <span className="size-4 rounded-full border border-hairline bg-[linear-gradient(135deg,transparent_45%,#e64d4d_45%,#e64d4d_55%,transparent_55%)]" />
        Default color
      </button>
      <div className="grid grid-cols-5 gap-1.5">
        {COLORS.map((c) => (
          <button
            key={c.color}
            aria-label={c.label}
            data-tip={c.label}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => onPick(c.color)}
            className="size-6 rounded-full border border-base-content/15 hover:scale-110"
            style={{ backgroundColor: c.color }}
          />
        ))}
      </div>
    </div>
  );
}

function Choices({
  items,
  current,
  onPick,
}: {
  items: { key: string; label: string; keys?: string; detail?: string; font?: string; divided?: boolean }[];
  current?: string;
  onPick: (key: string) => void;
}) {
  return (
    <ul role="menu" className="max-h-64 w-48 overflow-y-auto rounded-xl border border-hairline bg-popover p-1 text-[13px] shadow-popup">
      {items.map((item) => (
        <li key={item.key} role="none" className={item.divided ? "mt-1 border-t border-hairline pt-1" : undefined}>
          <button
            role="menuitemradio"
            aria-checked={current === item.key}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => onPick(item.key)}
            className="flex w-full items-center gap-2 rounded-md px-2 py-1 text-left hover:bg-row-hover"
          >
            <Check size={13} className={current === item.key ? "" : "invisible"} />
            <span className="min-w-0 flex-1 truncate" style={item.font ? { fontFamily: item.font } : undefined}>
              {item.label}
            </span>
            {(item.keys ?? item.detail) && <span className="text-xs text-text-2">{item.keys ?? item.detail}</span>}
          </button>
        </li>
      ))}
    </ul>
  );
}

function LinkPanel({
  href,
  onSave,
  onRemove,
  onCancel,
}: {
  href: string | null;
  onSave: (url: string) => void;
  onRemove: () => void;
  onCancel: () => void;
}) {
  const [url, setUrl] = useState(href ?? "");
  return (
    <form
      className="flex w-80 items-center gap-1.5 rounded-xl border border-hairline bg-popover p-2 shadow-popup"
      onSubmit={(e) => {
        e.preventDefault();
        onSave(url);
      }}
    >
      <input
        autoFocus
        aria-label="Link"
        className="input input-sm min-w-0 flex-1"
        placeholder="Paste your link here"
        value={url}
        onChange={(e) => setUrl(e.target.value)}
      />
      {href !== null ? (
        <button type="button" className="btn btn-ghost btn-sm px-2" onClick={onRemove}>
          Remove
        </button>
      ) : (
        <button type="button" className="btn btn-ghost btn-sm px-2" onClick={onCancel}>
          Cancel
        </button>
      )}
      <button type="submit" className="btn btn-primary btn-sm px-3" disabled={!url.trim()}>
        Save
      </button>
    </form>
  );
}
