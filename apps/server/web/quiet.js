// Quiet times: hours of the week in which nothing notifies, and a pause that
// ends by itself.
import { bringUpToDate } from "./actions.js";
import { $, acts, ask, byWhen, el, icon, time, whenDue } from "./common.js";
import { firstDayOfWeek } from "./dates.js";
import { at, next, pickTime } from "./later.js";
import { sheet } from "./sheet.js";

/** What's set, as the server has it. */
let quiet = { times: [], events: true };
/** The quiet time that's being changed, if one is. */
let editing;

/** The days of the week as this phone's calendar goes, 0 for Sunday. */
const week = [0, 1, 2, 3, 4, 5, 6].map((i) => (i + firstDayOfWeek()) % 7);
/** March 1, 2026 was a Sunday. */
const dayName = (day, weekday) => new Date(2026, 2, 1 + day).toLocaleDateString(undefined, { weekday });
const clock = (minutes) => time(new Date(2026, 0, 1, 0, minutes));

function daysText(days) {
  const on = week.filter((day) => days[day]);
  if (on.length === 7) return "Every day";
  const weekend = on.filter((day) => day === 0 || day === 6).length;
  if (on.length === 5 && !weekend) return "Weekdays";
  if (on.length === 2 && weekend === 2) return "Weekends";
  return on.map((day) => dayName(day, on.length === 1 ? "long" : "short")).join(", ");
}

const allDay = ({ from, to }) => from === 0 && to === 0;
const hoursText = (t) => (allDay(t) ? "All day" : `${clock(t.from)} – ${clock(t.to)}`);

function stateText({ now, until, paused, times }) {
  if (paused) {
    const then = !until ? " Then it stays quiet." : until > paused ? ` Then it stays quiet until ${byWhen(until)}.` : "";
    return `Paused until ${byWhen(paused)}.${then}`;
  }
  if (now) return until ? `Quiet now, until ${byWhen(until)}.` : "It’s always quiet.";
  return times.length ? "It isn’t quiet now." : "Pick hours when nothing should notify you, such as nights and weekends.";
}

/** Shows what's set; `events` says whether there are alerts before events. */
export function showQuiet(state, events) {
  quiet = state;
  $("quiet-state").textContent = stateText(state);
  $("quiet-events").value = state.events ? "on" : "off";
  $("quiet-events-row").hidden = !events;
  $("pause").hidden = !!state.paused;
  $("resume").hidden = !state.paused;
  const looks = JSON.stringify(state.times);
  if ($("quiet-list").looks === looks) return;
  $("quiet-list").looks = looks;
  $("quiet-list").hidden = !state.times.length;
  $("quiet-list").replaceChildren(
    ...state.times.map((t) => {
      const row = el("button", "choice", el("span", "name", daysText(t.days)), el("span", "quiet", hoursText(t)), icon("next"));
      row.addEventListener("click", () => edit(t));
      return row;
    }),
  );
}

// ---- changing one ----

const days = week.map((day) => {
  const button = el("button", "", dayName(day, "narrow"));
  button.ariaLabel = dayName(day, "long");
  button.addEventListener("click", () => (button.ariaPressed = String(button.ariaPressed !== "true")));
  $("quiet-days").append(button);
  return { day, button };
});

const field = (minutes) => [Math.floor(minutes / 60), minutes % 60].map((n) => String(n).padStart(2, "0")).join(":");
const minutesOf = (text) => {
  const [hours, minutes] = text.split(":").map(Number);
  return hours * 60 + minutes;
};

function turnAllDay(on) {
  $("quiet-all-day").ariaChecked = String(on);
  $("quiet-hours").hidden = on;
}

/** Opens the editor, for `t` or for a new one. */
function edit(t) {
  editing = t;
  const { days: on, from, to } = t ?? { days: [false, true, true, true, true, true, false], from: 18 * 60, to: 7 * 60 };
  for (const { day, button } of days) button.ariaPressed = String(on[day]);
  const whole = allDay({ from, to });
  turnAllDay(whole);
  $("quiet-from").value = field(whole ? 18 * 60 : from);
  $("quiet-to").value = field(whole ? 7 * 60 : to);
  $("quiet-remove").hidden = !t;
  showEditor(true);
  $("quiet-edit").scrollIntoView({ block: "nearest" });
}

function showEditor(open) {
  $("quiet-edit").hidden = !open;
  $("quiet-buttons").hidden = open;
}

/** What the editor has. */
function edited() {
  const on = Array(7).fill(false);
  for (const { day, button } of days) on[day] = button.ariaPressed === "true";
  if (!on.includes(true)) throw new Error("Pick a day for the quiet time.");
  if ($("quiet-all-day").ariaChecked === "true") return { days: on, from: 0, to: 0 };
  const [from, to] = [$("quiet-from").value, $("quiet-to").value];
  if (!from || !to) throw new Error("Say when it starts and ends.");
  if (from === to) throw new Error("It starts and ends at the same time. For a whole day, turn on All day.");
  return { days: on, from: minutesOf(from), to: minutesOf(to) };
}

/** Puts `t` in place of the one that's being changed, or takes that away. */
async function save(t) {
  const old = editing && JSON.stringify(editing);
  const others = [...quiet.times];
  // Another phone may have changed them meanwhile.
  const place = others.findIndex((other) => JSON.stringify(other) === old);
  others.splice(place < 0 ? others.length : place, place < 0 ? 0 : 1, ...(t ? [t] : []));
  await ask("PUT", "/api/quiet", { times: others, events: quiet.events });
  showEditor(false);
  await bringUpToDate();
}

$("quiet-all-day").addEventListener("click", () => turnAllDay($("quiet-all-day").ariaChecked !== "true"));
$("quiet-add").addEventListener("click", () => edit());
$("quiet-cancel").addEventListener("click", () => showEditor(false));
acts($("quiet-save"), "click", () => save(edited()));
acts($("quiet-remove"), "click", () => save());
acts($("quiet-events"), "change", async () => {
  await ask("PUT", "/api/quiet", { times: quiet.times, events: $("quiet-events").value === "on" });
  await bringUpToDate();
});

// ---- the pause ----

async function pause(until) {
  await ask("PUT", "/api/pause", { until });
  await bringUpToDate();
}

acts($("pause"), "click", async () => {
  const PICK = {};
  const hours = (n) => Date.now() + n * 3_600_000;
  const [tomorrow, monday] = [at(1, 9), next(1)];
  const item = (label, value) => ({ label, value, icon: "snooze", detail: whenDue(value) });
  const chosen = await sheet("Pause notifications", [
    item("For 30 minutes", hours(0.5)),
    item("For 1 hour", hours(1)),
    item("For 3 hours", hours(3)),
    item("Until tomorrow", tomorrow),
    monday !== tomorrow && item("Until Monday", monday),
    { label: "Pick a date and time…", value: PICK, icon: "calendar" },
  ]);
  const until = chosen === PICK ? await pickTime("Pause until") : chosen;
  if (until) await pause(until);
});
acts($("resume"), "click", () => pause(null));
