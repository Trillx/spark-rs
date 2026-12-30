// The AI Assistant: a chat about the user's mail. The server asks the AI
// provider and writes the answer, which goes on while the phone is asleep;
// here it's shown as it comes.
import { bringUpToDate, toast } from "./actions.js";
import { $, acts, ask, avatar, el, icon, problem, size, still, tell, upload, when } from "./common.js";
import { writeDraft } from "./compose.js";
import { leave, rowGestures } from "./gestures.js";
import { citedIds, parseAnswer, plainAnswer, revealTo } from "./markdown.js";
import { bodyOf, conversationOf, fileButton } from "./reader.js";
import { sheet } from "./sheet.js";

/** What opens the assistant, by its address in the app: with an email's id, it's about that email. */
export const ASSISTANT = /^assistant(?:-(\d+))?$/;

/** The chat that's open: its id on the server, once it has one, and the email it began about. */
let chat = { id: undefined, about: undefined };
/** The email that's asked about, with its subject. */
let about;
/** The answer being written. */
let working;
/** The emails answers have named so far, by id. */
let emails = new Map();

const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;

// ---- which chat ----

const KEPT = "chat";
/** The tab goes on with a chat this long after its last question. */
const GOES_ON_MS = 60 * 60 * 1000;

const remember = () => localStorage.setItem(KEPT, JSON.stringify({ id: chat.id, at: Date.now() }));

function remembered() {
  try {
    const { id, at } = JSON.parse(localStorage.getItem(KEPT));
    return Date.now() - at < GOES_ON_MS ? id : undefined;
  } catch {
    return undefined;
  }
}

/** Has the assistant open with chat `id`, as its notification does. */
export function pickChat(id) {
  if (chat.id !== id) {
    working?.drop();
    working = undefined;
    chat = { id: undefined, about: undefined };
  }
  localStorage.setItem(KEPT, JSON.stringify({ id, at: Date.now() }));
}

/** Shows the assistant for `address`: the chat there was, or a new one about another email. */
export async function openAssistant(address) {
  const id = Number(ASSISTANT.exec(address)[1]) || undefined;
  about = id && { id, subject: "" };
  showAbout();
  if (id && chat.about !== id) newChat();
  else if (!chat.id && !working) {
    const last = !id && remembered();
    if (last) await openChat(last).catch(() => newChat());
    else newChat();
  }
  if (!id) return;
  try {
    const { subject, emails: all } = await conversationOf(id);
    const files = await Promise.all(
      all.map(async (e) => (await bodyOf(e.id)).files.map((file, index) => ({ ...file, email: e.id, index }))),
    ).catch(() => []);
    if (about?.id !== id) return;
    about = { id, subject: subject || "No subject", files: files.flat() };
    showAbout();
    if (!$("chat").querySelector(".question")) greet();
  } catch (error) {
    problem(error);
  }
}

function showAbout() {
  $("asker-about").hidden = !about;
  $("asker-about").lastElementChild.textContent = about?.subject || "This email";
}

function newChat() {
  working?.drop();
  working = undefined;
  chat = { id: undefined, about: about?.id };
  emails = new Map();
  localStorage.removeItem(KEPT);
  $("chat").replaceChildren();
  files = [];
  showFiles();
  showWorking();
  greet();
}

/** Shows saved chat `id`, and the rest of its answer as it's written. */
async function openChat(id) {
  const { entries } = await ask("GET", `/api/chats/${id}`);
  working?.drop();
  working = undefined;
  chat = { id, about: about?.id };
  emails = new Map();
  remember();
  const last = entries.at(-1)?.answer;
  const shown = entries.map(({ role, text, files: sent, answer }) =>
    role === "user" ? question(text, sent) : new AnswerView(answer, answer === last && answer.status === "working"),
  );
  $("chat").replaceChildren(...shown.map((one) => one.box ?? one));
  if (last?.status === "working") {
    working = shown.at(-1);
    follow(working, id, entries.length);
  }
  showWorking();
  toEnd();
}

