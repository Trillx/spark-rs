// What can be done with conversations, from a swipe, a selection or the reader.
import { $, ask, byWhen, pref, problem } from "./common.js";
import { askLater, askReminder } from "./later.js";
import { sheet } from "./sheet.js";

/** Their names, and what the message with Undo says; the ones without have none. */
export const ACTIONS = {
  done: { label: "Done", told: "Marked done" },
  delete: { label: "Delete", told: "Moved to Trash" },
  inbox: { label: "To Inbox", told: "Moved to Inbox" },
  snooze: { label: "Snooze", told: "Snoozed" },
  aside: { label: "Set Aside", told: "Set aside" },
  move: { label: "Move", told: "Moved" },
  read: { label: "Read" },
  unread: { label: "Unread" },
  pin: { label: "Pin" },
  unpin: { label: "Unpin" },
  mute: { label: "Mute", told: "Muted. New replies won’t notify you" },
  unmute: { label: "Unmute" },
  reply: { label: "Reply" },
  remind: { label: "Remind me" },
};

/** What a swipe can do, for Settings. */
export const SWIPES = ["done", "delete", "snooze", "remind", "reply", "pin", "read", "aside", "move", "none"];

/** The swipe `name` ("right", "farRight"…) as it goes for `row` in list `list`. */
export function swipeAction(name, row, list) {
  let action = pref(name);
  if (action === "none" || (["reply", "remind"].includes(action) && list === "drafts")) return undefined;
  if (action === "pin" && row.pinned) action = "unpin";
  if (action === "read" && !row.unread) action = "unread";
  if ((action === "done" && list === "done") || (action === "delete" && list === "trash")) action = "inbox";
  return { name: action, label: ACTIONS[action].label, icon: action };
}

/** Emails that lists leave out, as a change takes them away. */
export const leaving = new Set();

let changed = () => {};
let redraw = () => {};
/** After each change, `then` brings what's shown up to date, and `draw` shows it. */
export const onChange = (then, draw) => ([changed, redraw] = [then, draw]);
/** Something changed that nobody need be told of. */
export const bringUpToDate = () => changed();

let toastEnds;
let toastActs;

/** Shows `text` for a while, with a button that does `act`. */
export function toast(text, { act, label = "Undo", ms = 6_000 } = {}) {
  toastActs = act;
  $("toast").firstElementChild.textContent = text;
  $("undo").textContent = label;
  $("undo").hidden = !act;
  $("toast").hidden = false;
  clearTimeout(toastEnds);
  toastEnds = setTimeout(hideToast, ms);
}

const hideToast = () => ($("toast").hidden = true);
export const say = (text) => toast(text);

$("undo").addEventListener("click", async () => {
  hideToast();
  const act = toastActs;
  toastActs = undefined;
  try {
    problem();
    await act?.();
  } catch (error) {
    problem(error);
  }
  await changed();
});

const nameOf = (change) => (typeof change === "string" ? change : Object.keys(change)[0]);

/**
 * Makes `change` to the conversations of `ids` (or all of an Inbox card's:
 * { card, account }), offering Undo. Shows what went wrong, and brings the
 * lists up to date after either way. Resolves to whether it worked. With
 * `quiet`, only what went wrong shows.
 */
export async function perform(ids, change, { many = ids.length, quiet = false } = {}) {
  const { told } = ACTIONS[nameOf(change)];
  const request = ask("POST", "/api/mail", { ...(Array.isArray(ids) ? { ids } : ids), change });
  const answer = request.catch(() => undefined);
  const act = async () => {
    const done = await answer;
    if (done) await ask("POST", "/api/undo", done.was);
  };
  if (told && !quiet) {
    const until = change.snooze ? ` until ${byWhen(change.snooze)}` : "";
    toast((many > 1 ? `${many} conversations: ${told.toLowerCase()}` : told) + until, { act });
  }
  const failed = await request.then(() => undefined, (error) => error);
  if (failed && toastActs === act) hideToast();
  await changed();
  if (Array.isArray(ids)) for (const id of ids) leaving.delete(id);
  redraw();
  if (failed) problem(failed);
  return !failed;
}

/** Says when a reminder comes from now on, with `act` to undo that. */
export const movedReminder = (at, act) => toast(`Reminder set for ${byWhen(at)}`, { act });

/** What undoes `changes` to reminders. */
export const undoRemind = (changes) => () => ask("POST", "/api/reminders/undo", changes);

/**
 * Asks when to be reminded of the conversations of `ids`, and sets that in
 * place of the `reminder` one has. Resolves to whether anything changed.
 */
export async function remind(ids, reminder, unless = "Only if it isn’t answered") {
  const chosen = await askReminder(reminder, unless);
  if (!chosen) return false;
  const undo = undoRemind(await ask("POST", "/api/reminders", { ids, ...chosen }));
  if (chosen.at) movedReminder(chosen.at, undo);
  else toast("Reminder removed", { act: undo });
  await changed();
  return true;
}

/**
 * What the server needs to be told for `action`: some ask the user more
 * first. `undefined` if they thought better of it. `accounts` are those of
 * the conversations.
 */
export async function decide(action, accounts) {
  if (action === "snooze") {
    const until = await askLater("Snooze", { someday: true });
    return until === undefined ? undefined : { snooze: until };
  }
  if (action === "move") {
    const folder = await askFolder(accounts);
    return folder === undefined ? undefined : { move: folder };
  }
  return action;
}

/** Each account's folders in the order of their tree, with how deep they are. */
export function asTree(folders) {
  const under = new Map();
  for (const folder of folders) {
    const key = folder.parent ?? `account ${folder.account}`;
    under.set(key, [...(under.get(key) ?? []), folder]);
  }
  const known = new Set(folders.map((f) => f.id));
  const of = (list, depth) =>
    (list ?? []).toSorted((a, b) => a.name.localeCompare(b.name)).flatMap((folder) => [
      { ...folder, depth },
      ...of(under.get(folder.id), depth + 1),
    ]);
  const tops = folders.filter((f) => f.parent != null && !known.has(f.parent));
  return (account) => [
    ...of(under.get(`account ${account}`), 0),
    ...of(tops.filter((f) => f.account === account), 0),
  ];
}

async function askFolder(accounts) {
  const [account, ...others] = new Set(accounts);
  if (others.length) throw new Error("Choose mail from one account to move it to a folder.");
  const { folders } = await ask("GET", "/api/folders");
  const own = asTree(folders)(account);
  if (!own.some((f) => f.selectable)) throw new Error("This account has no folders of your own.");
  return sheet(
    "Move to",
    own.map((f) => ({ label: f.name, value: f.id, icon: "folder", indent: f.depth, off: !f.selectable })),
  );
}
