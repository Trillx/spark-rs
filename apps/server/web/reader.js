// The reader: one conversation, and what's done with it.
import { ACTIONS, bringUpToDate, decide, leaving, perform, remind } from "./actions.js";
import { showBody } from "./body.js";
import { $, acts, ask, avatar, download, el, holdKeys, icon, pref, problem, server, size, when, writes } from "./common.js";
import { inviteCard } from "./invite.js";
import { remindText } from "./later.js";
import { copyCode, inOrder, known, leaves, redraw, toolButton } from "./list.js";
import { quickReplies, replyWithAi } from "./polish.js";
import { askBlock, judge, judgeAway, unsubscribe } from "./senders.js";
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
export function bodyOf(id) {
  const kept = bodies.get(id);
  if (kept) return kept;
  const asked = keep(bodies, id, ask("GET", `/api/mail/${id}/body`));
  asked.catch(() => bodies.delete(id));
  return asked;
}

const fetchMail = async (id) => keep(conversations, id, await ask("GET", `/api/mail/${id}`));

/** The conversation of email `id`, as it was last seen if it was. */
export const conversationOf = async (id) =>
  [...conversations.values()].find(({ emails }) => emails.some((e) => e.id === id)) ?? fetchMail(id);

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
    if (kept) update(fresh);
    else show(id, fresh);
    if (fresh.emails.some((e) => e.unread)) markRead(id);
  } catch (error) {
    if (opened === id && !kept) $("emails").replaceChildren(...failed(error, () => openMail(id)));
  }
}

/** Brings the open conversation up to date. */
export async function refreshMail() {
  const id = opened;
  if (id === undefined || !mail) return;
  const fresh = await fetchMail(id);
  if (opened === id) update(fresh);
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
  $("emails").append(el("div", "ends"));
  $("emails").firstElementChild.after(el("div", "reminds"), el("div", "judged"));
  showReminder();
  showSenders();
  showEnds();
  showTools();
}

/** Shows what's new in the open conversation, its other emails left as they are. */
function update(fresh) {
  mail = fresh;
  const sections = new Map();
  for (const section of $("emails").querySelectorAll("[data-email]")) {
    const id = Number(section.dataset.email);
    if (fresh.emails.some((e) => e.id === id)) sections.set(id, section);
    else section.remove();
  }
  let after = $("emails").querySelector(".ends");
  for (const email of fresh.emails.toReversed()) {
    const section = sections.get(email.id) ?? emailSection(email, true);
    if (!section.isConnected) after.before(section);
    after = section;
  }
  showReminder();
  showSenders();
  showEnds();
  showTools();
}

/** Shows the conversation's reminder, to change it. */
function showReminder() {
  const { reminder } = mail;
  const made = reminder && el("button", reminder.due ? "reminder due" : "reminder", icon("remind"), remindText(reminder));
  if (made) acts(made, "click", askWhen);
  $("emails").querySelector(".reminds").replaceChildren(...(made ? [made] : []));
}

async function askWhen() {
  const id = opened;
  const last = mail.emails.at(-1);
  const unless = last.own ? "Only if nobody replies" : "Only if I haven’t replied";
  if ((await remind([id], mail.reminder, unless)) && opened === id) await refreshMail();
}

/** Asks about the senders who wait to be accepted, over their emails, and says who's blocked. */
function showSenders() {
  const senders = new Map();
  for (const email of mail.emails) if (email.waiting || email.blocked) senders.set(email.address.toLowerCase(), email);
  $("emails").querySelector(".judged").replaceChildren(...[...senders.values()].map(senderCard));
}

