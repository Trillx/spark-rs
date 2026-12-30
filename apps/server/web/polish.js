// AI writing in the composer: an email from a few words, quick replies, and
// text made shorter, friendlier… Its choices take the place of the buttons in
// the bar over the keyboard, which stays up. The text comes in where it goes,
// at an even pace; until it's all there, the message is kept as it was.
import { say } from "./actions.js";
import { $, el, icon, lines, problem, server } from "./common.js";
import { sheet } from "./sheet.js";

/** Answers of a few sentences, as the desktop app has them. */
const QUICK = [
  ["Interested", "interested"],
  ["Not interested", "notInterested"],
  ["Thanks", "thanks"],
];

const EDITS = [
  ["Shorter", "shorten"],
  ["Friendlier", "friendly"],
  ["More formal", "formal"],
  ["Fix spelling", "proofread"],
  ["Longer", "expand"],
  ["Rephrase", "rephrase"],
];

/** What has come is all on the screen in about this long, but goes at this many characters a second at least. */
const BEHIND_S = 0.6;
const SLOWEST = 40;

const editor = $("editor");
const bar = $("polish");
const sparkle = $("formats").querySelector('[data-does="polish"]');

/** What the message is: { account, about, signed }, with `about` the email it answers or passes on. */
let context;
/** Called once the text isn't as it was. */
let changed;
export const onPolish = (now, then) => ([context, changed] = [now, then]);

/**
 * What AI is writing, or wrote last: the `action`; `before`, the text to
 * undo it to; `box`, what holds it if that's only a part of the message; and
 * `last`, what it wrote before that. While it's at it, `ends` stops it and
 * `was` is the text it began with.
 */
let run;

/** The text as it is without what AI is in the middle of writing, if it is. */
export const unpolished = () => run?.ends && { html: run.was };

const isBlank = () => editor.classList.contains("blank");

// ---- a reply asked for in the reader ----

let asked;

/** Opens a reply to email `id` that AI writes. */
export function replyWithAi(id, action) {
  asked = { address: `reply-${id}`, action };
  location.hash = asked.address;
}

/** What AI was asked to write at `address`, once. */
export function askedAt(address) {
  const action = asked?.address === address ? asked.action : undefined;
  asked = undefined;
  return action;
}

/** Quick replies, and one in the user's words, each to be given to `act`. */
export function quickReplies(act) {
  return [
    button("hint", async () => {
      const instructions = await askWords("Write a reply", "What it should say", "Yes, but not before Friday", "Write it");
      if (instructions) act({ type: "write", instructions });
    }, icon("assistant"), "Write a reply…"),
    ...QUICK.map(([label, reply]) => button("hint", () => act({ type: "quickReply", reply }), label)),
  ];
}

async function askWords(title, label, placeholder, done) {
  const field = { type: "text", autocapitalize: "sentences", autocomplete: "off", enterKeyHint: "go", label, placeholder };
  return (await sheet(title, [], { field, done }))?.trim();
}

// ---- its bar ----

function show(on) {
  $("formats").hidden = on;
  bar.hidden = !on;
}

/** A button that leaves the editor its selection, and the keyboard. */
function button(name, act, ...children) {
  const made = el("button", name, ...children);
  for (const event of ["pointerdown", "mousedown"]) made.addEventListener(event, (e) => e.preventDefault());
  made.addEventListener("click", act);
  return made;
}

/** What the bar offers now, to tell if that's what it shows. */
let shown;

function draw() {
  const state = run?.ends ? "writes" : `${isBlank()} ${!!run} ${!!repeats()}`;
  if (state === shown) return;
  shown = state;
  if (run?.ends) {
    const doing = el("p", "thinks", el("span", "orb"), el("span", "doing", "Writing…"));
    return bar.replaceChildren(doing, button("hint", stop, icon("stop"), "Stop"));
  }
  const shut = button("shut", () => show(false), icon("close"));
  shut.ariaLabel = "Back to formatting";
  bar.replaceChildren(shut, ...(isBlank() ? starts() : edits()));
  bar.scrollLeft = 0;
}

function starts() {
  if (context().about?.relation === "reply") return quickReplies((action) => polish(action));
  const ask = async () => {
    const instructions = await askWords("Write an email", "What it should say", "Ask Sam for the drawings by Friday", "Write it");
    if (instructions) await polish({ type: "write", instructions });
  };
  return [button("hint", ask, icon("assistant"), "Say what to write…")];
}

/** Whether the last thing can be done over: after an undo, the part it wrote isn't there to write over. */
const repeats = () => run && (!run.part || run.box.isConnected);