/** What a new chat shows. */
function greet() {
  const ideas = about
    ? [
        "Summarize this email",
        "Draft a reply to this email",
        about.files?.length ? "Summarize the attachments" : "What do I need to do about this email?",
      ]
    : ["Find emails waiting for my reply", "Summarize my unread emails", "What's on my calendar today?"];
  const hints = ideas.map((idea) => {
    const hint = el("button", "hint", idea);
    hint.addEventListener("click", () => send(idea));
    return hint;
  });
  const hello = el(
    "div",
    "hello",
    el("span", "orb", icon("assistant")),
    el("h2", "", about ? "Ask about this email" : "Ask about your mail"),
    el("p", "quiet", "I can find things in your mail and calendar, sort your inbox and write drafts."),
    ...hints,
  );
  $("chat").replaceChildren(hello);
}

// ---- asking ----

async function send(text) {
  text = text.trim();
  if (working || (!text && !files.length)) return;
  problem();
  if (uploads.size) {
    $("ask").disabled = true;
    await Promise.allSettled(uploads);
    if (working) return;
  }
  if (files.some((file) => file.failed)) {
    showWorking();
    return problem(new Error("A file didn't upload. Tap it to try again, or remove it."));
  }
  const sent = files;
  for (const notice of $("chat").querySelectorAll(".hello, .setup")) notice.remove();
  const asked = question(text, sent);
  const view = (working = new AnswerView({ blocks: [], steps: [], emails: [], status: "working" }, true));
  $("chat").append(asked, view.box);
  files = [];
  showFiles();
  $("question").value = "";
  grow();
  $("question").blur();
  showWorking();
  toEnd(true);
  const entries = $("chat").children.length;
  try {
    const { id } = await ask("POST", "/api/chats", {
      chat: chat.id,
      text,
      files: sent.map(({ kind, path, name, email, index }) =>
        kind === "email" ? { kind, email, index } : { kind: "upload", path, name },
      ),
      email: about?.id,
      zone,
    });
    if (working !== view) return;
    chat.id = id;
    remember();
    follow(view, id, entries);
  } catch (error) {
    if (working !== view) return;
    working = undefined;
    // As it was, to be sent again.
    asked.remove();
    view.box.remove();
    files = sent;
    showFiles();
    if (!$("chat").hasChildNodes()) greet();
    $("question").value = text;
    grow();
    showWorking();
    if (error.status === 409) notSetUp(error.message);
    else problem(error);
  }
}

/** Says what's missing for the assistant to work, over the question that waits. */
function notSetUp(why) {
  const go = el("a", "", "Open Settings");
  go.href = "#settings-ai";
  $("chat").querySelector(".setup")?.remove();
  $("chat").append(el("div", "card setup", el("strong", "", "Set up AI first"), el("p", "quiet", why), go));
  toEnd(true);
}

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
/** Ends the request for more of an answer, for a new one. */
let ends;

/** Shows the answer in chat `id` as it's written, until it's done. The phone may sleep meanwhile. */
async function follow(view, id, entries) {
  let seen = 0;
  let missed = 0;
  while (view === working) {
    // Asleep, the phone gets a notification instead.
    if (document.hidden) await new Promise((seen) => document.addEventListener("visibilitychange", seen, { once: true }));
    ends = new AbortController();
    const late = setTimeout(() => ends.abort(), 40_000);
    try {
      const more = await ask("GET", `/api/chats/${id}/answer?seen=${seen}`, undefined, ends.signal);
      if (view !== working) return;
      // Asked on, from another device.
      if (more.entries !== entries) return void (await openChat(id));
      ({ seen } = more);
      missed = 0;
      if (more.answer.status !== "working") working = undefined;
      view.update(more.answer);
      if (!working) showWorking();
      else await pause(40);
    } catch (error) {
      if (view !== working) return;
      if (error.status) {
        working = undefined;
        view.update({ ...view.answer, status: "failed", message: error.message });
        return showWorking();
      }
      if (++missed > 2) view.waits("Can't reach your server. Trying again");
      await pause(Math.min(500 * missed, 4_000));
    } finally {
      clearTimeout(late);
    }
  }
}
document.addEventListener("visibilitychange", () => {
  // A request from before the phone slept may never end.
  ends?.abort();
  if (document.hidden && working && chat.id) tell(`/api/chats/${chat.id}/away`);
});

