// The times to snooze, send or be reminded at, as the desktop app has them
// (apps/desktop/src/lib/format.ts).
import { byWhen, daysTo, time, whenDue } from "./common.js";
import { sheet } from "./sheet.js";

/** `days` from now at `hour`:00. */
export function at(days, hour) {
  const date = new Date();
  date.setDate(date.getDate() + days);
  return date.setHours(hour, 0, 0, 0);
}

/** The next `weekday` (0 is Sunday) after today. */
export const next = (weekday) => at((weekday - new Date().getDay() + 7) % 7 || 7, 9);

function presets() {
  const now = new Date();
  const evening = at(0, 18);
  const month = new Date(at(0, 9));
  month.setMonth(month.getMonth() + 1);
  return [
    ["Later today", evening > now ? evening : Math.ceil((now.getTime() + 10_800_000) / 60_000) * 60_000],
    now.getHours() < 19 && ["This evening", at(0, 20)],
    ["Tomorrow", at(1, 9)],
    ["Tomorrow evening", at(1, 18)],
    now.getDay() <= 3 && ["Later this week", at(2, 9)],
    ["This weekend", next(6)],
    ["Next week", next(1)],
    ["In a month", month.getTime()],
  ].filter(Boolean);
}

/** `ms` as a date and time field has it. */
const field = (ms) => new Date(ms - new Date(ms).getTimezoneOffset() * 60_000).toISOString().slice(0, 16);

/** Asks for a day and time still to come, as Unix ms, `done` being what it's for; `undefined` for none. */
export async function pickTime(done) {
  const picked = await sheet(done, [], {
    field: { type: "datetime-local", label: "Date and time", value: field(at(1, 9)), min: field(Date.now()) },
    done,
  });
  if (picked === undefined) return undefined;
  const time_ = new Date(picked).getTime();
  if (!(time_ > Date.now())) throw new Error("Pick a time that's still to come.");
  return time_;
}

/**
 * Asks for a time: resolves to it (Unix ms), to `null` for someday, or to
 * `undefined`. There can be `others` to choose, and a `check` (see `sheet`).
 */
export async function askLater(title, { someday = false, others = [], check } = {}) {
  const PICK = {};
  const items = [
    ...presets().map(([label, value]) => {
      const soon = daysTo(value) <= 0 || label.startsWith("Tomorrow");
      return { label, value, icon: "snooze", detail: soon ? time(value) : whenDue(value) };
    }),
    someday && { label: "Someday", value: null, icon: "someday" },
    { label: "Pick a date and time…", value: PICK, icon: "calendar" },
    ...others,
  ];
  const chosen = await sheet(title, items, { check });
  return chosen === PICK ? pickTime(title) : chosen;
}

/** When a reminder comes and what stops it; or once it's here, why. As the desktop app puts it. */
export function remindText({ at, due, ifNoReply, onReceived }) {
  if (due) return !ifNoReply ? "Reminder" : onReceived ? "You haven’t replied" : "No reply yet";
  return `${whenDue(at)}${!ifNoReply ? "" : onReceived ? ", unless you reply" : ", if nobody replies"}`;
}

/** What a reminder in the composer says. */
export const remindSent = ({ at, ifNoReply }) => `Remind me ${byWhen(at)}${ifNoReply ? ", if nobody replies" : ""}`;

/**
 * Asks when to be reminded, given the reminder there is, and `unless` it's
 * answered. Resolves to { at, ifNoReply }, `at` being `null` for no reminder,
 * or to `undefined`.
 */
export async function askReminder(reminder, unless) {
  const check = { label: unless, on: reminder?.ifNoReply ?? true };
  const others = reminder ? [{ label: "Remove the reminder", value: null, icon: "delete", danger: true }] : [];
  const at = await askLater("Remind me", { check, others });
  return at === undefined ? undefined : { at, ifNoReply: check.on };
}
