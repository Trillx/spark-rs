// The composer: a message being written, answered or picked up from Drafts.
// It's kept on the phone as it's typed, as phones close apps they need the
// memory of, and goes to Drafts when it's left unsent.
import { bringUpToDate, perform, say, toast } from "./actions.js";
import { entryFor, isAddress, parseEntry, splitAddresses } from "./addresses.js";
import { showBody } from "./body.js";
import { $, acts, ask, avatar, byWhen, el, icon, pref, problem, setPref, size, upload } from "./common.js";
import { askLater, askReminder, remindSent } from "./later.js";
import { askedAt, onPolish, polish, resetPolish, typed, unpolished } from "./polish.js";
import { conversationOf, refreshMail } from "./reader.js";
import { sheet } from "./sheet.js";
import { askTemplate, blanksIn, fillBlank, sureOfBlanks } from "./templates.js";

const TITLES = { compose: "New message", reply: "Reply", replyAll: "Reply all", forward: "Forward", draft: "Draft" };
/** What opens the composer, by its address in the app. */
export const WRITES = /^(?:(compose)(?:-(.+))?|(reply|replyAll|forward|draft)-(\d+))$/;

/** What mail servers take in one email. */
const MAX_BYTES = 25 * 1024 * 1024;

/** The message in the composer: its address, the key it's sent by, its draft, and how that was to begin with. */
let message;
/** Leaves the composer. */
let leave;
export const onClose = (go) => (leave = go);

// ---- the copy on the phone ----

const KEPT = "writing";

export function unfinished() {
  try {
    return JSON.parse(localStorage.getItem(KEPT)) ?? undefined;
  } catch {
    return undefined;
  }
}

const forget = () => localStorage.removeItem(KEPT);

function keep({ address, key, draft, was, problem: why }) {
  try {
    localStorage.setItem(KEPT, JSON.stringify({ address, key, draft, was, problem: why }));
  } catch {
    // Too big for the phone to keep: it's still on the screen.
  }
}

let keeping;

/** Something in the message changed. */
function changed() {
  clearTimeout(keeping);
  keeping = setTimeout(keepNow, 300);
}

function keepNow() {
  clearTimeout(keeping);
  if (!message?.was) return;
  read();
  keep(message);
}
document.addEventListener("visibilitychange", () => document.hidden && keepNow());

// ---- opening and leaving ----

/** Opens the composer for `address`, or the message left there. */
export async function openComposer(address) {
  if (message?.address === address) return;
  const wanted = askedAt(address);
  await leaveComposer();
  const [, , to, kind = "compose", id] = WRITES.exec(address);
  const opened = (message = { address, key: crypto.randomUUID() });
  showTitle();
  $("compose").inert = true;
  clear();
  try {
    await sending;
    const kept = unfinished();
    if (kept && kept.address !== address) {
      await saveDraft(kept);
      forget();
    }
    if (kept?.address === address) Object.assign(message, kept);
    else message.draft = await start(kind, id && Number(id), to && decodeURIComponent(to));
    if (message !== opened) return;
    show();
    relate(opened).catch(() => {});
    // As the editor has it, which writes HTML its own way.
    read();
    message.was ??= looks(message.draft);
    keep(message);
    $("compose").inert = false;
    if (message.problem) {
      problem(new Error(message.problem));
      delete message.problem;
    }
    if (wanted) {
      if (editor.classList.contains("blank")) polish(wanted).catch(problem);
      else say("You had started this reply already");
    } else if (kind === "draft") $("hold").blur();
    else if (kind.startsWith("reply") || to) $("editor").focus({ preventScroll: true });
    else people.to.input.focus({ preventScroll: true });
  } catch (error) {
    if (message !== opened) return;
    message = undefined;
    $("hold").blur();
    problem(error);
  }
  showSenders().catch(() => {});
}

function showTitle() {
  const kind = message && (WRITES.exec(message.address)[3] ?? "compose");
  $("writing").textContent = TITLES[kind] ?? "";
}

/** What the message starts as. */
async function start(kind, id, to) {
  const account = Number(localStorage.getItem("account") || pref("from")) || undefined;
  let date;
  if (kind === "forward") {
    const { emails } = await conversationOf(id);
    const at = emails.find((e) => e.id === id)?.at;
    date = at && new Date(at).toLocaleString(undefined, { dateStyle: "full", timeStyle: "short" });
  }
  const draft = await ask("POST", "/api/write", { start: id ? { [kind]: id } : "new", account, date });
  if (to) draft.to = to;
  return draft;
}

