// A calendar's days and times, and what the event editor makes of them, as
// the desktop app has them (apps/desktop/src/lib/calendar.ts and
// eventDraft.ts). Days are local midnights (Unix ms). Timed events are
// instants, shown in local time; all-day ones carry their days as UTC
// midnights of the dates as written, so they land on the same dates anywhere.

const MINUTE = 60_000;
export const DAY_MS = 24 * 60 * MINUTE;

/** Local midnight of the day holding `t`. */
export const startOfDay = (t) => new Date(t).setHours(0, 0, 0, 0);

/** Local midnight `n` days after the day holding `t`; days around a clock change aren't 24 hours. */
export function addDays(t, n) {
  const date = new Date(t);
  date.setDate(date.getDate() + n);
  return date.setHours(0, 0, 0, 0);
}

/** `minutes` after the local midnight `day`, on the clock. */
const atMinutes = (day, minutes) => new Date(day).setHours(0, minutes, 0, 0);

const sameDay = (a, b) => startOfDay(a) === startOfDay(b);

/** The locale's first day of the week, 0 for Sunday as in `Date.getDay`. */
export function firstDayOfWeek() {
  try {
    const locale = new Intl.Locale(navigator.language);
    return ((locale.getWeekInfo?.() ?? locale.weekInfo)?.firstDay ?? 0) % 7;
  } catch {
    return 0;
  }
}

export function startOfWeek(t) {
  const day = startOfDay(t);
  return addDays(day, -((new Date(day).getDay() - firstDayOfWeek() + 7) % 7));
}

/** The local midnight of an all-day event's date (given as that date's UTC midnight). */
function localDate(utcMidnight) {
  const date = new Date(utcMidnight);
  return new Date(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()).getTime();
}

/** The UTC midnight of a local day's date, as all-day events carry it. */
export function utcDate(day) {
  const date = new Date(day);
  return Date.UTC(date.getFullYear(), date.getMonth(), date.getDate());
}

/** A local day as date fields have it, "2026-12-31", and back. */
export const dateText = (day) => new Date(utcDate(day)).toISOString().slice(0, 10);
export function dateValue(text) {
  const [year, month, day] = text.split("-").map(Number);
  return new Date(year, month - 1, day).getTime();
}

/** The first and last local days an event covers. */
export function eventDays({ start, end, allDay }) {
  const day = allDay ? localDate : startOfDay;
  return { first: day(start), last: end > start ? day(end - 1) : day(start) };
}

/** The events on local day `day`, all-day ones first, then by when they start. */
export const onDay = (events, day) =>
  events
    .filter((e) => {
      const { first, last } = eventDays(e);
      return first <= day && day <= last;
    })
    .sort((a, b) => b.allDay - a.allDay || a.start - b.start || b.end - a.end);

/** Declined or canceled: struck through. */
export const isOff = ({ canceled, response }) => canceled || response === "declined";

/** An event's start on the clock: an all-day one's is its first midnight. */
export const startsAt = (e) => (e.allDay ? localDate(e.start) : e.start);

const format = (options) => new Intl.DateTimeFormat(undefined, options);
const clock = format({ hour: "numeric", minute: "2-digit" });
const DATE = { weekday: "short", month: "short", day: "numeric" };

/** "Tue, Jan 6, 9:30 – 10:15 AM", with both days when it ends on another one; "Tue, Jan 6, all day". */
export function eventTime(e) {
  const { first, last } = eventDays(e);
  const year = new Date(first).getFullYear() !== new Date().getFullYear() && { year: "numeric" };
  const day = format({ ...DATE, ...year });
  if (e.allDay) return `${first === last ? day.format(first) : `${day.format(first)} – ${day.format(last)}`}, all day`;
  if (e.end <= e.start) return `${day.format(e.start)}, ${clock.format(e.start)}`;
  if (first === last) return `${day.format(e.start)}, ${clock.formatRange(e.start, e.end)}`;
  return `${day.format(e.start)}, ${clock.format(e.start)} – ${day.format(e.end)}, ${clock.format(e.end)}`;
}

// ---- the editor's draft ----

/** An event as the editor shows it. */
export const draftOf = (e) => ({
  calendar: e.calendar,
  title: e.title,
  start: e.start,
  end: e.end,
  allDay: e.allDay,
  location: e.location ?? "",
  notes: e.notes ?? "",
  attendees: e.attendees.map(({ name, address }) => ({ name, address })),
  reminder: e.reminder ?? null,
  showAs: e.showAs,
  teams: e.onlineMeeting,
  private: e.private,
  // For one that repeats, that its rule stays as it is.
  repeat: null,
});

