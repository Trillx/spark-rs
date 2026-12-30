// The reader: one conversation, and what's done with it.
import { ACTIONS, bringUpToDate, decide, leaving, perform } from "./actions.js";
import { showBody } from "./body.js";
import { $, acts, ask, avatar, download, el, icon, pref, problem, when } from "./common.js";
import { copyCode, inOrder, known, leaves, redraw, toolButton } from "./list.js";
import { sheet } from "./sheet.js";

/** How many conversations and bodies are kept to show again at once. */
const KEPT = 60;
const conversations = new Map();
const bodies = new Map();

function keep(map, id, value) {
  map.delete(id);
  map.set(id, value);
  if (map.size > KEPT) map.delete(map.keys().next().value);
  return value;
}

/** The body of email `id`, asked for once. */
function bodyOf(id) {
  const kept = bodies.get(id);
  if (kept) return kept;
  const asked = keep(bodies, id, ask("GET", `/api/mail/${id}/body`));
  asked.catch(() => bodies.delete(id));
  return asked;
}

const fetchMail = async (id) => keep(conversations, id, await ask("GET", `/api/mail/${id}`));

/** Which of a conversation's emails open with it: the unread ones on, or the newest. */
function opensFrom(emails) {
  const unread = emails.findIndex((e) => e.unread);
  return unread < 0 ? emails.length - 1 : unread;
}

/** Gets what a tap on the row of `id` is about to show. */
export function prefetch(id) {
  if (conversations.has(id)) return;
  fetchMail(id)
    .then(({ emails }) => bodyOf(emails[opensFrom(emails)].id))
    .catch(() => {});
}

/** The conversation in the reader, by the email it was opened with. */
let opened;
let mail;
/** The list's conversations as they were when the first was opened: read ones move. */
let order = [];
/** Goes back to the list, or on to another conversation. */
let go;
export const onLeave = (to) => (go = to);

/** Shows the conversation of email `id`, and marks it read. */
export async function openMail(id) {
  clear();
  opened = id;
  if (!order.includes(id)) order = inOrder();
  showWay();
  const kept = conversations.get(id);
  const row = known.get(id);
  if (kept) show(id, kept);
  else if (row) {
    const waits = el("div", "card email", el("p", "quiet waits", "Loading…"));
    $("emails").replaceChildren(el("h2", "", row.subject || "No subject"), waits);
  }
  try {
    const fresh = await fetchMail(id);
    if (opened !== id) return;
    const ids = ({ emails }) => String(emails.map((e) => e.id));
    if (kept && ids(kept) === ids(fresh)) {
      mail = fresh;
      showTools();
    } else show(id, fresh);
    if (fresh.emails.some((e) => e.unread)) markRead(id);
  } catch (error) {
    if (opened === id && !kept) $("emails").replaceChildren(...failed(error, () => openMail(id)));
  }
}

async function markRead(id) {
  try {
    await ask("POST", "/api/mail", { ids: [id], change: "read" });
    for (const email of conversations.get(id)?.emails ?? []) email.unread = false;
    // For the list to be right by the way back.
    await bringUpToDate();
  } catch (error) {
    problem(error);
  }
}

function show(id, conversation) {
  mail = conversation;
  const { emails } = mail;
  const from = opensFrom(emails);
  const made = emails.map((e, i) => emailSection(e, i >= from || e.id === id));
  $("emails").replaceChildren(el("h2", "", mail.subject || "No subject"), ...made);
  // Many read ones before it fold into one line.
  const folded = made.slice(1, from - 1).filter((e) => !e.open);
  if (folded.length > 1) {
    const all = el("button", "more", `Show ${folded.length} earlier emails`);
    for (const e of folded) e.hidden = true;
    all.addEventListener("click", () => {
      for (const e of folded) e.hidden = false;
      all.remove();
    });
    folded[0].before(all);
  }
  showTools();
}

export function closeMail() {
  clear();
  order = [];
}

function clear() {
  opened = mail = undefined;
  $("emails").replaceChildren();
  $("tools").replaceChildren();
}

/** What went wrong, and a button to try again. */
function failed(error, retry) {
  const again = el("button", "", "Try again");
  again.addEventListener("click", retry);
  return [el("p", "bad", error.message), again];
}

function emailSection(email, open) {
  const inside = el("div", "inside");
  const summary = el(
    "summary",
    "",
    avatar(email.from, email.address.toLowerCase()),
    el(
      "span",
      "said",
      el("span", "who", el("strong", "", email.from || "No sender"), el("time", "", when(email.at))),
      el("span", "snippet", email.snippet),
      el("span", "quiet address", email.address),
    ),
  );
  const made = el("details", "card email", summary, inside);
  made.addEventListener("toggle", () => {
    if (made.open && !inside.hasChildNodes()) fill(inside, email);
  });
  made.open = open;
  return made;
}