function edits() {
  return [
    run && button("hint", undo, icon("undo"), "Undo"),
    repeats() && button("hint", again, icon("refresh"), "Try again"),
    ...EDITS.map(([label, how]) => button("hint", () => polish({ type: "rewrite", how }), label)),
    button("hint", async () => {
      const spot = selected();
      const instructions = await askWords("Change it how?", "How to change it", "Mention the deadline", "Change it");
      if (instructions) await polish({ type: "refine", instructions }, spot);
    }, "Say how…"),
  ].filter(Boolean);
}

sparkle.addEventListener("click", () => {
  draw();
  show(true);
});

/** Leaves off, for another message or none. */
export function resetPolish() {
  halt();
  run = shown = undefined;
  sparkle.hidden = !server.ai;
  show(false);
}

/** The user typed: what AI did before that isn't undone anymore. */
export function typed() {
  if (run?.ends) return;
  run = undefined;
  if (!bar.hidden) draw();
}
editor.addEventListener("beforeinput", (e) => run?.ends && e.preventDefault());

// ---- where it writes ----

/** The part of the message that's selected, if one is. */
function selected() {
  const selection = getSelection();
  if (!selection.rangeCount || !selection.toString().trim()) return undefined;
  const range = selection.getRangeAt(0).cloneRange();
  return editor.contains(range.commonAncestorContainer) ? { range, text: selection.toString().trim() } : undefined;
}

/** All of the message's text. Some browsers count a blank line twice. */
const wholeText = () => editor.innerText.trim().replace(/\n{3,}/g, "\n\n");

/** The line `node` is on. */
const lineOf = (node) => (node.nodeType === 1 ? node : node.parentElement).closest("li, div, p, blockquote, h1, h2, h3, h4, h5, h6");

/** Puts an empty box in the place of what's in `range`. */
function boxFor(range) {
  // Selected by the paragraph, it goes on to the start of the next one.
  const rest = range.cloneRange();
  rest.setStart(lineOf(range.endContainer), 0);
  const before = lineOf(range.endContainer).previousSibling;
  if (before && lineOf(range.startContainer) !== lineOf(range.endContainer) && !rest.toString()) {
    range.setEnd(before, before.childNodes.length || before.length || 0);
  }
  const { startContainer, startOffset } = range;
  const first = lineOf(startContainer);
  const last = lineOf(range.endContainer);
  range.deleteContents();
  const box = el("span");
  range.setStart(startContainer, startOffset);
  range.collapse(true);
  range.insertNode(box);
  // What follows on the last line goes on from there.
  if (first !== last && !last.contains(first)) {
    box.after(...last.childNodes);
    let left = last;
    while (left !== editor && !left.hasChildNodes()) {
      const over = left.parentElement;
      left.remove();
      left = over;
    }
  }
  return box;
}

/** Text that grows in `box`: with a `div` to a line or, amid other text, with breaks between them. */
class Growing {
  text = "";
  /** How much of it shows, and how much is due to. */
  at = 0;
  due = 0;

  constructor(box, inline) {
    Object.assign(this, { box, inline });
    box.replaceChildren();
    this.line();
  }

  line() {
    this.last = document.createTextNode("");
    if (this.inline) return this.box.append(this.last);
    // A line with nothing on it needs a break to show.
    this.gap = el("br");
    this.box.append(el("div", "", this.gap));
  }

  /** Shows the text as far as `end`. */
  to(end) {
    const parts = this.text.slice(this.at, end).split("\n");
    this.at = end;
    parts.forEach((part, i) => {
      if (i) {
        if (this.inline) this.box.append(el("br"));
        this.line();
      }
      if (!part) return;
      this.gap?.replaceWith(this.last);
      this.last.data += part;
    });
  }

  /** Shows what's due `seconds` later, by whole words. Returns whether that's all, if no more is `coming`. */
  step(seconds, coming) {
    const { text } = this;
    this.due = Math.min(text.length, this.due + Math.max(SLOWEST, (text.length - this.due) / BEHIND_S) * seconds);
    const now = text.slice(0, Math.floor(this.due));
    const end = !coming && now.length === text.length ? now.length : now.search(/\s*\S*$/);
    if (end > this.at) this.to(end);
    return !coming && this.at === text.length;
  }
}

// ---- writing ----

/** Has AI do `action`: to the part at `spot`, or to all of the message if there's none. */
export async function polish(action, spot = selected()) {
  if (run?.ends) return;
  const changes = action.type === "rewrite" || action.type === "refine";
  const part = changes ? spot : undefined;
  await write({
    action: changes ? { ...action, text: part?.text ?? wholeText() } : action,
    before: editor.innerHTML,
    part: !!part,
    range: part?.range,
    last: run,
  });
}

