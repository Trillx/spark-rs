// The calendar: a week to choose a day from, and what that day has. It shows
// what the server knows at once, and then what the accounts' calendars say.
import { $, ask, daysTo, dot, el, icon, pref, setPref, time } from "./common.js";
import {
  DAY_MS,
  addDays,
  dateText,
  dateValue,
  eventDays,
  isOff,
  onDay,
  startOfDay,
  startOfWeek,
  startsAt,
} from "./dates.js";
import { pageGestures, touching } from "./gestures.js";
import { joinLink, peopleOf } from "./invite.js";
import { sheet } from "./sheet.js";

/** The calendar's addresses in the app: on a day, or the one it was left at. */
export const CALENDAR = /^calendar(?:-(\d{4}-\d\d-\d\d))?$/;

/** How old what a calendar's server said may get while it's looked at. */
const FRESH_MS = 120_000;
/** How long before a meeting its row offers to join it. */
const JOIN_MS = 15 * 60_000;
/** The colors shown under a day of the week. */
const DOTS = 3;

/** The day that's shown. */
let day = startOfDay(Date.now());
/** The latest today: at midnight, a calendar left at it moves on. */
let today = day;
/** What the server had, for `span`. */
let known = { calendars: [], accounts: [], events: [] };
let span;
/** When the accounts' calendars were read, by the start of the span. */
const readAt = new Map();
/** The spans being read now. */
const reading = new Set();

let titled;
/** `then` runs when the calendar's title changes. */
export const onMonth = (then) => (titled = then);

const words = (ms, options) => new Date(ms).toLocaleString(undefined, options);

/** The month that's shown, with its year if that's another one. */
export function calendarTitle() {
  const year = new Date(day).getFullYear() !== new Date().getFullYear() && { year: "numeric" };
  return words(day, { month: "long", ...year });
}

// ---- what there is ----

/**
 * What to ask for around a day: the weeks its own can be swiped to, and one
 * more, to have what comes next. A day wider at both ends, as all-day events
 * are at UTC's midnights.
 */
function around(day) {
  const week = startOfWeek(day);
  return { start: addDays(week, -8), end: addDays(week, 22) };
}

/** The stretch the calendar shows, for the server to read again after a change. */
export const shownSpan = () => around(day);

/** The calendars and accounts, asked for if they aren't here yet. */
export async function calendars() {
  if (!span) await fetchDays();
  return known;
}

/** The event with an id, if it's one of those here. */
export const knownEvent = (id) => known.events.find((e) => e.id === id);

export const calendarOf = ({ calendar }) => known.calendars.find((c) => c.id === calendar);
export const accountOf = ({ account }) => known.accounts.find((a) => a.id === account);

function take(found, wanted) {
  known = found;
  span = wanted;
}

async function fetchDays() {
  const wanted = around(day);
  const found = await ask("GET", `/api/calendar?start=${wanted.start}&end=${wanted.end}`);
  // The user may have gone on to other weeks meanwhile.
  if (around(day).start === wanted.start) take(found, wanted);
}

/** Has the accounts' calendars read for the shown weeks. */
async function readDays() {
  const wanted = around(day);
  if (reading.has(wanted.start)) return;
  reading.add(wanted.start);
  draw();
  try {
    const found = await ask("POST", "/api/calendar", wanted);
    readAt.set(wanted.start, Date.now());
    if (around(day).start === wanted.start) take(found, wanted);
  } finally {
    reading.delete(wanted.start);
    draw();
  }
}

/** Shows the calendar as it is now; with `sync`, once its accounts were asked. */
export async function showCalendar({ sync } = {}) {
  if (day === today) day = startOfDay(Date.now());
  today = startOfDay(Date.now());
  draw();
  await fetchDays();
  draw();
  const old = Date.now() - (readAt.get(around(day).start) ?? 0) > FRESH_MS;
  if (sync) await readDays();
  // What went wrong with an account is in what comes back; without the server, the app says so.
  else if (old) readDays().catch(() => {});
}

/** Something changed: what's shown is asked for again. */
export const forgetRead = () => readAt.clear();

// ---- choosing a day ----

/** Shows a day (its local midnight), from the calendar or before it opens. */
export function goTo(to) {
  day = startOfDay(to);
  if ($("calendar").hidden) return;
  // At once: the finger that turned the page still has hold of it.
  drawNow();
  titled();
  showCalendar().catch(() => {});
}