$("asker").addEventListener("submit", (e) => {
  e.preventDefault();
  send($("question").value);
});
acts($("stop"), "click", () => working && chat.id && ask("POST", `/api/chats/${chat.id}/stop`));
$("question").addEventListener("input", () => {
  grow();
  showWorking();
});
$("question").addEventListener("keydown", (e) => {
  // On phones Enter starts a line, as there's a button to send.
  if (e.key !== "Enter" || e.shiftKey || e.isComposing || matchMedia("(pointer: coarse)").matches) return;
  e.preventDefault();
  send($("question").value);
});

function grow() {
  const box = $("question");
  box.style.height = "auto";
  box.style.height = `${Math.min(box.scrollHeight, 132)}px`;
}

/** Shows Stop while an answer is written, else Send. */
function showWorking() {
  $("stop").hidden = !working;
  $("ask").hidden = !!working;
  $("ask").disabled = !$("question").value.trim() && !files.length;
  $("chat-new").disabled = !$("chat").querySelector(".question");
}

// ---- the page follows what's written ----

const page = document.documentElement;
const left = () => page.scrollHeight - innerHeight - scrollY;
/** Whether the end of the chat is in sight, so what's added is followed. */
let atEnd = true;

const isOpen = () => !$("assistant").hidden;
addEventListener("scroll", () => isOpen() && (atEnd = left() < 60), { passive: true });

function toEnd(now) {
  if (now) atEnd = true;
  if (atEnd && isOpen()) scrollTo(0, page.scrollHeight);
}

new ResizeObserver(() => {
  page.style.setProperty("--asker", `${$("asker").offsetHeight}px`);
  toEnd();
}).observe($("asker"));
visualViewport?.addEventListener("resize", () => toEnd());

// A finger on the chat puts the keyboard away.
$("chat").addEventListener("touchmove", () => $("question").blur(), { passive: true });

// ---- what was asked ----

function question(text, sent = []) {
  const chips = (sent ?? []).map(({ name, email, index, mime, size: bytes, picture }) => {
    if (email !== undefined) return fileButton(email, { name, mime, size: bytes }, index);
    const shown = picture && Object.assign(el("img"), { src: picture, alt: "" });
    return el("span", "file", shown || icon("clip"), el("span", "name", name));
  });
  return el("div", "question", ...chips, text && el("p", "", text));
}

// ---- answers ----

/** How often the text goes on, and at least how much. */
const PACE_MS = 30;
const PACE_CHARS = 4;
/** Text that has stopped for this long means it's at something else. */
const QUIET_MS = 500;

/** An answer: its text at an even pace, then its cards, and what it's based on once it's done. */
class AnswerView {
  constructor(answer, live) {
    this.box = el("article", "says");
    this.parts = [];
    this.shown = live ? 0 : Infinity;
    this.grown = 0;
    this.done = answer.blocks.filter(isDone).length;
    if (live) this.timer = setInterval(() => this.step(), PACE_MS);
    this.update(answer);
  }

  get text() {
    return this.answer.blocks.map((b) => (b.type === "text" ? b.text : "")).join("");
  }

  update(answer) {
    const before = this.answer && this.text.length + this.answer.blocks.length;
    this.answer = answer;
    this.waiting = undefined;
    for (const email of answer.emails) emails.set(email.id, email);
    if (this.text.length + answer.blocks.length !== before) this.grown = Date.now();
    // A change that was approved is made.
    const done = answer.blocks.filter(isDone).length;
    if (done > this.done) bringUpToDate();
    this.done = done;
    if (still()) this.shown = this.text.length;
    this.draw();
  }

  /** Says what it waits for, in place of what the assistant is doing. */
  waits(what) {
    this.waiting = what;
    this.draw();
  }

  step() {
    const { text } = this;
    const complete = this.answer.status !== "working";
    if (this.shown < text.length) {
      // Quicker the further behind it is.
      const pace = Math.max(PACE_CHARS, Math.ceil((text.length - this.shown) / 12));
      this.shown = revealTo(text, this.shown, pace, complete);
    } else if (complete) this.drop();
    this.draw();
  }

  drop() {
    clearInterval(this.timer);
    this.timer = undefined;
    this.shown = Infinity;
  }

