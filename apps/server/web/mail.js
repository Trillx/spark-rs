// The Inbox and the reader. What they show comes from src/mail.rs.
import { showBody } from "./body.js";
import { $, acts, ask, download, el, icon, problem, when } from "./common.js";

const CARDS = {
  priority: "Priority",
  newSenders: "New senders",
  pinned: "Pinned",
  invitations: "Invitations",
  people: "People",
  responses: "Responses",
  notifications: "Notifications",
  newsletters: "Newsletters",
  seen: "Seen",
};

/** How many rows the user wants of the cards they asked for more of. */
const wanted = {};
/** What the Inbox shows, to leave it alone until something changes. */
let shown = "";

/** Brings the Inbox up to date. */
export async function showInbox() {
  const inbox = await ask("GET", `/api/inbox?${new URLSearchParams(wanted)}`);
  // Rows say the time for today's mail and the date for the rest.
  const now = new Date().toDateString() + JSON.stringify(inbox);
  if (now === shown) return;
  shown = now;
  const accounts = new Map(inbox.accounts.map((a) => [a.id, a]));
  $("cards").replaceChildren(...inbox.cards.map((card) => inboxCard(card, accounts)));
  $("no-mail").hidden = inbox.cards.length > 0;
}

function inboxCard({ card, total, rows }, accounts) {
  const title = el("h2", "", icon(card === "pinned" ? "pin" : card), CARDS[card], el("span", "total", total));
  const made = el("section", `card ${card}`, title, ...rows.map((row) => mailRow(row, accounts)));
  if (rows.length < total) {
    const more = el("button", "more", `Show more (${total - rows.length})`);
    acts(more, "click", async () => {
      wanted[card] = rows.length + 30;
      await showInbox();
    });
    made.append(more);
  }
  return made;
}

function mailRow(row, accounts) {
  const account = accounts.size > 1 && accounts.get(row.account);
  const mark = account && el("span", "account");
  if (mark) {
    mark.style.background = account.color;
    mark.title = account.label;
  }
  const made = el(
    "a",
    row.unread ? "mail unread" : "mail",
    el(
      "span",
      "who",
      row.unread && el("span", "sr", "Unread. "),
      el("strong", "", row.from || "No sender"),
      row.count > 1 && el("span", "count", row.count),
      row.pinned && icon("pin", "Pinned"),
      row.files && icon("clip", "Has attachments"),
      mark,
      el("time", "", when(row.at)),
    ),
    el("span", "subject", row.subject || "No subject"),
    el("span", "snippet", row.snippet),
  );
  made.href = `#mail-${row.id}`;
  return made;
}

/** The conversation in the reader, by the email it was opened with. */
let opened;
let pinned;

function showPinned(on) {
  pinned = on;
  $("pin").replaceChildren(icon(on ? "unpin" : "pin"), on ? "Unpin" : "Pin");
}

/** Shows the conversation of email `id`, and marks it read. */
export async function openMail(id) {
  closeMail();
  opened = id;
  let mail;
  try {
    mail = await ask("GET", `/api/mail/${id}`);
  } catch (error) {
    if (opened === id) $("emails").replaceChildren(...failed(error, () => openMail(id)));
    return;
  }
  if (opened !== id) return;
  const { emails } = mail;
  const unread = emails.findIndex((e) => e.unread);
  const from = unread < 0 ? emails.length - 1 : unread;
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
  $("done").hidden = $("delete").hidden = !mail.inbox;
  showPinned(mail.pinned);
  $("tools").hidden = false;
  if (unread >= 0) ask("POST", `/api/mail/${id}`, "read").catch(problem);
}

export function closeMail() {
  opened = undefined;
  $("emails").replaceChildren();
  $("tools").hidden = true;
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
    el("strong", "", email.from || "No sender"),
    el("time", "", when(email.at)),
    el("span", "snippet", email.snippet),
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
    const body = await ask("GET", `/api/mail/${email.id}/body`);
    const addresses = [`From ${email.address}`];
    if (body.to.length) addresses.push(`To ${body.to.join(", ")}`);
    if (body.cc.length) addresses.push(`Cc ${body.cc.join(", ")}`);
    inside.replaceChildren(el("p", "quiet addresses", addresses.join("\n")));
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

/** The emails Undo puts back in the Inbox. */
let undoes = [];
let toastEnds;

function toast(text, ids) {
  undoes = ids;
  $("toast").firstElementChild.textContent = text;
  $("toast").hidden = false;
  clearTimeout(toastEnds);
  toastEnds = setTimeout(() => ($("toast").hidden = true), 6_000);
}

const change = (what) => ask("POST", `/api/mail/${opened}`, what);
const leave = () => $("back").click();

for (const [what, text] of [
  ["done", "Marked done"],
  ["delete", "Moved to Trash"],
]) {
  acts($(what), "click", async () => {
    const { ids } = await change(what);
    // Gone from the list before that's brought up to date.
    $("cards").querySelector(`[href="#mail-${opened}"]`)?.remove();
    shown = "";
    leave();
    toast(text, ids);
  });
}
acts($("pin"), "click", async () => {
  await change(pinned ? "unpin" : "pin");
  showPinned(!pinned);
});
acts($("unread"), "click", async () => {
  await change("unread");
  leave();
});
acts($("undo"), "click", async () => {
  await ask("POST", "/api/inbox", undoes);
  $("toast").hidden = true;
  await showInbox();
});
