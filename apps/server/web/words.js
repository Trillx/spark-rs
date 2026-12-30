// An answer's text on the page. While it's being written it comes in word by
// word at an even pace, whatever pace the network brings it at. Words fade in
// where they'll stay, and what's there already is left alone, so it can be
// read and selected meanwhile.
import { el } from "./common.js";
import { parseAnswer, settle } from "./markdown.js";

/** Text that's behind is caught up with in about this long: enough to make up for a slow moment. */
const BEHIND_S = 0.5;
/** The same once all of it is there. */
const CLOSING_S = 0.3;
/** Characters a second, at least. */
const SLOWEST = 28;
/** How long the pace takes to change. */
const EASE_S = 0.25;
/** The last word may be half of one: it waits this long for the rest. */
const HALF_MS = 350;

export class Words {
  /** `cite` is the link for a cited email, `{ props, text }`, or nothing for one that isn't known. */
  constructor(cite) {
    this.box = el("div", "words");
    this.cite = cite;
    this.text = "";
    this.nodes = [];
    /** Where words end, counted in characters. */
    this.stops = [0];
    /** Characters that show, and how many a second come. */
    this.shown = 0;
    this.speed = SLOWEST;
    this.at = 0;
  }

  /** Takes the text as it is now. Nothing more comes to it once it's `closed`. */
  set(text, closed) {
    if (text === this.text && closed === this.closed) return;
    this.text = text;
    this.closed = closed;
    this.nodes = blockNodes(parseAnswer(closed ? text : settle(text)), this.cite);
    [this.stops, this.half] = wordEnds(this.nodes, closed);
    this.since = performance.now();
    // A refusal takes back what came.
    if (this.shown > this.end) this.shown = this.end;
    this.draw(true);
  }

  get end() {
    return this.stops.at(-1);
  }

  /** Whether all there is shows. */
  get caughtUp() {
    return this.at >= this.end && !this.half;
  }

  /** Shows what `seconds` more bring. */
  step(seconds) {
    if (this.half && performance.now() - this.since > HALF_MS) {
      this.stops.push(this.half);
      this.half = 0;
    }
    const behind = this.end - this.shown;
    const pace = Math.max(SLOWEST, behind / (this.closed ? CLOSING_S : BEHIND_S));
    this.speed += (pace - this.speed) * Math.min(1, seconds / EASE_S);
    this.shown = Math.min(this.end, this.shown + this.speed * seconds);
    this.draw();
  }

  /** Shows all there is, at once. */
  finish() {
    if (this.half) this.stops.push(this.half);
    this.half = 0;
    this.shown = this.end;
    this.draw(true, true);
  }

  draw(changed, atOnce) {
    let at = 0;
    for (const stop of this.stops) {
      if (stop > this.shown + 0.001) break;
      at = stop;
    }
    if (at === this.at && !changed) return;
    this.at = at;
    sync(this.box, cut(this.nodes, { left: at }), !atOnce);
  }
}

// ---- what's to be on the page: text, or { tag, name, props, kids }, `whole` if it comes all at once ----

function lineNodes(parts, cite) {
  const nodes = [];
  for (const part of parts) {
    if (part.kind === "text") {
      if (typeof nodes.at(-1) === "string") nodes.push(nodes.pop() + part.text);
      else nodes.push(part.text);
    } else if (part.kind === "code") nodes.push({ tag: "code", kids: [part.text] });
    else if (part.kind === "link") {
      const to = /^mailto:([^?]+)/i.exec(part.href);
      const props = to ? { href: `#compose-${to[1]}` } : { href: part.href, target: "_blank", rel: "noreferrer" };
      nodes.push({ tag: "a", props, kids: lineNodes(part.children, cite) });
    } else if (part.kind === "cite") {
      const link = cite(part.id);
      if (link) nodes.push({ tag: "a", name: "cite", props: link.props, kids: [link.text], whole: true });
    } else nodes.push({ tag: part.kind, kids: lineNodes(part.children, cite) });
  }
  return nodes;
}