/** What new events get, as in the desktop app before its settings are changed. */
const LENGTH = 60 * MINUTE;
const ALERT = 10;
/** Noon on the day before. */
const ALL_DAY_ALERT = 12 * 60;

/** A new event in `calendar` on `day`: at the next quarter hour today, or else at 9:00. */
export function newDraft(calendar, day) {
  const quarter = 15 * MINUTE;
  const start = sameDay(day, Date.now())
    ? Math.floor(Date.now() / quarter) * quarter + quarter
    : atMinutes(day, 9 * 60);
  return {
    calendar,
    title: "",
    start,
    end: start + LENGTH,
    allDay: false,
    location: "",
    notes: "",
    attendees: [],
    reminder: ALERT,
    showAs: "busy",
    teams: false,
    private: false,
    repeat: null,
  };
}

/** The start moved, the length kept. */
export const withStart = (draft, start) => ({ ...draft, start, end: start + (draft.end - draft.start) });

/** The end changed: before the start, it's on the next day; all day, it's no earlier than the first one. */
export function withEnd(draft, end) {
  if (draft.allDay) return { ...draft, end: Math.max(end, draft.start + DAY_MS) };
  const next = new Date(end);
  while (next.getTime() <= draft.start) next.setDate(next.getDate() + 1);
  return { ...draft, end: next.getTime() };
}

/**
 * All day on or off. On, the event covers its days, with the all-day alert;
 * off, it gets the times it had (`timed`) back, or else 9:00 on its first day.
 */
export function withAllDay(draft, on, timed) {
  if (on === draft.allDay) return draft;
  if (on) {
    const { first, last } = eventDays(draft);
    const days = { start: utcDate(first), end: utcDate(last) + DAY_MS };
    return { ...draft, ...days, allDay: true, reminder: ALL_DAY_ALERT, showAs: "free" };
  }
  const day = localDate(draft.start);
  const start = atMinutes(day, 9 * 60);
  const times = timed && sameDay(timed.start, day) ? timed : { start, end: start + LENGTH };
  return { ...draft, start: times.start, end: times.end, allDay: false, reminder: ALERT, showAs: "busy" };
}

const invited = ({ attendees }) => attendees.map(({ address }) => address.trim().toLowerCase()).join("\n");

/** Who's invited changed: saving mails them. */
export const invitesChanged = (draft, before) => invited(draft) !== invited(before);

const plural = (n, unit) => `${n} ${unit}${n === 1 ? "" : "s"}`;

/** "10 minutes before"; all day, counting back from the day's midnight, "1 day before at 12:00 PM". */
export function alertLabel(minutes, allDay) {
  if (minutes === null) return "None";
  if (allDay) {
    const days = Math.ceil(minutes / (24 * 60));
    const at = clock.format(new Date(2000, 0, 1, 0, days * 24 * 60 - minutes));
    return days === 0 ? `On the day at ${at}` : `${plural(days, "day")} before at ${at}`;
  }
  if (minutes === 0) return "When it starts";
  if (minutes < 60) return `${plural(minutes, "minute")} before`;
  if (minutes % (24 * 60) === 0) return `${plural(minutes / (24 * 60), "day")} before`;
  if (minutes % 60 === 0) return `${plural(minutes / 60, "hour")} before`;
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min before`;
}

/** The alerts to choose from (all day, at noon), with the one there is among them. */
export function alertChoices({ allDay, reminder }) {
  const usual = allDay
    ? [null, 12 * 60, 36 * 60, (7 * 24 - 12) * 60]
    : [null, 0, 5, 10, 15, 30, 60, 120, 24 * 60, 48 * 60];
  const all = usual.includes(reminder) ? usual : [...usual, reminder].sort((a, b) => (a ?? -1) - (b ?? -1));
  return all.map((value) => ({ value, label: alertLabel(value, allDay) }));
}

/** The ways a new event can repeat, from its own first day, with each in words. */
export function repeats(draft) {
  const first = new Date(startsAt(draft));
  const [day, month, weekday] = [first.getDate(), first.getMonth() + 1, first.getDay()];
  const ends = { kind: "never" };
  return {
    day: { label: "Every day", rule: { every: "day", interval: 1, weekdays: [], ends } },
    week: {
      label: `Every week on ${format({ weekday: "long" }).format(first)}`,
      rule: { every: "week", interval: 1, weekdays: [weekday], ends },
    },
    month: { label: `Every month on day ${day}`, rule: { every: "month", interval: 1, weekdays: [], day, ends } },
    year: {
      label: `Every year on ${format({ month: "long", day: "numeric" }).format(first)}`,
      rule: { every: "year", interval: 1, weekdays: [], day, month, ends },
    },
  };
}
