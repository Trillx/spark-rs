// An answer of the assistant's on the page: its text and cards in the order
// they came, what it's doing meanwhile, and what follows once it's done.
import { bringUpToDate, toast } from "./actions.js";
import { acts, avatar, el, icon, problem, size, still, when } from "./common.js";
import { writeDraft } from "./compose.js";
import { citedIds, plainAnswer } from "./markdown.js";
import { fileButton } from "./reader.js";
import { Words } from "./words.js";

/** The emails the chat's answers have named so far, by id. */
const emails = new Map();
export const forgetEmails = () => emails.clear();

/** Text that has stopped for this long means the assistant is at something else. */
const QUIET_MS = 700;
/** What takes this long says how long it's been. */
const LONG_S = 8;

const isDone = (block) => block.type === "card" && block.card.state === "done";

export class AnswerView {
  /**
   * One that's `live` shows what's new as it's written. `ask` asks something
   * else in the chat, `decide` approves or skips a card, and `grew` is told
   * when there's more on the page.
   */
  constructor(answer, { live, ask, decide, grew }) {
    Object.assign(this, { live, ask, decide, grew });
    this.box = el("article", "says");
    this.box.ariaBusy = String(answer.status === "working");
    /** What each block is on the page: text, as { words }, or a card, as { box, key }. */
    this.parts = [];
    /** How many of them show, the last perhaps in part. */
    this.at = 0;
    this.grown = this.since = performance.now();
    this.done = answer.blocks.filter(isDone).length;
    this.update(answer, true);
  }

  get working() {
    return this.answer.status === "working";
  }

  get text() {
    return this.answer.blocks.map((b) => (b.type === "text" ? b.text : "")).join("");
  }

  /** Adds to the text it ends with. */
  more(text) {
    this.answer.blocks.at(-1).text += text;
    this.update(this.answer);
  }

  /** Shows `answer` as it is now, `atOnce` if it isn't to be watched coming in. */
  update(answer, atOnce) {
    const { blocks, steps, status } = answer;
    this.answer = answer;
    this.waiting = undefined;
    for (const email of answer.emails) emails.set(email.id, email);
    this.cited = citedIds(this.text).filter((id) => emails.has(id));
    // A change that was approved is made.
    const done = blocks.filter(isDone).length;
    if (done > this.done) bringUpToDate();
    this.done = done;

    const looks = `${this.text.length} ${blocks.length}`;
    if (looks !== this.looks) {
      this.grown = performance.now();
      this.stepped = steps.length;
    }
    this.looks = looks;
    blocks.forEach((block, i) => this.take(block, i, i < blocks.length - 1 || status !== "working"));
    for (const part of this.parts.splice(blocks.length)) part.box.remove();
    this.at = Math.min(this.at, Math.max(0, blocks.length - 1));
    if (atOnce || !this.live || still()) this.finish();
    this.run();
  }

  /** Has part `i` be `block`. */
  take(block, i, closed) {
    const old = this.parts[i];
    if (block.type === "text") {
      if (!old?.words) {
        old?.box.remove();
        const words = new Words((id) => this.cite(id));
        this.parts[i] = { words, box: words.box };
      }
      return this.parts[i].words.set(block.text, closed);
    }
    const key = JSON.stringify(block.card);
    if (old?.key === key) return;
    const box = block.card.type === "draft" ? draftCard(block.card.draft) : actionCard(block.card, this.decide);
    if (old?.box.isConnected) old.box.replaceWith(box);
    this.parts[i] = { box, key };
  }

  cite(id) {
    const number = this.cited.indexOf(id) + 1;
    if (!number) return;
    const label = `Source ${number}: ${emails.get(id).subject || "No subject"}`;
    return { text: String(number), props: { href: `#mail-${id}`, ariaLabel: label } };
  }

  /** Says what it waits for, in place of what the assistant is doing. */
  waits(what) {
    this.waiting = what;
    this.run();
  }

  /** Shows all there is, at once. */
  finish() {
    for (const { words } of this.parts) words?.finish();
    this.step(0);
  }

  /** Goes on for `seconds`. Returns whether there's more to show. */
  step(seconds) {
    for (; this.at < this.parts.length; this.at++) {
      const { box, words } = this.parts[this.at];
      if (!box.isConnected) {
        if (!words && seconds) box.classList.add("rises");
        this.box.insertBefore(box, this.busy ?? null);
      }
      if (words && !words.caughtUp) {
        words.step(seconds);
        if (!words.caughtUp) break;
      }
      // More may come to the last.
      if (this.working && this.at === this.parts.length - 1) break;
    }
    const last = this.parts.at(-1);
    const all = !last || (this.at >= this.parts.length - 1 && last.box.isConnected && (!last.words || last.words.caughtUp));
    this.showBusy(all);
    if (all && !this.working) this.end();
    this.grew();
    return !all;
  }