const blockNodes = (blocks, cite) =>
  blocks.map((block) => {
    if (block.kind === "p") {
      const kids = block.lines.flatMap((parts, i) => [...(i ? [{ tag: "br", kids: [] }] : []), ...lineNodes(parts, cite)]);
      return { tag: "p", name: block.strong && "strong", kids };
    }
    if (block.kind === "list") {
      const kids = block.items.map((item) => ({ tag: "li", kids: blockNodes(item, cite) }));
      return { tag: block.ordered ? "ol" : "ul", props: block.ordered && { start: block.start }, kids };
    }
    if (block.kind === "quote") return { tag: "blockquote", kids: blockNodes(block.blocks, cite) };
    return { tag: "pre", kids: [block.text] };
  });

/** Where words end in `nodes`, and where the last does if it may be half of one: text that isn't `closed` goes on. */
function wordEnds(nodes, closed) {
  const ends = [0];
  let at = 0;
  let half = false;
  const walk = (all) => {
    for (const node of all) {
      if (typeof node !== "string") {
        if (node.whole) {
          ends.push(++at);
          half = false;
        } else walk(node.kids);
        continue;
      }
      for (const word of node.matchAll(/\s*\S+\s*|\s+/g)) ends.push(at + word.index + word[0].length);
      half = /\S$/.test(node);
      at += node.length;
    }
  };
  walk(nodes);
  return [ends, half && !closed ? ends.pop() : 0];
}

/** The first `room.left` characters of `nodes`. */
function cut(nodes, room) {
  const kept = [];
  for (const node of nodes) {
    if (room.left <= 0) break;
    if (typeof node === "string") {
      kept.push(node.slice(0, room.left));
      room.left -= node.length;
    } else if (node.whole) {
      kept.push(node);
      room.left--;
    } else kept.push({ ...node, kids: cut(node.kids, room) });
  }
  return kept;
}

// ---- putting it there ----

/** What shows without words in it: a bullet, or a box behind them. */
const DRAWN = new Set(["li", "blockquote", "pre", "code"]);
/** What `sync` has put in an element, by the element. */
const kept = new WeakMap();

/** Has `parent` hold `nodes`, changing only what's different. What's added fades in with `fades`. */
function sync(parent, nodes, fades) {
  const had = kept.get(parent) ?? [];
  const has = nodes.map((node, i) => {
    const old = had[i];
    if (typeof node === "string") {
      if (old?.run && node.startsWith(old.text)) {
        old.add(node.slice(old.text.length), fades);
        return old;
      }
      const run = new Run();
      place(parent, run.first, old);
      run.add(node, fades);
      return run;
    }
    const looks = JSON.stringify([node.tag, node.name, node.props, node.whole && node.kids]);
    if (old?.looks === looks) {
      if (!node.whole) sync(old.first, node.kids, fades);
      return old;
    }
    const made = Object.assign(el(node.tag, node.name), node.props);
    if (fades && (node.whole || DRAWN.has(node.tag))) {
      made.classList.add("fresh");
      made.addEventListener("animationend", () => made.classList.remove("fresh"), { once: true });
    }
    place(parent, made, old);
    sync(made, node.kids, fades && !node.whole);
    return { looks, first: made, remove: () => made.remove() };
  });
  for (const old of had.slice(nodes.length)) old.remove();
  kept.set(parent, has);
}

/** Puts `made` in the place of `old`, or last. */
function place(parent, made, old) {
  parent.insertBefore(made, old?.first ?? null);
  old?.remove();
}

/** Text that grows: one text node, and after it the words that are still fading in. */
class Run {
  run = true;
  text = "";
  first = document.createTextNode("");
  coming = new Set();

  add(more, fades) {
    if (!more) return;
    this.text += more;
    if (!fades) {
      this.settle();
      this.first.data = this.text;
      return;
    }
    const word = el("span", "fresh", more);
    ([...this.coming].at(-1) ?? this.first).after(word);
    this.coming.add(word);
    // They come in order, so the first to be done is next to the text.
    word.addEventListener("animationend", () => {
      if (!this.coming.delete(word)) return;
      this.first.data += word.textContent;
      word.remove();
    });
  }

  settle() {
    for (const word of this.coming) word.remove();
    this.coming.clear();
  }

  remove() {
    this.settle();
    this.first.remove();
  }
}
