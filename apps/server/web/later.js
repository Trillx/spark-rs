// The times to snooze or send until, as the desktop app has them
// (apps/desktop/src/lib/format.ts).
import { daysTo, time, whenDue } from "./common.js";
import { sheet } from "./sheet.js";

/** `days` from now at `hour`:00. */
function at(days, hour) {
  const date = new Date();
  date.setDate(date.getDate() + days);
  return date.setHours(hour, 0, 0, 0);
}

/** The next `weekday` (0 is Sunday) after today. */
const next = (weekday) => at((weekday - new Date().getDay() + 7) % 7 || 7, 9);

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

/** Asks for a time: resolves to it (Unix ms), to `null` for someday, or to `undefined`. */
export async function askLater(title, { someday = false } = {}) {
  const PICK = {};
  const chosen = await sheet(title, [
    ...presets().map(([label, value]) => {
      const soon = daysTo(value) <= 0 || label.startsWith("Tomorrow");
      return { label, value, icon: "snooze", detail: soon ? time(value) : whenDue(value) };
    }),
    someday && { label: "Someday", value: null, icon: "someday" },
    { label: "Pick a date and time…", value: PICK, icon: "calendar" },
  ]);
  if (chosen !== PICK) return chosen;
  const picked = await sheet(title, [], {
    field: { type: "datetime-local", label: "Date and time", value: field(at(1, 9)), min: field(Date.now()) },
    done: title,
  });
  if (picked === undefined) return undefined;
  const time_ = new Date(picked).getTime();
  if (!(time_ > Date.now())) throw new Error("Pick a time that's still to come.");
  return time_;
}