  draw() {
    const { answer, text } = this;
    // A refusal takes back what came.
    const visible = Math.min(this.shown, text.length);
    const complete = answer.status !== "working" && visible >= text.length;
    const cited = citedIds(text).filter((id) => emails.has(id));
    let budget = visible;
    const parts = [];
    for (const block of answer.blocks) {
      if (block.type === "text") {
        const piece = block.text.slice(0, Math.max(0, budget));
        budget -= block.text.length;
        if (piece.trim()) parts.push([`${cited.length} ${piece}`, () => showText(piece, cited)]);
      } else if (budget >= 0) parts.push([JSON.stringify(block.card), () => showCard(block.card)]);
    }
    const asks = answer.blocks.some((b) => b.type === "card" && b.card.state === "waiting");
    const quiet = !text || Date.now() - this.grown > QUIET_MS;
    if (this.waiting) parts.push([this.waiting, () => thinks(this.waiting)]);
    else if (answer.status === "working" && visible >= text.length && quiet && !asks) {
      const doing = answer.steps.at(-1) ?? "Thinking";
      parts.push([doing, () => thinks(doing)]);
    }
    if (complete) parts.push([JSON.stringify([answer.status, answer.message, answer.steps.length]), () => showEnd(answer, text, cited)]);
    this.box.ariaBusy = String(!complete);
    this.show(parts);
  }

  /** Puts `parts` ([key, make]) in the box, those that stayed the same left as they are. */
  show(parts) {
    const same = (key, i) => this.parts[i]?.key === key;
    if (parts.length === this.parts.length && parts.every(([key], i) => same(key, i))) return;
    this.parts = parts.map(([key, make], i) => (same(key, i) ? this.parts[i] : { key, made: make() }));
    for (const [i, { made }] of this.parts.entries()) {
      const there = this.box.children[i];
      if (there === made) continue;
      if (there) there.replaceWith(made);
      else this.box.append(made);
    }
    while (this.box.children.length > this.parts.length) this.box.lastElementChild.remove();
    toEnd();
  }
}

const isDone = (block) => block.type === "card" && block.card.state === "done";

const thinks = (doing) => el("p", "thinks", el("span", "orb"), el("span", "", doing));

/** Markdown as elements, `cited` emails' marks as links to them. */
function showText(text, cited) {
  const line = (parts) =>
    parts.map((part) => {
      if (part.kind === "text") return part.text;
      if (part.kind === "strong" || part.kind === "em") return el(part.kind, "", ...line(part.children));
      if (part.kind === "code") return el("code", "", part.text);
      if (part.kind === "link") {
        const link = el("a", "", ...line(part.children));
        const to = /^mailto:([^?]+)/i.exec(part.href);
        if (to) link.href = `#compose-${to[1]}`;
        else Object.assign(link, { href: part.href, target: "_blank", rel: "noreferrer" });
        return link;
      }
      const email = emails.get(part.id);
      if (!email) return "";
      const number = cited.indexOf(part.id) + 1;
      const link = el("a", "cite", String(number));
      link.href = `#mail-${part.id}`;
      link.ariaLabel = `Source ${number}: ${email.subject || "No subject"}`;
      return link;
    });
  const all = (blocks) =>
    blocks.map((block) => {
      if (block.kind === "p") {
        const lines = block.lines.flatMap((parts, i) => [...(i ? [el("br")] : []), ...line(parts)]);
        return el("p", block.strong ? "strong" : "", ...lines);
      }
      if (block.kind === "list") {
        const list = el(block.ordered ? "ol" : "ul", "", ...block.items.map((item) => el("li", "", ...all(item))));
        if (block.ordered) list.start = block.start;
        return list;
      }
      if (block.kind === "quote") return el("blockquote", "", ...all(block.blocks));
      return el("pre", "", block.text);
    });
  return el("div", "words", ...all(parseAnswer(text)));
}