  /** Says what the assistant is doing, when what it wrote is `all` there. */
  showBusy(all) {
    const now = performance.now();
    const asks = this.answer.blocks.some((b) => b.type === "card" && b.card.state === "waiting");
    const quiet = !this.text || now - this.grown > QUIET_MS;
    const { steps } = this.answer;
    let doing = this.waiting;
    if (!doing && this.working && all && quiet && !asks) {
      // The last step is over once there's text after it.
      doing = steps.length > this.stepped || !this.text ? (steps.at(-1) ?? "Thinking") : "Thinking";
    }
    if (doing !== this.doing) {
      this.doing = doing;
      this.since = now;
      if (!doing) {
        this.busy?.remove();
        this.busy = undefined;
        return;
      }
      const says = el("span", "doing", doing);
      if (this.busy) this.busy.children[1].replaceWith(says);
      else this.box.append((this.busy = el("p", "thinks", el("span", "orb"), says, el("span", "for"))));
      this.busy.lastChild.textContent = "";
    }
    const took = Math.round((now - this.since) / 1000);
    if (doing && took >= LONG_S) this.busy.lastChild.textContent = `${took}s`;
  }

  /** Keeps it going while there's more to show or to come. */
  run() {
    clearTimeout(this.timer);
    if (!this.live || this.frame) return;
    let last = performance.now();
    const next = () => {
      const now = performance.now();
      // A page that was asleep doesn't make up for it.
      const more = this.step(Math.min(0.1, (now - last) / 1000));
      last = now;
      this.frame = undefined;
      if (more) this.frame = requestAnimationFrame(next);
      else if (this.working || this.waiting) this.timer = setTimeout(() => this.run(), 200);
      else this.live = false;
    };
    this.frame = requestAnimationFrame(next);
  }

  /** Leaves it as it is. */
  drop() {
    this.live = false;
    clearTimeout(this.timer);
    cancelAnimationFrame(this.frame);
  }

  end() {
    const { status, message } = this.answer;
    const key = JSON.stringify([status, message]);
    if (this.ended === key) return;
    this.ended = key;
    const made = ending(this.answer, this.text, this.cited, this.ask);
    if (this.live) made.classList.add("rises");
    this.box.querySelector(".end")?.remove();
    this.box.append(made);
    this.box.ariaBusy = "false";
  }
}

// ---- what follows a finished answer ----

/** Its files, how it ended, its sources, what can be done with it, and what to ask next. */
function ending(answer, text, cited, ask) {
  const { files, steps, status, message } = answer;
  const end = el("div", "end");
  for (const { email, index, name, mime, size: bytes } of files ?? []) {
    // A picture in an email's text opens with the email.
    if (index !== undefined) end.append(fileButton(email, { name, mime, size: bytes }, index));
  }
  if (status === "failed" || status === "refused") {
    const why = el("p", "bad", message ?? "Something went wrong. Please try again.");
    why.role = "alert";
    end.append(why);
  }
  if (status === "stopped") end.append(el("p", "quiet", "Stopped"));
  if (status === "truncated") end.append(el("p", "quiet", "Cut off at the length limit"));

  const ways = el("div", "ways");
  if (cited.length) {
    const rows = el("div", "card sources", ...cited.map(sourceRow));
    ways.append(opener(rows, "unread", `${cited.length} ${cited.length === 1 ? "email" : "emails"}`));
    end.append(rows);
  }
  if (text.trim()) {
    const copy = el("button", "way", icon("copy"), "Copy");
    acts(copy, "click", async () => {
      await navigator.clipboard.writeText(plainAnswer(text, cited));
      toast("Copied", { ms: 2_000 });
    });
    ways.append(copy);
  }
  if (steps.length) {
    const did = el("ul", "steps", ...steps.map((step) => el("li", "", step)));
    ways.append(opener(did, "done", steps.length === 1 ? "1 step" : `${steps.length} steps`));
    end.append(did);
  }
  if (ways.hasChildNodes()) end.prepend(ways);
  // How it ended comes first, right after what was said.
  end.prepend(...end.querySelectorAll(":scope > :is(.bad, .quiet)"));
  end.append(nextIdeas(answer, cited, ask));
  return end;
}

