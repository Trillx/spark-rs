// The lists: the Inbox's cards, the other lists, and searches. What they show
// comes from src/mail.rs.
import { $, acts, ask, avatar, daysTo, el, holdKeys, icon, problem, setPref, still, when, whenDue } from "./common.js";
import { ACTIONS, asTree, decide, leaving, perform, remind, say, swipeAction } from "./actions.js";
import { during, leave, rowGestures, touching } from "./gestures.js";
import { remindText } from "./later.js";
import { sheet } from "./sheet.js";
import { prefetch } from "./reader.js";
import { judge, judgeAway } from "./senders.js";

const CARDS = {
  reminders: "Reminders",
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

/** The lists every account shares, by their names in the app's addresses. */
export const LISTS = {
  pinned: { label: "Pinned", icon: "pin" },
  snoozed: { label: "Snoozed", icon: "snooze" },
  aside: { label: "Set Aside", icon: "aside" },
  drafts: { label: "Drafts", icon: "drafts" },
  sent: { label: "Sent", icon: "sent" },
  done: { label: "Done", icon: "done" },
  spam: { label: "Spam", icon: "spam" },
  blocked: { label: "Blocked", icon: "block" },
  trash: { label: "Trash", icon: "delete" },
};

/** What a swipe does to a row in New senders: right, right further, and left. */
const SCREENS = {
  accept: { name: "accept", label: "Accept", icon: "newSenders" },
  acceptDone: { name: "acceptDone", label: "Accept and Done", icon: "done" },
  block: { name: "block", label: "Block", icon: "block" },
};

/** How long a sign-in code is worth a button. */
const CODE_MS = 3_600_000;

/** What's known of conversations the lists have shown, by the email that stands for them. */
export const known = new Map();

/** The account whose mail the lists show; all of them without one. */
let account = Number(localStorage.getItem("account")) || undefined;
export const scope = () => account;

/** Lists over the Inbox, which `take` what comes with it. */
export const beside = [];
/** The list a row was tapped in last. */
let tapped;

const query = (values) =>
  new URLSearchParams(Object.entries(values).filter(([, value]) => value !== undefined)).toString();

/** A list on the page, whose rows stay as they are until something in them changes. */
export class List {
  /** `path` is where its mail comes from; `parts` puts it on the page. */
  constructor(box, path, parts) {
    Object.assign(this, { box, path, parts, slots: new Map(), rows: 40, turn: 0 });
    rowGestures(box, {
      offers: (slot, side) => this.offers(slot, side),
      act: (slot, action, side) => this.act(slot, action.name, side),
      touched: (slot) => picked || this.name === "drafts" || prefetch(Number(slot.dataset.id)),
      held: this.picks && ((slot) => (picked ? pick(slot) : startPicking(slot))),
    });
    box.addEventListener("click", (e) => {
      const slot = e.target.closest(".slot");
      if (slot) tapped = this;
      if (!slot || !this.picks || !(picked || e.target.closest(".avatar"))) return;
      e.preventDefault();
      if (picked) pick(slot);
      else startPicking(slot);
    });
  }

  /** Whether several of its rows can be chosen. */
  get picks() {
    return true;
  }

  /** Brings it up to date. */
  async load() {
    const path = this.path();
    const turn = ++this.turn;
    const data = await ask("GET", path);
    // Another was asked for since, or something else.
    if (turn !== this.turn || path !== this.path()) return;
    if (this === inbox) {
      for (const list of beside) list.take(data);
      delete data.brief;
    }
    this.data = data;
    this.render();
  }

  /** Forgets what it shows, before it shows something else. */
  clear() {
    this.data = this.shown = undefined;
    this.slots.clear();
    this.box.replaceChildren();
  }

  render() {
    if (!this.data || touching(this.again)) return;
    // Rows say the time for today's mail and the day for the rest.
    const shown = JSON.stringify([new Date().toDateString(), account, [...leaving], [...folded], this.data]);
    if (shown === this.shown) return;
    this.shown = shown;
    this.accounts = new Map(this.data.accounts.map((a) => [a.id, a]));
    this.order = [];
    const before = this.slots;
    this.slots = new Map();
    this.box.replaceChildren(...this.parts(this.data, (row) => this.slot(row, before)));
    if (picked && this === current) {
      for (const id of picked) if (!this.slots.has(id)) picked.delete(id);
      showPicked();
    }
  }

  again = () => this.render();

  /** The rows of `rows` that aren't on their way out. */
  staying = (rows) => rows.filter((row) => !leaving.has(row.id));

  slot(row, before) {
    this.order.push(row.id);
    known.set(row.id, row);
    const looks = JSON.stringify([row, this.accounts.get(row.account), this.accounts.size]);
    let slot = before.get(row.id);
    if (slot?.looks !== looks || slot.hidden) {
      const made = el("div", "slot", this.row(row, (name) => this.act(made, name)));
      slot = made;
      slot.dataset.id = row.id;
      slot.looks = looks;
      slot.day = when(row.at);
    } else if (slot.day !== when(row.at)) {
      slot.day = slot.querySelector("time").textContent = when(row.at);
    }
    slot.classList.toggle("picked", !!picked?.has(row.id));
    this.slots.set(row.id, slot);
    return slot;
  }

  /** `row` as it shows; `act` does something to it. */
  row(row, act) {
    return mailRow(row, this.accounts, this.name === "drafts", act);
  }

  /** The list's name in the app's addresses. */
  get name() {
    return this.box.dataset.list;
  }

  offers(slot, side) {
    const row = known.get(Number(slot.dataset.id));
    if (row.waiting && !picked) return side > 0 ? [SCREENS.accept, SCREENS.acceptDone] : [SCREENS.block];
    const names = side > 0 ? ["right", "farRight"] : ["left", "farLeft"];
    return picked ? [] : names.map((name) => swipeAction(name, row, this.name));
  }

  /** Whether mail leaves this list with `action`. */
  leaves(action) {
    if (action === "unpin") return this.name === "pinned";
    const to = { done: "done", delete: "trash", snooze: "snoozed", aside: "aside", inbox: "inbox", move: "" };
    if (!(action in to)) return false;
    if (["search", "pinned", "sent"].includes(this.name)) return action === "delete";
    return to[action] !== this.name;
  }

  /** Does `action` to a row. Resolves, once it's out of the way, to whether it left. */
  async act(slot, action, side) {
    const row = known.get(Number(slot.dataset.id));
    if (action === "reply") {
      holdKeys();
      location.hash = `reply-${row.id}`;
      return false;
    }
    if (action in SCREENS) {
      leaving.add(row.id);
      await leave(slot, side);
      const done = action === "acceptDone" && row.id;
      judgeAway([row.id], action === "block" ? "blocked" : "accepted", { sender: row.address, done }).catch(problem);
      return true;
    }
    try {
      if (action === "remind") {
        await remind([row.id], row.reminder);
        return false;
      }
      const change = await decide(action, [row.account]);
      if (change === undefined) return false;
      const leaves = this.leaves(action);
      if (leaves) {
        leaving.add(row.id);
        await leave(slot, side);
        redraw();
      }
      perform([row.id], change);
      return leaves;
    } catch (error) {
      problem(error);
      return false;
    }
  }
}

/** Which account a row is in, if there are several. */
export function accountMark(row, accounts) {
  const own = accounts.size > 1 && accounts.get(row.account);
  if (!own) return undefined;
  const mark = el("span", "account");
  mark.style.background = own.color;
  mark.title = own.label;
  return mark;
}

/** `act` does one of `SCREENS` to it. */
function mailRow(row, accounts, draft, act) {
  const who = row.to === undefined ? row.from || "No sender" : `To: ${row.to || "nobody yet"}`;
  const code = row.code && Date.now() - row.at < CODE_MS && el("button", "code", icon("copy"), row.code);
  if (code) {
    code.ariaLabel = `Copy the code ${row.code}`;
    code.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      copyCode(row.code);
    });
  }
  const screens = (row.waiting ? [SCREENS.accept, SCREENS.block] : []).map(({ name, label, icon: mark }) => {
    const button = el("button", name, icon(mark), label);
    button.ariaLabel = `${label} ${who}`;
    button.addEventListener("click", (e) => {
      if (picked) return;
      e.preventDefault();
      e.stopPropagation();
      act(name);
    });
    return button;
  });
  const made = el(
    "a",
    row.unread ? "mail unread" : "mail",
    avatar(row.to || row.sender, row.to || row.address),
    el(
      "span",
      "said",
      el(
        "span",
        "who",
        row.unread && el("span", "sr", "Unread. "),
        el("strong", "", who),
        row.count > 1 && el("span", "count", row.count),
        row.pinned && icon("pin", "Pinned"),
        row.muted && icon("mute", "Muted"),
        row.reminder && !row.reminder.due && icon("remind", "Has a reminder"),
        row.files && icon("clip", "Has attachments"),
        accountMark(row, accounts),
        el("time", "", when(row.at)),
      ),
      // Names are easily made up.
      row.waiting && el("span", "snippet", row.address),
      el("span", "subject", row.subject || "No subject"),
      row.until !== undefined
        ? el("span", "snippet due", icon("snooze"), row.until ? whenDue(row.until) : "Someday")
        : row.reminder?.due
          ? el("span", "snippet due reminded", icon("remind"), remindText(row.reminder))
          : !row.waiting && el("span", "snippet", row.snippet),
      code,
      row.waiting && el("span", "screens", ...screens),
    ),
  );
  made.href = `#${draft ? "draft" : "mail"}-${row.id}`;
  made.draggable = false;
  return made;
}