/** What follows a finished answer: its files, what it did, how it ended, and its sources. */
function showEnd({ files: read, steps, status, message }, text, cited) {
  const end = el("div", "end");
  for (const { email, index, name, mime, size: bytes } of read ?? []) {
    // A picture in an email's text opens with the email.
    if (index !== undefined) end.append(fileButton(email, { name, mime, size: bytes }, index));
  }
  if (status === "failed" || status === "refused") {
    const why = el("p", "bad", message ?? "Something went wrong. Please try again.");
    why.role = "alert";
    end.append(why);
    if (status === "failed" && /AI|provider|API key|model/i.test(message ?? "")) {
      const go = el("a", "", "Open Settings");
      go.href = "#settings-ai";
      end.append(go);
    }
  }
  if (status === "stopped") end.append(el("p", "quiet", "Stopped"));
  if (status === "truncated") end.append(el("p", "quiet", "Cut off at the length limit"));
  if (steps.length) {
    const did = steps.map((step) => el("li", "", step));
    end.append(
      el("details", "steps", el("summary", "", `Worked on ${steps.length === 1 ? "1 step" : `${steps.length} steps`}`), el("ul", "", ...did)),
    );
  }
  if (cited.length) {
    const rows = cited.map((id, i) => {
      const { from, address, subject, date } = emails.get(id);
      const names = el("span", "name", el("strong", "", from || address), el("span", "quiet", subject || "No subject"));
      const row = el("a", "choice", avatar(from || address, address.toLowerCase()), names, date && el("time", "", when(date)), el("span", "cite", String(i + 1)));
      row.href = `#mail-${id}`;
      return row;
    });
    end.append(el("details", "sources", el("summary", "", `Sources (${cited.length})`), el("div", "card", ...rows)));
  }
  if (text.trim()) {
    const copy = el("button", "copy", icon("copy"), "Copy");
    acts(copy, "click", async () => {
      await navigator.clipboard.writeText(plainAnswer(text, cited));
      toast("Copied", { ms: 2_000 });
    });
    end.append(copy);
  }
  return end;
}

/** Emails a card names before it says how many more there are. */
const NAMED = 5;