/** A button that shows and hides `box`. */
function opener(box, mark, label) {
  const button = el("button", "way", icon(mark), label);
  const show = (shows) => {
    box.hidden = !shows;
    button.ariaExpanded = String(shows);
  };
  show(false);
  button.addEventListener("click", () => {
    show(box.hidden);
    if (!box.hidden) box.scrollIntoView({ block: "nearest", behavior: still() ? "instant" : "smooth" });
  });
  return button;
}

function sourceRow(id, i) {
  const { from, address, subject, date } = emails.get(id);
  const names = el("span", "name", el("strong", "", from || address), el("span", "quiet", subject || "No subject"));
  const number = el("span", "cite", String(i + 1));
  const row = el("a", "choice", avatar(from || address, address.toLowerCase()), names, date && el("time", "", when(date)), number);
  row.href = `#mail-${id}`;
  return row;
}

/** What to ask next, a tap away; only under the chat's last answer (app.css). */
function nextIdeas({ blocks, status, message }, cited, ask) {
  const cards = blocks.filter((b) => b.type === "card").map((b) => b.card.type);
  let ideas = [];
  if (status === "failed" && /AI|provider|API key|model/i.test(message ?? "")) {
    const go = el("a", "hint", "Open Settings");
    go.href = "#settings-ai";
    ideas.push(go);
  }
  if (status === "failed") ideas.push("Try again");
  else if (status === "stopped" || status === "truncated") ideas.push("Go on");
  else if (status === "done" && cards.includes("draft")) ideas = ["Make it shorter", "Make it friendlier", "Make it more formal"];
  else if (status === "done" && !cards.length && cited.length === 1) {
    ideas = ["Draft a reply", "Mark it as done", "Remind me about it tomorrow"];
  } else if (status === "done" && !cards.length && cited.length) {
    ideas = ["Which is most urgent?", "Draft replies", "Mark them as done"];
  }
  // Not what the answer says is done already, or offers itself.
  if (blocks.some((b) => /\bdone\b/i.test(b.text ?? ""))) ideas = ideas.filter((idea) => !/ as done$/.test(idea));
  const hints = ideas.map((idea) => {
    if (typeof idea !== "string") return idea;
    const hint = el("button", "hint", idea);
    hint.addEventListener("click", () => ask(idea));
    return hint;
  });
  return hints.length ? el("div", "next", ...hints) : "";
}

// ---- cards ----

/** Emails a card names before it says how many more there are. */
const NAMED = 5;

/** A change to approve or skip, or what became of it. */
function actionCard({ id, title, event, app, emails: about, senders, state, note }, decide) {
  const made = el("section", "card offer", el("strong", "", title));
  if (event) {
    const { title: name, when: at, location: place, calendar } = event;
    made.append(el("div", "event", el("strong", "", name), ...[at, place, calendar].filter(Boolean).map((t) => el("span", "quiet", t))));
  }
  if (app) made.append(el("dl", "sends", ...app.inputs.flatMap(({ name, value }) => [el("dt", "", name), el("dd", "", value)])));
  for (const { from, address, subject } of about.slice(0, NAMED)) {
    made.append(el("p", "names", el("strong", "", from || address), ` ${subject || "No subject"}`));
  }
  if (about.length > NAMED) made.append(el("p", "quiet", `and ${about.length - NAMED} more`));
  for (const sender of senders) made.append(el("p", "names", sender));
  if (state !== "waiting") {
    const how = { done: "Done", skipped: "Skipped", failed: `Couldn't do it: ${note ?? ""}` }[state];
    made.append(el("p", state === "failed" ? "bad" : `quiet how ${state}`, state === "done" && icon("done"), how));
    return made;
  }
  const choose = (label, approve, look) => {
    const button = el("button", look, label);
    button.addEventListener("click", async () => {
      problem();
      for (const each of buttons.children) each.disabled = true;
      try {
        await decide(id, approve);
      } catch (error) {
        for (const each of buttons.children) each.disabled = false;
        problem(error);
      }
    });
    return button;
  };
  const buttons = el("div", "buttons", choose("Approve", true, "primary"), choose("Skip", false, ""));
  made.append(buttons);
  return made;
}

function draftCard(draft) {
  const { to, cc, subject, body } = draft;
  const open = el("button", "primary", "Open draft");
  acts(open, "click", () => writeDraft(draft));
  return el(
    "section",
    "card offer",
    el("strong", "", subject || "No subject"),
    el("p", "quiet", `To ${to || "nobody yet"}${cc ? `\nCc ${cc}` : ""}`),
    el("p", "text", body),
    el("div", "buttons", open),
  );
}