function senderCard({ from, address, domain, waiting }) {
  const button = (name, label, mark, act) => {
    const made = el("button", name, icon(mark), label);
    acts(made, "click", act);
    return made;
  };
  const accept = async (who, done) => {
    if (done) return away("accepted", { ...who, done });
    await judge("accepted", who);
    await Promise.all([refreshMail(), bringUpToDate()]);
  };
  const more = el("button", "", icon("more"));
  more.ariaLabel = `More about ${from || address}`;
  acts(more, "click", async () => {
    const act = await sheet(
      from || address,
      [
        { label: "Accept and Done", value: () => accept({ sender: address }, opened), icon: "done" },
        domain && { label: `Accept everyone at ${domain}`, value: () => accept({ domain }), icon: "people" },
        domain && { label: `Block everyone at ${domain}`, value: () => away("blocked", { domain }), icon: "block", danger: true },
      ],
      { note: address },
    );
    await act?.();
  });
  const buttons = waiting
    ? [
        button("accept", "Accept", "newSenders", () => accept({ sender: address })),
        button("block", "Block", "block", () => away("blocked", { sender: address })),
        more,
      ]
    : [button("accept", "Unblock", "newSenders", () => accept({ sender: address }))];
  return el(
    "section",
    "card sender",
    avatar(from, address.toLowerCase()),
    el(
      "div",
      "",
      el("strong", "", from || address),
      el("span", "quiet", address),
      el("span", "quiet", waiting ? "New sender. Do you want their mail?" : "You blocked this sender."),
    ),
    el("div", "screens", ...buttons),
  );
}

/** Blocks senders, or accepts them with the conversation done: it leaves its list, and the reader. */
async function away(decision, who) {
  const id = opened;
  const [, after] = around();
  conversations.clear();
  order = order.filter((other) => other !== id);
  judgeAway([id], decision, who).catch(problem);
  go(pref("after") === "next" ? after : undefined);
}

/** Asks whether to block who wrote `email`, and does. */
async function block(email) {
  const who = await askBlock(email);
  if (who) await away("blocked", who);
}

/** How long until an answer that's on its way out is looked at again. */
const GOING_MS = 3_000;
let looks;

/** Shows what follows the emails: answers on their way out, ones being written, and how to write one. */
function showEnds() {
  const going = mail.going.map(({ text, sent, failed }) =>
    el(
      "section",
      "card going",
      el("p", failed ? "bad" : "quiet", failed ? `Not sent yet: ${failed}` : sent ? "Sent" : "Sending…"),
      el("div", "text", text),
    ),
  );
  const drafts = mail.drafts.map(({ id, snippet }) =>
    writes(`draft-${id}`, "card unsent", el("strong", "", "Draft"), el("span", "snippet", snippet || "Nothing written yet")),
  );
  const last = mail.emails.at(-1);
  const ways = [
    ["reply", "Reply"],
    ["replyAll", "Reply all"],
    ["forward", "Forward"],
  ].map(([kind, label]) => writes(`${kind}-${last.id}`, "answer", icon(kind), label));
  ways[1].hidden = !answers.get(last.id);
  manyOn(last.id).then((many) => (ways[1].hidden = !many));
  const quick = el("div", "offers", ...quickReplies((action) => replyWithAi(last.id, action)));
  quick.hidden = true;
  if (!going.length && !drafts.length) isForReply(last).then((is) => (quick.hidden = !is));
  $("emails").querySelector(".ends").replaceChildren(...going, ...drafts, quick, el("div", "answers", ...ways));
  clearTimeout(looks);
  if (going.length) looks = setTimeout(() => refreshMail().catch(() => {}), GOING_MS);
}

const NO_REPLY = /^(?:no|do-?not)[-_.]?reply|^(?:notifications?|mailer-daemon)@/i;

/** Whether `email` is one people answer, with AI at hand to do it. */
async function isForReply({ id, address, own, waiting, blocked, unsubscribe: list }) {
  if (!server.ai || own || waiting || blocked || list || NO_REPLY.test(address)) return false;
  // An invitation has answers of its own.
  return bodyOf(id).then(({ invite }) => !invite, () => false);
}

/** Whether emails went to several, for Reply all, once that's known. */
const answers = new Map();

async function manyOn(id) {
  const { to, cc } = await bodyOf(id).catch(() => ({ to: [], cc: [] }));
  answers.set(id, to.length + cc.length > 1);
  return answers.get(id);
}