/** Opens the calendar at its address's day, if it has one. */
export function openCalendar(address) {
  const [, on] = CALENDAR.exec(address);
  if (on) day = dateValue(on);
}

$("today").addEventListener("click", () => goTo(Date.now()));

$("calendars").addEventListener("click", async () => {
  const hidden = hiddenOnes();
  const label = (id) => known.accounts.find((a) => a.id === id)?.label;
  const check = known.calendars.map((c) => {
    const several = known.calendars.some((other) => other.account !== c.account);
    const one = {
      label: several && label(c.account) ? `${c.name} · ${label(c.account)}` : c.name,
      color: c.color,
      on: !hidden.has(c.id),
      turned: () => {
        if (one.on) hidden.delete(c.id);
        else hidden.add(c.id);
        setPref("hiddenCalendars", JSON.stringify([...hidden]));
        draw();
      },
    };
    return one;
  });
  const chosen = await sheet("Calendars", [{ label: "Go to a date…", value: "date", icon: "calendar" }], { check });
  if (chosen !== "date") return;
  const field = { type: "date", label: "Date", value: dateText(day) };
  const picked = await sheet("Go to a date", [], { field, done: "Go" });
  if (picked) goTo(dateValue(picked));
});

pageGestures($("week"), (by) => goTo(addDays(day, 7 * by)));
pageGestures($("day"), (by) => goTo(addDays(day, by)));

// ---- drawing ----

const hiddenOnes = () => new Set(JSON.parse(pref("hiddenCalendars")));

/** The events of the calendars that aren't hidden. */
function visible() {
  const hidden = hiddenOnes();
  return known.events.filter((e) => !hidden.has(e.calendar));
}

/** Draws the week and the day, unless a finger has hold of them. */
function draw() {
  if ($("calendar").hidden || touching(draw)) return;
  drawNow();
}

function drawNow() {
  const now = Date.now();
  const looks = JSON.stringify([day, Math.floor(now / 60_000), known, pref("hiddenCalendars"), [...reading]]);
  if ($("calendar").looks === looks) return;
  $("calendar").looks = looks;
  const events = visible();
  $("today").hidden = day === startOfDay(now);
  $("calendars").hidden = !known.calendars.length;
  $("new-event").hidden = !known.calendars.some((c) => c.own);
  $("new-event").href = `#event-new-${dateText(day)}`;
  $("week").replaceChildren(...weekOf(events));
  $("day").replaceChildren(...dayOf(events, now));
}

function weekOf(events) {
  const first = startOfWeek(day);
  return Array.from({ length: 7 }, (_, i) => {
    const at = addDays(first, i);
    const on = onDay(events, at).filter((e) => !isOff(e));
    const colors = [...new Set(on.map((e) => calendarOf(e)?.color ?? ""))].slice(0, DOTS);
    const made = el(
      "button",
      "",
      el("span", "", words(at, { weekday: "short" })),
      el("strong", "", String(new Date(at).getDate())),
      el("span", "dots", ...colors.map(dot)),
    );
    const many = on.length === 1 ? "1 event" : `${on.length || "no"} events`;
    made.ariaLabel = `${words(at, { weekday: "long", month: "long", day: "numeric" })}, ${many}`;
    made.ariaPressed = String(at === day);
    if (at === startOfDay(Date.now())) made.ariaCurrent = "date";
    made.addEventListener("click", () => goTo(at));
    return made;
  });
}

/** "Today", "Tomorrow", or nothing for other days. */
const near = (at) => ({ [-1]: "Yesterday", 0: "Today", 1: "Tomorrow" })[daysTo(at)];