/** Notes which email a message answers or passes on, for AI to go by. */
async function relate(opened) {
  const forwarded = /^forward-(\d+)$/.exec(opened.address);
  const { replyTo } = opened.draft;
  if (forwarded) opened.about = { id: Number(forwarded[1]), relation: "forward" };
  if (forwarded || !replyTo) return;
  opened.about = { id: replyTo, relation: "reply" };
  const { emails } = await conversationOf(replyTo);
  // More to say, after what the user said last.
  if (emails.find((e) => e.id === replyTo)?.own) opened.about.relation = "followUp";
}
onPolish(
  () => ({ account: message.draft.account, about: message.about, signed: !!message.draft.signature }),
  () => {
    blanksIn(editor);
    showEmpty();
    changed();
  },
);

/** What a draft says, to tell if it changed. */
const looks = ({ to, cc, bcc, subject, bodyHtml, attachments, signature, account, remind }) =>
  JSON.stringify([to, cc, bcc, subject, bodyHtml, attachments, signature, account, ...(remind ? [remind] : [])]);

const isEmpty = ({ to, cc, bcc, subject, bodyHtml, quote, attachments }) =>
  ![to, cc, bcc, subject, bodyHtml, quote].some((s) => s?.trim()) && !attachments.length;

/** The view changed, by a swipe back maybe: what was being written goes to Drafts. */
export async function leaveComposer() {
  if (!message) return;
  const left = finish();
  if (!left.was || (left.was === looks(left.draft) && !left.uploads.length)) return forget();
  try {
    const id = await saveDraft(left);
    forget();
    toast("Saved in Drafts", { label: "Open", act: () => void (location.hash = `draft-${id}`) });
    await bringUpToDate();
  } catch (error) {
    problem(new Error(`Your message is only on this phone for now. ${error.message}`));
  }
}

/** Takes the message out of the composer, as it is now. */
function finish() {
  keepNow();
  resetPolish();
  hideSuggestions();
  const left = { ...message, files, uploads: [...uploads] };
  message = undefined;
  return left;
}

/** Puts a message in Drafts, once its files are on the server. Resolves to its id there. */
async function saveDraft({ draft, files: own, uploads: going = [] }) {
  await Promise.allSettled(going);
  const attachments = own ? own.filter(isThere).map(plain) : draft.attachments;
  return (await ask("POST", "/api/drafts", { ...draft, attachments })).id;
}

acts($("close"), "click", async () => {
  if (!message?.was) {
    message = undefined;
    return leave();
  }
  keepNow();
  const { draft, was } = message;
  const empty = isEmpty(draft);
  if (!empty && was !== looks(draft)) {
    const choice = await sheet("Keep this message?", [
      { label: "Save in Drafts", value: "keep", icon: "drafts" },
      { label: "Delete it", value: "delete", icon: "delete", danger: true },
    ]);
    if (!choice) return;
    if (choice === "keep") return leave();
    message.dropped = true;
  }
  if ((empty || message.dropped) && draft.draftId) await ask("DELETE", `/api/drafts/${draft.draftId}`);
  resetPolish();
  message = undefined;
  forget();
  await leave();
  await bringUpToDate();
});

// ---- sending ----