export function closeMail() {
  clear();
  order = [];
}

function clear() {
  clearTimeout(looks);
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
  made.dataset.email = email.id;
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
    const list = email.unsubscribe && !email.own && el("button", "plain unsubscribe", icon("unsubscribe"), "Unsubscribe");
    if (list) acts(list, "click", () => unsubscribe(email));
    const more = el("button", "about", icon("more"));
    more.ariaLabel = `Answer ${email.from || "this email"}`;
    acts(more, "click", () => answer(email));
    inside.replaceChildren(
      ...[el("div", "over", el("p", "quiet addresses", addresses.join("\n")), more), code, list].filter(Boolean),
    );
    if (body.invite) {
      // The event says what the email would.
      const whole = el("button", "plain", "Show the email");
      const under = el("div");
      whole.addEventListener("click", () => {
        whole.remove();
        showBody(under, email.id, body);
      });
      inside.append(inviteCard(email.id, body.invite), whole, under);
    } else showBody(inside, email.id, body);
    inside.append(...body.files.map((file, i) => fileButton(email.id, file, i)));
  } catch (error) {
    inside.replaceChildren(...failed(error, () => fill(inside, email)));
  }
}

/** Asks how to answer `email`. */
async function answer(email) {
  const { id, from, address, own, waiting, blocked } = email;
  const many = await manyOn(id);
  const to = await sheet(from || address, [
    { label: "Reply", value: `reply-${id}`, icon: "reply", types: true },
    many && { label: "Reply all", value: `replyAll-${id}`, icon: "replyAll", types: true },
    { label: "Forward", value: `forward-${id}`, icon: "forward", types: true },
    { label: "New message to them", value: `compose-${encodeURIComponent(address)}`, icon: "compose", types: true },
    !own && !waiting && !blocked && { label: "Block sender…", value: "block", icon: "block" },
  ]);
  if (to === "block") await block(email);
  else if (to) location.hash = to;
}

/** An attachment. Phones open and save it from their share sheet, which they
 * show only right after a tap: a slow download needs another. */
export function fileButton(id, { name, mime, size: bytes }, index) {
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
    ...[done, erase, "snooze"].map((action) => toolButton(action, () => actOn(action))),
    toolButton("reply", async () => {
      const last = mail.emails.at(-1);
      // At once if there's nothing to ask, while the tap brings up the keyboard.
      if (answers.get(last.id) === false) {
        holdKeys();
        location.hash = `reply-${last.id}`;
      } else await answer(last);
    }),
    toolButton("assistant", () => void (location.hash = `assistant-${mail.emails.at(-1).id}`), "Ask AI"),
    toolButton("more", async () => {
      const from = mail.emails.findLast((e) => !e.own);
      const action = await sheet(mail.subject || "No subject", [
        mail.pinned ? { label: "Unpin", value: "unpin", icon: "unpin" } : { label: "Pin", value: "pin", icon: "pin" },
        { label: mail.reminder ? "Change the reminder…" : "Remind me…", value: "remind", icon: "remind" },
        { label: "Mark unread", value: "unread", icon: "unread" },
        state !== "aside" && { label: "Set Aside", value: "aside", icon: "aside" },
        { label: "Move to a folder…", value: "move", icon: "move" },
        mail.muted
          ? { label: "Unmute", value: "unmute", icon: "unmute" }
          : { label: "Mute", value: "mute", icon: "mute", detail: "No more notifications" },
        !["inbox", "done", "deleted"].includes(state) && { label: "Move to Inbox", value: "inbox", icon: "inbox" },
        from?.unsubscribe && { label: "Unsubscribe…", value: "unsubscribe", icon: "unsubscribe" },
        from && !from.waiting && !from.blocked && { label: "Block sender…", value: "block", icon: "block" },
      ]);
      if (action === "remind") await askWhen();
      else if (action === "unsubscribe") await unsubscribe(from);
      else if (action === "block") await block(from);
      else if (action) await actOn(action);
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