export async function copyCode(code) {
  try {
    await navigator.clipboard.writeText(code);
    say(`Copied ${code}`);
  } catch (error) {
    problem(error);
  }
}

// ---- the Inbox ----

/** How many rows the user wants of the cards they asked for more of. */
const wanted = {};

/** The cards that show only their heading, by name. */
const FOLDED = "folded";
export const folded = new Set(JSON.parse(localStorage.getItem(FOLDED) ?? "[]"));

const inbox = new List(
  $("cards"),
  () => `/api/inbox?${query({ ...wanted, account })}`,
  ({ cards, older }, slot) => {
    const made = cards.map((card) => inboxCard(card, slot));
    if (older) made.push(olderButton(inbox));
    const empty = el("p", "empty", icon("seen"), "Nothing in your Inbox.");
    return cards.some((card) => inbox.staying(card.rows).length) ? made : [empty, ...made.slice(cards.length)];
  },
);

function inboxCard({ card, total, rows }, slot) {
  const staying = inbox.staying(rows);
  if (!staying.length) return "";
  const left = total - (rows.length - staying.length);
  const shut = folded.has(card);
  const screens = card === "newSenders";
  const all = el("button", "all", icon(screens ? "more" : "done"));
  all.ariaLabel = screens ? "Accept or block all" : `Mark all ${left} in ${CARDS[card]} done`;
  if (screens) acts(all, "click", judgeAll);
  else all.addEventListener("click", () => doneAll(card, left, staying, made));
  const names = [...new Set(staying.map((row) => row.from || row.address))].slice(0, 5);
  const fold = el(
    "button",
    "fold",
    icon({ pinned: "pin", reminders: "remind" }[card] ?? card),
    CARDS[card],
    el("span", "total", left),
    shut && el("span", "whose", names.join(", ")),
    icon("down"),
  );
  fold.ariaExpanded = String(!shut);
  fold.addEventListener("click", () => foldCard(card, made));
  const title = el("h2", "", fold, !["priority", "pinned"].includes(card) && all);
  const made = el("section", `card ${card}`, title, ...(shut ? [] : staying.map(slot)));
  if (rows.length < total && !shut) {
    const more = el("button", "more", `Show more (${total - rows.length})`);
    acts(more, "click", async () => {
      wanted[card] = rows.length + 30;
      await inbox.load();
    });
    made.append(more);
  }
  return made;
}