const MENTIONS =
  /\b(?:i(?:['’]ve| have)? attach(?:ed)?|i['’]m attaching|(?:is|are|see|find|the) attached|attached (?:is|are|you))\b/i;

/** Asks about what may have been forgotten. */
async function sure() {
  const { subject, attachments } = message.draft;
  const anyway = [{ label: "Send anyway", value: true, icon: "sent" }];
  if (!(await sureOfBlanks(editor))) return false;
  if (!subject.trim() && !(await sheet("Send it without a subject?", anyway))) {
    $("subject").focus();
    return false;
  }
  if (attachments.length || !MENTIONS.test(editor.innerText)) return true;
  return !!(await sheet("Send it without an attachment?", anyway, { note: "Your message mentions one." }));
}

/** Has a message on its way to the server, which the next one waits for. */
let sending;

async function send(later) {
  for (const field of Object.values(people)) field.commit();
  if (Object.values(people).every((field) => !field.entries.length)) {
    people.to.input.focus();
    throw new Error("Add who it's to.");
  }
  if (uploads.size) {
    $("writing").textContent = "Uploading…";
    await Promise.allSettled(uploads);
    showTitle();
    if (!message) return;
  }
  if (files.some((file) => file.failed)) throw new Error("A file didn't upload. Tap it to try again, or remove it.");
  read();
  if (!(await sure())) return;
  const sent = finish();
  await leave();
  await (sending = deliver(sent, later));
}

/** How long after it goes out to see if a mail server refused it. */
const REFUSED_MS = 4_000;

async function deliver(sent, later) {
  const draft = { ...sent.draft, sendAt: 0, sendLater: later && { key: "custom", at: later } };
  const undo = Number(pref("undo")) * 1000;
  try {
    const { id } = await ask("POST", "/api/send", { draft, undo, key: sent.key });
    forget();
    if (id === null) return say("It was sent already");
    const done = !later && pref("afterReply") === "done" && draft.replyTo;
    if (done) await perform([draft.replyTo], "done", { quiet: true });
    toast(later ? `Goes ${byWhen(later)}` : "Sending…", {
      act: () => takeBack(id, sent, done),
      ms: later ? undefined : undo,
    });
    if (!later) setTimeout(bringUpToDate, undo + REFUSED_MS);
    await Promise.all([bringUpToDate(), refreshMail()]);
  } catch (error) {
    reopen({ ...sent, problem: error.message });
  }
}

/** Undo: brings the message back, if it hasn't gone out. */
async function takeBack(id, sent, done) {
  const { undone } = await ask("POST", `/api/outbox/${id}/undo`);
  if (!undone) throw new Error("It has been sent already.");
  if (done) await perform([sent.draft.replyTo], "inbox", { quiet: true });
  reopen(sent);
}

/** Opens the composer with what the AI Assistant wrote, to be read over and sent. */
export async function writeDraft({ account, to, cc, subject, body, replyTo }) {
  const kept = unfinished();
  if (kept) {
    await saveDraft(kept);
    forget();
  }
  const draft = await ask("POST", "/api/write", { start: replyTo ? { reply: replyTo } : "new", account });
  Object.assign(draft, { to, cc, subject, body, bodyHtml: undefined });
  const address = replyTo ? `reply-${replyTo}` : "compose";
  // Left unsent, it goes to Drafts as something the user wrote does.
  reopen({ address, key: crypto.randomUUID(), draft, was: "nothing" });
}

function reopen(sent) {
  keep(sent);
  location.hash = sent.address;
}

acts($("send"), "click", () => send());
acts($("later"), "click", async () => {
  const others = [{ label: "Remind me if nobody replies…", value: "remind", icon: "remind" }];
  const at = await askLater("Send later", { others });
  if (at === "remind") await askRemind();
  else if (at) await send(at);
});

// ---- a reminder ----

async function askRemind() {
  const chosen = await askReminder(message.draft.remind, "Only if nobody replies");
  if (chosen) setRemind(chosen.at ? chosen : undefined);
}

/** Has the message come back once it's sent, or not. */
function setRemind(remind) {
  message.draft.remind = remind;
  showRemind();
  changed();
}

function showRemind() {
  const { remind } = message.draft;
  $("remind").classList.toggle("on", !!remind);
  $("remind").querySelector(".name").textContent = remind ? remindSent(remind) : "Remind me if nobody replies";
  $("no-remind").hidden = !remind;
}
acts($("remind").firstElementChild, "click", askRemind);
acts($("no-remind"), "click", () => setRemind());

// ---- who it's to ----

/** A field of people: those chosen, each on a chip, and one being typed. */
class People {
  constructor(name, label) {
    this.name = name;
    this.entries = [];
    this.input = Object.assign(el("input"), {
      type: "text",
      inputMode: "email",
      enterKeyHint: "next",
      autocomplete: "off",
      autocapitalize: "off",
      spellcheck: false,
      ariaLabel: label,
    });
    this.input.setAttribute("autocorrect", "off");
    this.chips = el("div", "chips", this.input);
    this.row = $(name);
    this.row.append(el("span", "quiet", label), this.chips);
    this.row.addEventListener("click", (e) => e.target === this.row || e.target === this.chips ? this.input.focus() : 0);
    this.input.addEventListener("input", () => this.typed());
    this.input.addEventListener("keydown", (e) => this.key(e));
    this.input.addEventListener("focus", () => suggest(this));
    // Not at once: it may be a tap on a suggestion.
    this.input.addEventListener("blur", () => {
      this.leaving = setTimeout(() => {
        this.commit();
        hideSuggestions(this);
      }, 200);
    });
  }

  get text() {
    return [...this.entries, this.input.value.trim()].filter(Boolean).join(", ");
  }

  set(text) {
    this.entries = splitAddresses(text ?? "");
    this.input.value = "";
    this.draw();
    if (this.entries.length) this.row.hidden = false;
  }

  draw() {
    const chip = (entry, i) => {
      const { name, address } = parseEntry(entry);
      const made = el("button", isAddress(address) ? "person" : "person bad", name || address);
      made.type = "button";
      made.addEventListener("click", () => this.ask(i).catch(problem));
      return made;
    };
    this.chips.replaceChildren(...this.entries.map(chip), this.input);
  }

  /** What to do with the one that was tapped. */
  async ask(i) {
    const entry = this.entries[i];
    const { name, address } = parseEntry(entry);
    const others = Object.values(people).filter((field) => field !== this);
    const chosen = await sheet(
      name || address,
      [
        ...others.map((field) => ({ label: `Move to ${LABELS[field.name]}`, value: field, icon: "people" })),
        { label: "Edit", value: "edit", icon: "compose" },
        { label: "Remove", value: "remove", icon: "close", danger: true },
      ],
      { note: name && address },
    );
    if (!chosen) return;
    this.entries.splice(i, 1);
    this.draw();
    if (chosen === "edit") {
      this.commit();
      this.input.value = address;
      this.input.focus();
    } else if (chosen !== "remove") {
      chosen.row.hidden = false;
      chosen.add(entry);
    }
    changed();
  }

  add(...entries) {
    const has = new Set(this.entries.map((e) => parseEntry(e).address.toLowerCase()));
    this.entries.push(...entries.filter((e) => !has.has(parseEntry(e).address.toLowerCase())));
    this.draw();
    changed();
  }

  /** What's typed is an entry of its own from here on. */
  commit() {
    const typed = splitAddresses(this.input.value);
    this.input.value = "";
    if (typed.length) this.add(...typed);
  }

  typed() {
    const { value } = this.input;
    // A space ends an address as a comma does; in a name it doesn't.
    if (/[,;\n]/.test(value) || (/\s$/.test(value) && isAddress(value.trim()))) {
      this.commit();
      this.input.focus();
    }
    changed();
    suggest(this);
  }

  key(e) {
    if (e.key === "Backspace" && !this.input.value && this.entries.length) {
      this.entries.pop();
      this.draw();
      this.input.focus();
      changed();
    }
    if (e.key !== "Enter") return;
    e.preventDefault();
    this.enter();
  }

  async enter() {
    const typed = this.input.value.trim();
    if (!typed) return void $("subject").focus();
    if (!isAddress(typed)) {
      // The people for all that's typed, not for a letter less.
      await coming;
      if (this.input.value.trim() !== typed) return;
    }
    const first = suggestedFor === this && suggested[0];
    if (first && !isAddress(typed)) this.choose(first);
    else this.commit();
    suggest(this);
  }

  choose(person) {
    clearTimeout(this.leaving);
    this.input.value = "";
    this.add(entryFor(person));
    this.input.focus();
  }
}

const LABELS = { to: "To", cc: "Cc", bcc: "Bcc" };
const people = Object.fromEntries(Object.entries(LABELS).map(([name, label]) => [name, new People(name, label)]));

const copies = el("button", "copies", "Cc/Bcc");
copies.type = "button";
copies.addEventListener("click", () => {
  for (const name of ["cc", "bcc"]) people[name].row.hidden = false;
  copies.hidden = true;
  people.cc.input.focus();
});
people.to.row.append(copies);

/** The people offered for the field being typed in. */
let suggested = [];
let suggestedFor;
let asking = 0;
/** The latest ones asked for. */
let coming;

const suggest = (field) => (coming = offer(field));

async function offer(field) {
  const turn = ++asking;
  const q = field.input.value.trim();
  if (!q && field.entries.length) return hideSuggestions();
  const found = await ask("GET", `/api/people?q=${encodeURIComponent(q)}`).catch(() => []);
  if (turn !== asking || document.activeElement !== field.input) return;
  const has = new Set(
    Object.values(people).flatMap((f) => f.entries.map((e) => parseEntry(e).address.toLowerCase())),
  );
  suggested = found.filter(({ address }) => !has.has(address.toLowerCase())).slice(0, 6);
  suggestedFor = field;
  const rows = suggested.map((person) => {
    const { name, address } = person;
    const names = el("span", "name", el("strong", "", name || address), name && el("span", "quiet", address));
    const made = el("button", "choice", avatar(name || address, address.toLowerCase()), names);
    made.type = "button";
    // The field keeps the keyboard.
    made.addEventListener("pointerdown", (e) => e.preventDefault());
    made.addEventListener("mousedown", (e) => e.preventDefault());
    made.addEventListener("click", () => {
      field.choose(person);
      suggest(field);
    });
    return made;
  });
  $("suggestions").replaceChildren(...rows);
  $("suggestions").hidden = !rows.length;
  field.row.after($("suggestions"));
}

function hideSuggestions(field) {
  if (field && field !== suggestedFor) return;
  asking++;
  suggested = [];
  $("suggestions").hidden = true;
}

// ---- who it's from ----

let senders;

/** Shows the accounts to send from, and has the signatures ready. */
async function showSenders() {
  senders = await ask("GET", "/api/senders");
  if (!message?.draft) return;
  $("from").replaceChildren(...senders.accounts.map((a) => new Option(`${a.label} (${a.email})`, a.id)));
  $("from").value = message.draft.account;
  $("from").parentElement.hidden = senders.accounts.length < 2;
}

$("from").addEventListener("change", () => {
  const { draft } = message;
  draft.account = Number($("from").value);
  setPref("from", draft.account);
  // Unless it goes without one.
  if (draft.signature) sign(senders.accounts.find((a) => a.id === draft.account).signature);
  changed();
});

/** Signs the message with saved signature `id`, or none. */
function sign(id) {
  const chosen = senders.signatures.find((s) => s.id === id);
  message.draft.signature = chosen?.html;
  message.draft.signatureId = chosen?.id;
  showSignature();
  changed();
}

function showSignature() {
  $("signed").replaceChildren();
  const { signature } = message.draft;
  if (signature) showBody($("signed"), undefined, { html: signature });
}

async function askSignature() {
  if (!senders) await showSenders();
  if (!senders.signatures.length) {
    throw new Error("You have no signatures yet. Make one in spark-rs on your computer.");
  }
  const { signatureId, signature } = message.draft;
  const chosen = await sheet("Signature", [
    ...senders.signatures.map(({ id, text }) => {
      const label = text.split("\n").find((line) => line.trim())?.trim() ?? "[Image]";
      return { label, value: id, icon: "signature", on: signature && id === signatureId };
    }),
    { label: "None", value: null, icon: "close", on: !signature },
  ]);
  if (chosen !== undefined) sign(chosen);
}

// ---- what it says ----

const editor = $("editor");

const showEmpty = () =>
  editor.classList.toggle("blank", !editor.textContent.trim() && !editor.querySelector("img, li"));

editor.addEventListener("input", () => {
  showEmpty();
  typed();
  changed();
  showCaret();
});
$("subject").addEventListener("input", changed);
$("subject").addEventListener("keydown", (e) => {
  if (e.key !== "Enter") return;
  e.preventDefault();
  editor.focus();
});

// Files pasted in are attached; text comes in without the looks it had.
editor.addEventListener("paste", (e) => {
  const { files: pasted } = e.clipboardData;
  const text = e.clipboardData.getData("text/plain");
  if (!pasted.length && !text) return;
  e.preventDefault();
  if (pasted.length) attach(pasted);
  else document.execCommand("insertText", false, text);
});

/** Scrolls what's being typed out from under the bar over the keyboard. */
function showCaret() {
  const selection = getSelection();
  if (!selection.rangeCount || !editor.contains(selection.focusNode)) return;
  let { bottom } = selection.getRangeAt(0).getBoundingClientRect();
  if (!bottom) {
    const { focusNode } = selection;
    bottom = (focusNode.nodeType === 1 ? focusNode : focusNode.parentElement).getBoundingClientRect().bottom;
  }
  const under = bottom + 16 - $("bars").getBoundingClientRect().top;
  if (under > 0) scrollBy(0, under);
}

const FORMATS = { bold: "bold", italic: "italic", underline: "underline", bullets: "insertUnorderedList" };

for (const button of $("formats").children) {
  const { does } = button.dataset;
  // The editor keeps its selection, and the keyboard.
  button.addEventListener("pointerdown", (e) => e.preventDefault());
  button.addEventListener("mousedown", (e) => e.preventDefault());
  if (does in FORMATS) {
    button.addEventListener("click", () => {
      if (document.activeElement !== editor) editor.focus();
      document.execCommand(FORMATS[does]);
      showFormats();
      changed();
    });
  }
}
acts($("formats").querySelector('[data-does="attach"]'), "click", () => $("pick-files").click());
acts($("formats").querySelector('[data-does="signature"]'), "click", askSignature);
/** Where the caret is in the message, to go back to: a sheet takes it away. */
function caret() {
  const selection = getSelection();
  const range = selection.rangeCount && editor.contains(selection.focusNode) && selection.getRangeAt(0).cloneRange();
  return () => {
    editor.focus();
    if (!range) return;
    selection.removeAllRanges();
    selection.addRange(range);
  };
}

acts($("formats").querySelector('[data-does="template"]'), "click", async () => {
  if (!senders) await showSenders();
  const back = caret();
  read();
  const { draft } = message;
  const opened = message;
  const [first] = people.to.entries;
  const template = await askTemplate({
    recipient: first && parseEntry(first),
    mine: senders.accounts.find((a) => a.id === draft.account)?.name ?? "",
    written: draft.bodyHtml && { subject: draft.subject, html: draft.bodyHtml },
  });
  if (!template || message !== opened) return;
  back();
  document.execCommand("insertHTML", false, template.html);
  if (!$("subject").value.trim()) $("subject").value = template.subject;
  blanksIn(editor);
  showEmpty();
  changed();
});
editor.addEventListener("click", async (e) => {
  if (!(await fillBlank(e).catch(problem))) return;
  showEmpty();
  changed();
});

acts($("formats").querySelector('[data-does="link"]'), "click", async () => {
  const selection = getSelection();
  const back = caret();
  const typed = await sheet("Add a link", [], {
    field: { type: "text", inputMode: "url", autocapitalize: "off", label: "Address", placeholder: "example.com" },
    done: "Add",
  });
  if (!typed?.trim()) return;
  const url = /^(?:https?:\/\/|mailto:|tel:)/i.test(typed.trim()) ? typed.trim() : `https://${typed.trim()}`;
  back();
  if (selection.isCollapsed) {
    const link = Object.assign(el("a", "", typed.trim()), { href: url });
    document.execCommand("insertHTML", false, `${link.outerHTML}&nbsp;`);
  } else document.execCommand("createLink", false, url);
  changed();
});

function showFormats() {
  const here = document.activeElement === editor;
  for (const button of $("formats").children) {
    const format = FORMATS[button.dataset.does];
    if (format) button.ariaPressed = String(here && document.queryCommandState(format));
  }
}
document.addEventListener("selectionchange", () => message && showFormats());

/** Keeps the bar over the keyboard, which covers the page on iPhones. */
function fit() {
  const { height, offsetTop, scale } = visualViewport;
  const covered = document.documentElement.clientHeight - height - offsetTop;
  // Zoomed in, less of the page shows too.
  const keys = covered > 80 && scale < 1.05;
  const { style } = document.documentElement;
  style.setProperty("--keyboard", `${keys ? covered : 0}px`);
  style.setProperty("--above", `${keys ? Math.max(0, offsetTop) : 0}px`);
}
for (const event of ["resize", "scroll"]) visualViewport?.addEventListener(event, fit);

// ---- its files ----

/** The files on the message: from the phone, or from the email it passes on. */
let files = [];
/** Those still on their way to the server. */
let uploads = new Set();

const total = () => files.reduce((sum, file) => sum + file.size, 0);

/** `name`, or "name 2" and so on: phones call every photo the same. */
function ownName(name) {
  const [, base, ext] = /^(.*?)(\.[^.]*)?$/s.exec(name || "Attachment");
  const taken = new Set(files.map((file) => file.name));
  let own = `${base}${ext ?? ""}`;
  for (let n = 2; taken.has(own); n++) own = `${base} ${n}${ext ?? ""}`;
  return own;
}

function attach(chosen) {
  for (const data of chosen) {
    if (total() + data.size > MAX_BYTES) {
      problem(new Error(`${data.name} is too big: mail servers take up to 25 MB in one email.`));
      break;
    }
    const file = { kind: "file", name: ownName(data.name), size: data.size, data };
    if (data.type.startsWith("image/")) file.picture = URL.createObjectURL(data);
    files.push(file);
    bring(file);
  }
  showFiles();
}

/** Takes a file to the server. */
function bring(file) {
  file.failed = false;
  const mine = uploads;
  const going = upload(file.data, (done) => file.note?.(`${Math.round(done * 100)}%`)).then(
    (path) => {
      file.path = path;
      file.note?.(size(file.size));
      changed();
    },
    (error) => {
      file.failed = true;
      file.note?.("Tap to try again");
      if (files.includes(file)) problem(error);
    },
  );
  mine.add(going);
  going.finally(() => mine.delete(going));
}

const isThere = (file) => file.path || file.kind === "message";

/** A file as a draft has it. */
const plain = ({ kind, path, name, size: bytes, message: from, index }) =>
  kind === "file" ? { kind, path, name, size: bytes } : { kind, message: from, index, name, size: bytes };

function showFiles() {
  $("attached").replaceChildren(
    ...files.map((file) => {
      const note = el("span", "quiet", isThere(file) ? size(file.size) : "0%");
      file.note = (text) => (note.textContent = text);
      if (file.failed) file.note("Tap to try again");
      const picture = file.picture && Object.assign(el("img"), { src: file.picture, alt: "" });
      const remove = el("button", "", icon("close"));
      remove.ariaLabel = `Remove ${file.name}`;
      remove.addEventListener("click", (e) => {
        e.stopPropagation();
        files = files.filter((other) => other !== file);
        showFiles();
        changed();
      });
      const row = el("div", "file", picture || icon("clip"), el("span", "name", file.name), note, remove);
      row.addEventListener("click", () => file.failed && bring(file));
      return row;
    }),
  );
}

$("pick-files").addEventListener("change", () => {
  attach($("pick-files").files);
  $("pick-files").value = "";
});

// ---- all of it ----

function clear() {
  resetPolish();
  for (const file of files) if (file.picture) URL.revokeObjectURL(file.picture);
  files = [];
  uploads = new Set();
  for (const field of Object.values(people)) field.set("");
  people.cc.row.hidden = people.bcc.row.hidden = true;
  copies.hidden = false;
  $("subject").value = "";
  editor.replaceChildren();
  $("quoted").hidden = true;
  $("quoted").open = false;
  for (const part of ["signed", "attached"]) $(part).replaceChildren();
  $("quoted").lastElementChild.replaceChildren();
  showEmpty();
}

/** Puts the message's draft in the composer. */
function show() {
  const { draft } = message;
  for (const [name, field] of Object.entries(people)) field.set(draft[name]);
  copies.hidden = !!(draft.cc || draft.bcc);
  if (copies.hidden) people.cc.row.hidden = people.bcc.row.hidden = false;
  $("subject").value = draft.subject;
  if (draft.bodyHtml) editor.innerHTML = draft.bodyHtml;
  else editor.replaceChildren(...(draft.body ? draft.body.split("\n").map((line) => el("div", "", line || el("br"))) : []));
  blanksIn(editor);
  files = draft.attachments.map((file) => ({ ...file }));
  showFiles();
  showSignature();
  showRemind();
  $("quoted").hidden = !(draft.quote || draft.replyTo);
  $("quoted").firstElementChild.textContent = draft.quote ? "Forwarded email" : "Email you're answering";
  showEmpty();
}

$("quoted").addEventListener("toggle", async () => {
  const box = $("quoted").lastElementChild;
  if (!$("quoted").open || box.hasChildNodes() || !message) return;
  const { quote, replyTo } = message.draft;
  if (quote) return box.append(el("div", "text", quote));
  try {
    showBody(box, replyTo, await ask("GET", `/api/mail/${replyTo}/body`));
  } catch (error) {
    box.append(el("p", "bad", error.message));
  }
});

/** Takes the draft from what the composer shows. */
function read() {
  const { draft } = message;
  for (const [name, field] of Object.entries(people)) draft[name] = field.text;
  draft.subject = $("subject").value;
  const { html } = unpolished() || { html: editor.classList.contains("blank") ? "" : editor.innerHTML };
  draft.bodyHtml = html || undefined;
  draft.body = "";
  draft.attachments = files.filter(isThere).map(plain);
}
document.execCommand("defaultParagraphSeparator", false, "div");