/** Does the last thing over, in the place of how it came out. */
const again = () => write(run);

async function write({ action, before, part, box, range, last }) {
  const earlier = run;
  const ends = new AbortController();
  const mine = (run = { action, before, part, box, last, ends, was: isBlank() ? "" : editor.innerHTML });
  const focused = document.activeElement === editor;
  problem();
  draw();
  show(true);
  hold(true);

  let growing;
  /** What the first word takes the place of. */
  let old;
  const begin = () => {
    if (range) mine.box = boxFor(range);
    const into = mine.box ?? editor;
    old = [...into.childNodes];
    // Pictures stay, under what's new.
    const pictures = part ? [] : [...editor.querySelectorAll("img")].map((img) => img.cloneNode());
    growing = new Growing(into, part);
    if (pictures.length) editor.append(el("div", "", ...pictures));
    editor.classList.remove("blank");
  };

  let failed;
  let coming = true;
  hear(ends, action, (text) => {
    if (run !== mine) return;
    if (!growing) begin();
    growing.text = text;
  })
    .catch((error) => (failed = error))
    .finally(() => (coming = false));
  await frames((seconds) => {
    if (run !== mine || failed) return true;
    if (!growing) return !coming;
    const all = growing.step(seconds, coming);
    return all ? true : growing.last;
  });
  // Another message is in the composer.
  if (run !== mine) return;

  hold(false);
  mine.ends = undefined;
  if (failed && !mine.stopped) {
    if (growing && range) editor.innerHTML = before;
    else if (growing) (mine.box ?? editor).replaceChildren(...old);
    run = earlier;
    problem(failed);
  } else if (!growing) {
    // Stopped before it had a word.
    run = earlier;
  } else if (focused) {
    // The part, to change it further, or the end, to go on from.
    select(mine.box ?? editor, !mine.box);
  }
  changed();
  draw();
}

/** Tells `grew` the text there is, each time there's more of it. Fails if it doesn't come to its end. */
async function hear(ends, action, grew) {
  let text = "";
  try {
    for await (const { event, data } of lines("/api/ai/write", ends, { action, ...context() })) {
      if (event === "delta") {
        text += data.text;
        if (text.trim()) grew(text.trimStart());
      } else if (event === "done") {
        if (!text.trim()) throw new Error("The AI didn't write anything. Try again.");
        grew(text.trim());
        if (data.truncated) say("It got too long, so the end is missing");
        return;
      } else {
        throw new Error(event === "refused" ? "The AI declined to write this." : data.message);
      }
    }
  } catch (error) {
    // The browser's own words for a connection that broke.
    if (!(error instanceof TypeError || error.name === "AbortError")) throw error;
  }
  throw new Error("The connection to your server was lost. Your text is as it was.");
}

/**
 * Calls `step` with the seconds that went by, before each time the screen
 * shows. It returns true once that's all, or else the text that grew, which
 * is kept in sight until the user scrolls.
 */
function frames(step) {
  const user = new AbortController();
  addEventListener("touchmove", () => user.abort(), { passive: true, signal: user.signal });
  addEventListener("wheel", () => user.abort(), { passive: true, signal: user.signal });
  return new Promise((resolve) => {
    let last = performance.now();
    const next = (now) => {
      const grew = step(Math.min(0.1, Math.max(0, now - last) / 1000));
      last = now;
      if (grew === true) {
        user.abort();
        return resolve();
      }
      if (grew && !user.signal.aborted) follow(grew);
      requestAnimationFrame(next);
    };
    requestAnimationFrame(next);
  });
}

function follow(text) {
  const range = document.createRange();
  range.selectNodeContents(text);
  const under = range.getBoundingClientRect().bottom + 16 - bar.getBoundingClientRect().top;
  if (under > 0) scrollBy(0, under);
}

/** Selects what's in `box`, or puts the caret at its end. */
function select(box, end) {
  const range = document.createRange();
  range.selectNodeContents(box);
  if (end) range.collapse(false);
  editor.focus({ preventScroll: true });
  const selection = getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
}

/** The message can't be sent, or typed in, while it's being written. */
function hold(on) {
  editor.ariaBusy = String(on);
  $("send").disabled = $("later").disabled = on;
}

function halt() {
  if (!run?.ends) return;
  run.ends.abort();
  hold(false);
}

/** What there is so far stays, and can be undone. */
function stop() {
  run.stopped = true;
  run.ends.abort();
}

function undo() {
  editor.innerHTML = run.before;
  run = run.last;
  changed();
  draw();
}