/** Puts an email's addresses, body and attachments in `inside`. */
async function fill(inside, email) {
  inside.replaceChildren(el("p", "quiet", "Loading…"));
  try {
    const body = await bodyOf(email.id);
    const addresses = [];
    if (body.to.length) addresses.push(`To ${body.to.join(", ")}`);
    if (body.cc.length) addresses.push(`Cc ${body.cc.join(", ")}`);
    const code = email.code && el("button", "code", icon("copy"), `Copy ${email.code}`);
    code?.addEventListener("click", () => copyCode(email.code));
    inside.replaceChildren(
      ...[addresses.length && el("p", "quiet addresses", addresses.join("\n")), code].filter(Boolean),
    );
    showBody(inside, email.id, body);
    inside.append(...body.files.map((file, i) => fileButton(email.id, file, i)));
  } catch (error) {
    inside.replaceChildren(...failed(error, () => fill(inside, email)));
  }
}

function size(bytes) {
  if (bytes < 1_000_000) return `${Math.max(1, Math.round(bytes / 1000))} KB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** An attachment. Phones open and save it from their share sheet, which they
 * show only right after a tap: a slow download needs another. */
function fileButton(id, { name, mime, size: bytes }, index) {
  const note = el("span", "quiet", size(bytes));
  const button = el("button", "file", icon("clip"), el("span", "name", name || "Attachment"), note);
  let file;
  acts(button, "click", async () => {
    if (!file) {
      note.textContent = "Downloading…";
      try {
        const blob = await download(`/api/mail/${id}/files/${index}`);
        file = new File([blob], name || "Attachment", { type: mime });
      } finally {
        note.textContent = size(bytes);
      }
    }
    if (matchMedia("(pointer: coarse)").matches && navigator.canShare?.({ files: [file] })) {
      try {
        await navigator.share({ files: [file] });
      } catch (error) {
        if (error.name === "NotAllowedError") note.textContent = "Tap again to open";
        else if (error.name !== "AbortError") throw error;
      }
      return;
    }
    const link = el("a");
    link.href = URL.createObjectURL(file);
    link.download = file.name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
  });
  return button;
}

/** The conversations before and after the one that's open, in the list it's from. */
function around() {
  const at = order.indexOf(opened);
  return at < 0 ? [] : [order[at - 1], order[at + 1]];
}

function showWay() {
  const [before, after] = around();
  $("newer").disabled = before === undefined;
  $("older").disabled = after === undefined;
}
$("newer").addEventListener("click", () => go(around()[0]));
$("older").addEventListener("click", () => go(around()[1]));

function showTools() {
  const { state } = mail;
  const done = state === "done" ? "inbox" : "done";
  const erase = state === "deleted" ? "inbox" : "delete";
  $("tools").replaceChildren(
    ...[done, erase, "snooze", mail.pinned ? "unpin" : "pin"].map((action) =>
      toolButton(action, () => actOn(action)),
    ),
    toolButton("more", async () => {
      const action = await sheet(mail.subject || "No subject", [
        { label: "Mark unread", value: "unread", icon: "unread" },
        state !== "aside" && { label: "Set Aside", value: "aside", icon: "aside" },
        { label: "Move to a folder…", value: "move", icon: "move" },
        mail.muted
          ? { label: "Unmute", value: "unmute", icon: "unmute" }
          : { label: "Mute", value: "mute", icon: "mute", detail: "No more notifications" },
        !["inbox", "done", "deleted"].includes(state) && { label: "Move to Inbox", value: "inbox", icon: "inbox" },
      ]);
      if (action) await actOn(action);
    }),
  );
}

/** Does `action` to the open conversation, which most of them put away. */
async function actOn(action) {
  const id = opened;
  const change = await decide(action, [mail.account]);
  if (change === undefined || opened !== id) return;
  const { told } = ACTIONS[action];
  if (action === "mute" || !(told || action === "unread")) {
    if (!(await perform([id], change)) || opened !== id) return;
    await fetchMail(id).then((fresh) => (mail = fresh));
    return showTools();
  }
  conversations.delete(id);
  const [, after] = around();
  if (leaves(action)) {
    leaving.add(id);
    order = order.filter((other) => other !== id);
  }
  // The answer comes while the list, or the next one, shows.
  perform([id], change);
  redraw();
  go(told && pref("after") === "next" ? after : undefined);
}