/** Has a card of `list` show only its heading, or all of it again. */
export async function foldCard(card, made, list = inbox) {
  const shuts = !folded.has(card);
  const { activeElement } = document;
  const heading = made.firstElementChild.offsetHeight;
  if (shuts) {
    folded.add(card);
    // What's over the page is out of the way first.
    const over = list.box.querySelector(`.${card} h2`).getBoundingClientRect().top - made.getBoundingClientRect().top;
    if (over > 1) made.scrollIntoView({ block: "start" });
    made.querySelector(".fold").ariaExpanded = "false";
    await slide(made, made.offsetHeight, heading);
  } else folded.delete(card);
  localStorage.setItem(FOLDED, JSON.stringify([...folded]));
  list.render();
  const now = list.box.querySelector(`.${card}`);
  if (made.contains(activeElement)) now?.querySelector(".fold").focus({ preventScroll: true });
  if (!shuts && now) await slide(now, heading, now.offsetHeight);
}

/** Takes a card from one height to another. */
const slide = (made, from, to) =>
  still()
    ? undefined
    : made
        .animate([{ height: `${from}px` }, { height: `${to}px` }], { duration: 240, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" })
        .finished.catch(() => {});

/** Accepts or blocks everyone in New senders. */
async function judgeAll() {
  const decision = await sheet(
    "Everyone in New senders",
    [
      { label: "Accept all", value: "accepted", icon: "newSenders" },
      { label: "Block all", value: "blocked", icon: "block", danger: true },
    ],
    { note: "Mail from people you block goes to Blocked." },
  );
  if (!decision) return;
  await judge(decision, { account });
  await refreshLists();
}

async function doneAll(card, many, rows, section) {
  // What doesn't show is asked about too.
  if (many > 5 || folded.has(card)) {
    const sure = await sheet(`Mark all ${many} in ${CARDS[card]} done?`, [
      { label: "Mark all done", value: true, icon: "done" },
    ]);
    if (!sure) return;
  }
  await during(async () => {
    for (const { id } of rows) leaving.add(id);
    await Promise.all([...section.querySelectorAll(".slot")].map((slot) => leave(slot)));
  });
  redraw();
  const ids = [...leaving];
  await perform({ card, account }, "done", { many });
  for (const id of ids) leaving.delete(id);
  redraw();
}

/** Gets mail from before what the server has. */
function olderButton(list) {
  const older = el("button", "more", "Get older mail");
  acts(older, "click", async () => {
    older.textContent = "Getting older mail…";
    try {
      await ask("POST", "/api/sync", { list: list === inbox ? undefined : list.name, older: true });
      if (list === inbox) wanted.seen = (wanted.seen ?? 30) + 100;
      else list.rows += 40;
      await list.load();
    } finally {
      older.textContent = "Get older mail";
    }
  });
  return older;
}

// ---- the other lists ----

function period(row, name) {
  if (name === "snoozed") {
    if (row.until === undefined || row.until === null) return "Someday";
    const days = daysTo(row.until);
    if (days <= 0) return "Later today";
    if (days === 1) return "Tomorrow";
    return days < 7 ? "This week" : days < 14 ? "Next week" : "Later";
  }
  const days = -daysTo(row.at);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  return days < 7 ? "This week" : "Earlier";
}

/** Rows on a card, under the times they're from; more of them as they're scrolled to. */
function plainRows(list, { rows, more, older }, slot, periods) {
  const made = [];
  let last;
  for (const row of list.staying(rows)) {
    const now = periods && period(row, list.name);
    if (!made.length || now !== last) {
      if (now) made.push(el("h2", "period", now));
      made.push(el("section", "card rows"));
    }
    last = now;
    made.at(-1).append(slot(row));
  }
  if (more) {
    const end = el("p", "quiet", "Loading…");
    ends.disconnect();
    ends.observe(end);
    made.push(end);
  } else if (older) made.push(olderButton(list));
  return made;
}

/** Sees the end of a list come near. */
const ends = new IntersectionObserver(
  (seen) => {
    if (!seen.some((entry) => entry.isIntersecting) || !current) return;
    ends.disconnect();
    current.rows += 40;
    current.load().catch(problem);
  },
  { rootMargin: "600px" },
);

const other = new List(
  $("rows"),
  () => `/api/list/${other.name}?${query({ rows: other.rows, account })}`,
  (data, slot) => {
    const made = plainRows(other, data, slot, true);
    if (other.staying(data.rows).length) return made;
    const { icon: name } = LISTS[other.name] ?? { icon: "folder" };
    return [el("p", "empty", icon(name), "Nothing here."), ...made];
  },
);

/** Shows the list called `name`; resolves to its title. */
export function openList(name) {
  if (other.name !== name) {
    other.box.dataset.list = name;
    other.rows = 40;
    other.clear();
    // What the mail servers have, once what's here shows.
    other.synced = undefined;
  }
  current = other;
}

export const listTitle = () => LISTS[other.name]?.label ?? other.data?.name ?? "";

// ---- searching ----

let asked = "";
const RECENT = "searches";
const recent = () => JSON.parse(localStorage.getItem(RECENT) ?? "[]");

const search = new List(
  $("found"),
  () => `/api/search?${query({ q: asked, rows: search.rows, account })}`,
  (data, slot) => {
    const made = plainRows(search, data, slot, false);
    return data.rows.length ? made : [el("p", "empty", icon("search"), `Nothing found for “${asked}”.`)];
  },
);

const HINTS = [
  { label: "Unread", q: "is:unread", icon: "unread" },
  { label: "With attachments", q: "has:attachment", icon: "clip" },
];

function suggestSearches() {
  const row = ({ label, q, icon: name }) => {
    const button = el("button", "choice", icon(name), el("span", "name", label));
    button.addEventListener("click", () => {
      $("q").value = q;
      find(q, true);
    });
    return button;
  };
  const before = recent().map((q) => row({ label: q, q, icon: "snooze" }));
  search.clear();
  $("found").replaceChildren(
    el("section", "card rows", ...HINTS.map(row)),
    ...(before.length ? [el("h2", "period", "Recent"), el("section", "card rows", ...before)] : []),
  );
}

let typing;
let onServers = 0;

/** Searches for `q` here, and on the mail servers too if the user is `done` typing. */
async function find(q, done) {
  clearTimeout(typing);
  q = q.trim();
  if (q !== asked) search.rows = 40;
  asked = q;
  $("searching").hidden = true;
  if (!q) return suggestSearches();
  try {
    await search.load();
    problem();
    if (!done || asked !== q) return;
    localStorage.setItem(RECENT, JSON.stringify([q, ...recent().filter((r) => r !== q)].slice(0, 6)));
    const turn = ++onServers;
    $("searching").hidden = false;
    const { found } = await ask("POST", "/api/search", { q, account });
    if (turn !== onServers || asked !== q) return;
    $("searching").hidden = true;
    if (found) await search.load();
  } catch (error) {
    $("searching").hidden = true;
    problem(error);
  }
}

$("q").addEventListener("input", () => {
  clearTimeout(typing);
  typing = setTimeout(() => {
    find($("q").value, false);
    // Done typing, most likely.
    typing = setTimeout(() => $("q").value.trim().length > 2 && find($("q").value, true), 900);
  }, 180);
});
$("find").addEventListener("submit", (e) => {
  e.preventDefault();
  $("q").blur();
  find($("q").value, true);
});

export function openSearch() {
  current = search;
  if (!asked && !$("found").hasChildNodes()) suggestSearches();
}

// ---- folders ----

export async function showFolders() {
  const { accounts, folders } = await ask("GET", "/api/folders");
  const row = (name, label, mark, depth = 0) => {
    const link = el("a", "choice", icon(mark), el("span", "name", label), icon("next"));
    link.href = `#${name}`;
    link.style.paddingLeft = `${16 + 20 * depth}px`;
    return link;
  };
  const shared = Object.entries(LISTS).map(([name, { label, icon: mark }]) => row(`list-${name}`, label, mark));
  shared.splice(Object.keys(LISTS).indexOf("drafts") + 1, 0, row("scheduled", "Scheduled", "later"));
  shared.splice(Object.keys(LISTS).indexOf("aside"), 0, row("reminders", "Reminders", "remind"));
  const tree = asTree(folders);
  const own = accounts.flatMap(({ id, label }) => {
    const rows = tree(id).map((f) =>
      f.selectable
        ? row(`list-folder-${f.id}`, f.name, "folder", f.depth)
        : Object.assign(row("", f.name, "folder", f.depth), { inert: true }),
    );
    return rows.length ? [el("h2", "period", label), el("section", "card rows", ...rows)] : [];
  });
  $("folders").replaceChildren(el("section", "card rows", ...shared), ...own);
}

// ---- all of them ----

/** The list on the screen, or the one the reader was opened from. */
let current = inbox;

export function openInbox() {
  current = inbox;
}

/** The conversations in the list one was opened from, in their order. */
export const inOrder = () => ((tapped ?? current).order ?? []).filter((id) => !leaving.has(id));

/** Brings the lists up to date, after the server looked for new mail if `sync`. */
export async function refreshLists({ sync = false } = {}) {
  if (sync) await ask("POST", "/api/sync", { list: current === other ? other.name : undefined });
  const list = current;
  const loads = list !== inbox && (list !== search || asked);
  // The Inbox has the icon's number too.
  await Promise.all([inbox.load(), loads && list.load()]);
  if (list !== other || other.synced) return;
  other.synced = true;
  // The server keeps the Inbox up to date by itself; other folders as they're looked at.
  if (sync) return;
  ask("POST", "/api/sync", { list: other.name })
    .then(() => list === current && list.load())
    .catch(() => {});
}

/** Shows the lists without what's `leaving`, before the server knows. */
export function redraw() {
  for (const list of [inbox, ...beside]) list.render();
  if (current !== inbox) current.render();
}

/** Whether mail leaves the list with `action`. */
export const leaves = (action) => current.leaves(action);

/** The number for the app's icon, if it's known. */
export const badge = () => inbox.data?.badge;

/** The accounts to choose from, over the lists, if there are several. */
export function showAccounts() {
  const accounts = inbox.data?.accounts ?? [];
  $("scope").hidden = accounts.length < 2;
  if (accounts.length < 2) {
    account = undefined;
    return;
  }
  const chip = (label, id, color) => {
    const made = el("button", "chip", color && el("span", "account"), label);
    if (color) made.firstElementChild.style.background = color;
    made.ariaPressed = String(account === id);
    made.addEventListener("click", async () => {
      account = id;
      setPref("account", id ?? "");
      stopPicking();
      showAccounts();
      problem();
      await refreshLists().catch(problem);
    });
    return made;
  };
  const chips = [chip("All", undefined), ...accounts.map((a) => chip(a.label, a.id, a.color))];
  const looks = JSON.stringify([account, accounts]);
  if ($("scope").looks === looks) return;
  $("scope").looks = looks;
  $("scope").replaceChildren(...chips);
}

// ---- choosing several ----

/** The conversations chosen, while the user is choosing some. */
let picked;

export const picking = () => !!picked;

function startPicking(slot) {
  picked = new Set();
  document.body.classList.add("picking");
  pick(slot);
}

function pick(slot) {
  const id = Number(slot.dataset.id);
  if (!picked.delete(id)) picked.add(id);
  slot.classList.toggle("picked", picked.has(id));
  showPicked();
}

function showPicked() {
  if (!picked.size) return stopPicking();
  $("picked").textContent = `${picked.size} selected`;
  const rows = [...picked].map((id) => known.get(id));
  const [read, pin] = [rows.some((r) => r.unread), !rows.every((r) => r.pinned)];
  const { name } = current;
  const buttons = {
    [name === "done" ? "inbox" : "done"]: 1,
    [name === "trash" ? "inbox" : "delete"]: 1,
    snooze: 1,
    [read ? "read" : "unread"]: 1,
    [pin ? "pin" : "unpin"]: 1,
  };
  $("picks").replaceChildren(
    ...Object.keys(buttons).map((action) => toolButton(action, () => actOnPicked(action))),
    toolButton("more", async () => {
      const action = await sheet(`${picked.size} selected`, [
        name !== "drafts" && { label: "Remind me…", value: "remind", icon: "remind" },
        name !== "aside" && { label: "Set Aside", value: "aside", icon: "aside" },
        { label: "Move to a folder…", value: "move", icon: "move" },
        { label: "Mute", value: "mute", icon: "mute" },
        !["inbox", "done", "trash"].includes(name) && { label: "Move to Inbox", value: "inbox", icon: "inbox" },
      ]);
      if (action) await actOnPicked(action);
    }),
  );
}

/** A button of a bar at the bottom, which does `act` and shows what goes wrong. */
export function toolButton(action, act, label = ACTIONS[action]?.label ?? "More") {
  const button = el("button", "", icon(action), label);
  acts(button, "click", act);
  return button;
}

/** The first of `ids` with a reminder. */
const rowOf = (ids) => ids.map((id) => known.get(id)).find((row) => row.reminder);

async function actOnPicked(action) {
  const list = current;
  const ids = [...picked];
  if (action === "remind") return void ((await remind(ids, rowOf(ids)?.reminder)) && stopPicking());
  const change = await decide(action, ids.map((id) => known.get(id).account));
  if (change === undefined) return;
  stopPicking();
  if (list.leaves(action)) {
    for (const id of ids) leaving.add(id);
    await Promise.all(ids.map((id) => list.slots.get(id)).filter(Boolean).map((slot) => leave(slot)));
    redraw();
  }
  await perform(ids, change);
}

export function stopPicking() {
  if (!picked) return;
  picked = undefined;
  document.body.classList.remove("picking");
  for (const slot of document.querySelectorAll(".slot.picked")) slot.classList.remove("picked");
}

$("pick-none").addEventListener("click", stopPicking);
$("pick-all").addEventListener("click", () => {
  for (const [id, slot] of current.slots) {
    picked.add(id);
    slot.classList.add("picked");
  }
  showPicked();
});