function showCard(card) {
  if (card.type === "draft") return showDraft(card.draft);
  const { id, title, event, senders, state, note } = card;
  const made = el("section", "card offer", el("strong", "", title));
  if (event) {
    const { title: name, when: at, location: place, calendar } = event;
    made.append(el("div", "event", el("strong", "", name), ...[at, place, calendar].filter(Boolean).map((t) => el("span", "quiet", t))));
  }
  for (const { from, address, subject } of card.emails.slice(0, NAMED)) {
    made.append(el("p", "names", el("strong", "", from || address), ` ${subject || "No subject"}`));
  }
  if (card.emails.length > NAMED) made.append(el("p", "quiet", `and ${card.emails.length - NAMED} more`));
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
        await ask("POST", `/api/chats/${chat.id}/card`, { card: id, approve });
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

function showDraft(draft) {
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

// ---- files to ask about ----

let files = [];
let uploads = new Set();
/** Pictures bigger than this go smaller, as the models see no more of them. */
const PICTURE_BYTES = 1_500_000;
const PICTURE_EDGE = 2_000;
const MAX_BYTES = 40 * 1024 * 1024;

/** A photo as the server can read it: iPhones have kinds of their own. */
async function fitting(file) {
  const plain = /^image\/(?:jpeg|png|gif|webp)$/.test(file.type);
  if (!file.type.startsWith("image/") || (plain && file.size <= PICTURE_BYTES)) return file;
  try {
    const picture = await createImageBitmap(file);
    const by = Math.min(1, PICTURE_EDGE / Math.max(picture.width, picture.height));
    const canvas = Object.assign(el("canvas"), {
      width: Math.round(picture.width * by),
      height: Math.round(picture.height * by),
    });
    canvas.getContext("2d").drawImage(picture, 0, 0, canvas.width, canvas.height);
    picture.close();
    const smaller = await new Promise((done) => canvas.toBlob(done, "image/jpeg", 0.85));
    return smaller ? new File([smaller], file.name.replace(/\.[^.]*$/, "") + ".jpg", { type: smaller.type }) : file;
  } catch {
    // The server says it if it can't read it.
    return file;
  }
}

function attach(chosen) {
  for (const data of chosen) {
    if (data.size > MAX_BYTES) {
      problem(new Error(`${data.name} is too big. The assistant reads files up to 40 MB.`));
      continue;
    }
    const file = { kind: "upload", name: data.name || "Photo.jpg", size: data.size, data };
    if (data.type.startsWith("image/")) file.picture = URL.createObjectURL(data);
    files.push(file);
    bring(file);
  }
  showFiles();
}

/** Takes a file to the server. */
function bring(file) {
  file.failed = false;
  const going = fitting(file.data)
    .then((fits) => {
      file.name = fits.name || file.name;
      return upload(fits, (done) => file.note?.(`${Math.round(done * 100)}%`));
    })
    .then(
      (path) => {
        file.path = path;
        file.note?.(size(file.size));
      },
      (error) => {
        file.failed = true;
        file.note?.("Tap to try again");
        if (files.includes(file)) problem(error);
      },
    );
  uploads.add(going);
  going.finally(() => uploads.delete(going));
}

function showFiles() {
  $("asker-files").replaceChildren(
    ...files.map((file) => {
      const note = el("span", "quiet", file.path || file.kind === "email" ? size(file.size) : "0%");
      file.note = (text) => (note.textContent = text);
      if (file.failed) file.note("Tap to try again");
      const picture = file.picture && Object.assign(el("img"), { src: file.picture, alt: "" });
      const remove = el("button", "", icon("close"));
      remove.type = "button";
      remove.ariaLabel = `Remove ${file.name}`;
      remove.addEventListener("click", (e) => {
        e.stopPropagation();
        files = files.filter((other) => other !== file);
        showFiles();
      });
      const row = el("div", "file", picture || icon("clip"), el("span", "name", file.name), note, remove);
      row.addEventListener("click", () => file.failed && bring(file));
      return row;
    }),
  );
  $("asker-files").hidden = !files.length;
  showWorking();
}

acts($("asker-attach"), "click", async () => {
  const there = (about?.files ?? []).filter((f) => !files.some((had) => had.email === f.email && had.index === f.index));
  if (!there.length) return $("asker-pick").click();
  const chosen = await sheet("Ask about a file", [
    ...there.map((file) => ({ label: file.name || "Attachment", value: file, icon: "clip", detail: size(file.size) })),
    { label: "Another file or photo", value: "pick", icon: "camera" },
  ]);
  if (chosen === "pick") return $("asker-pick").click();
  if (!chosen) return;
  const { name, size: bytes, mime, email, index } = chosen;
  files.push({ kind: "email", name: name || "Attachment", size: bytes, mime, email, index });
  showFiles();
});
$("asker-pick").addEventListener("change", () => {
  attach($("asker-pick").files);
  $("asker-pick").value = "";
});
$("question").addEventListener("paste", (e) => {
  if (!e.clipboardData.files.length || e.clipboardData.getData("text/plain")) return;
  e.preventDefault();
  attach(e.clipboardData.files);
});

// ---- the chats there were ----

$("chat-new").addEventListener("click", () => {
  newChat();
  scrollTo(0, 0);
});

/** Goes back to the assistant, from the list of chats. */
let back;
export const onChat = (go) => (back = go);

export async function showChats() {
  const chats = await ask("GET", "/api/chats");
  if (!chats.length) {
    return $("chats").replaceChildren(el("div", "empty", icon("history"), el("p", "", "No chats yet")));
  }
  const slots = chats.map(({ id, title, updated }) => {
    const remove = el("button", "remove", icon("delete"));
    remove.ariaLabel = `Delete “${title}”`;
    const row = el("button", "mail", el("span", "said", el("span", "subject", title), el("span", "snippet", when(updated))));
    const slot = el("div", "slot", row, remove);
    slot.dataset.chat = id;
    acts(row, "click", async () => {
      await openChat(id);
      back();
    });
    acts(remove, "click", async () => {
      const sure = await sheet("Delete this chat?", [{ label: "Delete it", value: true, icon: "delete", danger: true }], { note: title });
      if (sure) await forget(slot);
    });
    return slot;
  });
  $("chats").replaceChildren(el("div", "card rows", ...slots));
}

async function forget(slot, side) {
  const { chat: id } = slot.dataset;
  await ask("DELETE", `/api/chats/${id}`);
  if (chat.id === id) newChat();
  await leave(slot, side);
  slot.remove();
  if (!$("chats").querySelector(".slot")) await showChats();
}

rowGestures($("chats"), {
  offers: () => [{ name: "delete", label: "Delete", icon: "delete" }],
  act: async (slot, action, side) => {
    try {
      await forget(slot, side);
      return true;
    } catch (error) {
      problem(error);
      return false;
    }
  },
  held: (slot) => slot.querySelector(".remove").click(),
});