function dayOf(events, now) {
  const long = words(day, { weekday: "long", month: "long", day: "numeric" });
  const busy = reading.has(around(day).start);
  const heading = el(
    "h2",
    "period",
    el("span", "", near(day) ? `${near(day)}, ${long}` : long),
    busy && el("span", "", "Updating…"),
  );
  const on = onDay(events, day);
  const rows = [];
  const isToday = day === startOfDay(now);
  let marked = !isToday;
  for (const e of on) {
    // Between what has begun and what's to come.
    if (!marked && !e.allDay && e.start > now) {
      rows.push(nowLine(now));
      marked = true;
    }
    rows.push(eventRow(e, now));
  }
  const left = on.some((e) => !e.allDay && !isOff(e) && e.end > now);
  const next = (!on.length || (isToday && !left)) && nextAfter(events, isToday ? now : addDays(day, 1) - 1);
  const waits = !span || (busy && !readAt.has(around(day).start) && !known.events.length);
  return [
    ...known.accounts.filter((a) => a.status !== "ready").map(trouble),
    heading,
    rows.length
      ? el("section", "card rows", ...rows)
      : el("p", "free", waits ? "Reading your calendar…" : isToday ? "Nothing planned today." : "Nothing planned."),
    next && upNext(next),
  ].filter(Boolean);
}

const nowLine = (now) => {
  const made = el("div", "now-line");
  made.role = "note";
  made.ariaLabel = `Now, ${time(now)}`;
  return made;
};

/** The first event after `ms` that counts, as far as it's known. */
const nextAfter = (events, ms) =>
  events.filter((e) => !isOff(e) && !e.allDay && e.start > ms).sort((a, b) => a.start - b.start)[0];

function upNext(e) {
  const at = startOfDay(e.start);
  const on = near(at) ?? words(at, { weekday: "long", month: "short", day: "numeric" });
  const made = el(
    "button",
    "card next",
    dot(calendarOf(e)?.color ?? ""),
    el("span", "name", el("span", "quiet", `Next: ${on}, ${time(e.start)}`), el("strong", "", titleOf(e))),
    icon("next"),
  );
  made.addEventListener("click", () => goTo(at));
  return made;
}

/** An account whose calendar can't be read. */
function trouble({ email, status, message }) {
  const what =
    status === "signIn"
      ? `${email} needs to sign in for its calendar. On your server, run: spark-server sign-in ${email}`
      : `Couldn't read ${email}'s calendar. ${message.replace(/\.?$/, ".")}`;
  return el("p", "card trouble", what);
}

export const titleOf = (e) => e.title || (e.private ? "Busy" : "No title");

/** Whether it's a meeting the user hasn't answered. */
export const waitsForAnswer = (e) => e.response === "none" && !!e.organizer && e.responseRequested && !e.canceled;

/** When it is on the day that's shown: [start, end], or where it goes on from or to. */
function hours(e) {
  const { first, last } = eventDays(e);
  const [from, to] = [first === day, last === day];
  if (e.allDay || (!from && !to)) return ["All day"];
  if (from && to) return e.end > e.start ? [time(e.start), time(e.end)] : [time(e.start)];
  return from ? [time(e.start), `to ${words(e.end, { weekday: "short" })}`] : ["Until", time(e.end)];
}

function eventRow(e, now) {
  const past = e.allDay ? eventDays(e).last < startOfDay(now) : e.end <= now;
  const going = !e.allDay && e.start <= now && now < e.end;
  const [starts, ends] = hours(e);
  const people = peopleOf(e).length;
  const about = [
    e.canceled && "Canceled",
    e.location?.trim(),
    people > 1 && `${people} people`,
  ].filter(Boolean);
  const color = dot(calendarOf(e)?.color ?? "");
  color.className = waitsForAnswer(e) || e.response === "tentative" ? "line unsure" : "line";
  const row = el(
    "a",
    "",
    el("span", "hours", el("strong", "", starts), ends && el("span", "", ends)),
    color,
    el(
      "span",
      "what",
      el("strong", "", titleOf(e)),
      about.length > 0 && el("span", "quiet", about.join(" · ")),
      waitsForAnswer(e) && el("span", "asks-you", "Waiting for your answer"),
    ),
  );
  row.href = `#event-${e.id}`;
  const joins = !isOff(e) && !e.allDay && now > e.start - JOIN_MS && now < e.end && joinLink(e.callLink, "Join");
  if (joins) joins.className = "join";
  const names = ["planned", past && "past", isOff(e) && "off", going && "going"];
  return el("div", names.filter(Boolean).join(" "), row, joins);
}

/** Has the calendar say an event changed until it's asked for again. */
export function change(id, what) {
  known = { ...known, events: known.events.map((e) => (e.id === id ? { ...e, ...what } : e)) };
}
