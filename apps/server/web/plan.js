// Adding an event to the calendar, and changing one. What's filled in is kept
// on the phone meanwhile, as phones close apps they need the memory of.
import { say, toast } from "./actions.js";
import { entryFor, isAddress, parseEntry } from "./addresses.js";
import { calendars, forgetRead, goTo, showCalendar, shownSpan } from "./calendar.js";
import { $, acts, ask, pref, problem, setPref } from "./common.js";
import {
  DAY_MS,
  alertChoices,
  dateText,
  dateValue,
  draftOf,
  eventDays,
  invitesChanged,
  newDraft,
  repeats,
  startOfDay,
  startsAt,
  utcDate,
  withAllDay,
  withEnd,
  withStart,
} from "./dates.js";
import { ZONE, askScope } from "./event.js";
import { People, hideSuggestions } from "./people.js";
import { sheet } from "./sheet.js";

/** The form's addresses in the app: a new event, on a day, or one to change. */
export const PLANS = /^event-(?:new(?:-(\d{4}-\d\d-\d\d))?|edit-(\d+))$/;

/**
 * What's in the form: its address, the draft, how that was to begin with
 * (`was`), and for an event that's there, the event; for a new one, its key.
 */
let plan;
/** The times it had before it was all day. */
let timed;
let leave;
/** `go` leaves the form. */
export const onPlanned = (go) => (leave = go);

// ---- the copy on the phone ----

const KEPT = "planning";

/** What was being filled in when the phone closed the app. */
export function unplanned() {
  try {
    return JSON.parse(localStorage.getItem(KEPT)) ?? undefined;
  } catch {
    return undefined;
  }
}

const forget = () => localStorage.removeItem(KEPT);
const keep = (what) => localStorage.setItem(KEPT, JSON.stringify(what));
const isChanged = ({ draft, was }) => JSON.stringify(draft) !== JSON.stringify(was);

// ---- opening and leaving ----

const invited = new People($("plan-people"), "Invite", {
  changed: () => read(),
  next: () => $("plan-place").focus(),
});

export async function openPlan(address) {
  if (plan?.address === address) return;
  const opened = (plan = { address });
  timed = undefined;
  $("plan").inert = true;
  $("plan-save").disabled = true;
  try {
    const kept = unplanned();
    const { calendars: all, accounts } = await calendars();
    if (kept?.address === address) Object.assign(opened, kept);
    else Object.assign(opened, await start(address, all));
    if (plan !== opened) return;
    show(all, accounts);
    $("plan").inert = false;
    if (opened.event) $("hold").blur();
    else $("plan-title").focus({ preventScroll: true });
  } catch (error) {
    if (plan !== opened) return;
    plan = undefined;
    $("hold").blur();
    throw error;
  }
}

/** What the form starts with. */
async function start(address, all) {
  const [, day, id] = PLANS.exec(address);
  if (id) {
    const event = await ask("GET", `/api/events/${id}`);
    const draft = draftOf(event);
    return { event, draft, was: draft };
  }
  const own = all.filter((c) => c.own);
  if (!own.length) throw new Error("None of your calendars can be added to.");
  const calendar = own.find((c) => c.id === Number(pref("calendar"))) ?? own.find((c) => c.isDefault) ?? own[0];
  const draft = newDraft(calendar.id, day ? dateValue(day) : startOfDay(Date.now()));
  return { key: crypto.randomUUID().replaceAll("-", ""), draft, was: draft };
}

/** The view changed, by a swipe back maybe: what was filled in can be gone on with. */
export function leavePlan() {
  if (!plan) return;
  const left = plan;
  plan = undefined;
  hideSuggestions();
  forget();
  if (left.draft && isChanged(left) && !left.saving) tellUnsaved(left);
}

function tellUnsaved(left, why = "") {
  const act = () => {
    keep(left);
    location.hash = left.address;
  };
  toast(`Your event wasn't saved.${why}`, { act, label: "Go back to it", ms: 15_000 });
}

acts($("plan-close"), "click", async () => {
  if (plan?.draft) {
    invited.commit();
    read();
    if (isChanged(plan)) {
      const items = [{ label: plan.event ? "Drop the changes" : "Drop the event", value: true, icon: "delete", danger: true }];
      if (!(await sheet(plan.event ? "Leave without saving?" : "Leave without adding it?", items))) return;
    }
  }
  plan = undefined;
  forget();
  await leave();
});

// ---- the form ----

const options = (select, choices, value) => {
  select.replaceChildren(...choices.map((c) => new Option(c.label, JSON.stringify(c.value))));
  select.value = JSON.stringify(value);
};
const valueOf = (select) => JSON.parse(select.value);

const SHOWN_AS = {
  busy: "Busy",
  free: "Free",
  tentative: "Tentative",
  oof: "Away",
  workingElsewhere: "Working elsewhere",
};

/** Fills the form in from the draft. */
function show(all, accounts) {
  const { draft, event } = plan;
  $("planning").textContent = event ? "Edit event" : "New event";
  $("plan-title").value = draft.title;
  const own = all.filter((c) => c.own || c.id === draft.calendar);
  const label = (c) => {
    const account = accounts.find((a) => a.id === c.account);
    return account && own.some((other) => other.account !== c.account) ? `${c.name} · ${account.label}` : c.name;
  };
  options($("plan-calendar"), own.map((c) => ({ label: label(c), value: c.id })), draft.calendar);
  // An event stays in the calendar it's in.
  $("plan-calendar").parentElement.hidden = own.length < 2 || !!event;
  invited.set(draft.attendees.map(entryFor).join(", "));
  $("plan-place").value = draft.location;
  $("plan-notes").value = draft.notes;
  $("plan-private").ariaChecked = String(draft.private);
  plan.calls = Object.fromEntries(all.map((c) => [c.id, accounts.find((a) => a.id === c.account)?.call]));
  // A repeating event is all day or not on all its days, and how it repeats has more to it than this form.
  $("plan-all-day").disabled = !!event?.repeats;
  $("plan-repeat").parentElement.hidden = !!event?.repeats;
  $("plan-series").hidden = !event?.repeats;
  showTimes();
  grow();
}

/** What goes by the times, the calendar and the people. */
function showTimes() {
  const { draft, event, was } = plan;
  const { first, last } = eventDays(draft);
  const { allDay, start, end } = draft;
  $("plan-all-day").ariaChecked = String(allDay);
  $("starts-on").value = dateText(first);
  $("ends-on").value = dateText(allDay ? last : startOfDay(end));
  for (const [field, at] of [["starts-at", start], ["ends-at", end]]) {
    $(field).hidden = allDay;
    if (!allDay) $(field).value = clockText(at);
  }
  options($("plan-alert"), alertChoices(draft), draft.reminder);
  const shownAs = Object.entries(SHOWN_AS).filter(([value]) => ["busy", "free", was.showAs].includes(value));
  options($("plan-shown"), shownAs.map(([value, label]) => ({ label, value })), draft.showAs in SHOWN_AS ? draft.showAs : "busy");
  const rules = repeats(draft);
  const kind = draft.repeat ? draft.repeat.every : "none";
  // A rule from the event's first day goes with it.
  if (draft.repeat) draft.repeat = rules[kind].rule;
  const kinds = Object.entries(rules).map(([value, { label }]) => ({ label, value }));
  options($("plan-repeat"), [{ label: "Never", value: "none" }, ...kinds], kind);
  const call = plan.calls[draft.calendar];
  $("plan-call").hidden = !call || !!(event?.callLink && !event.onlineMeeting);
  $("plan-call").firstElementChild.textContent = `${call} call`;
  $("plan-call").ariaChecked = String(draft.teams);
  // The calendar keeps its call once it's made.
  $("plan-call").disabled = was.teams;
  showSave();
}

function showSave() {
  const { draft, event, was } = plan;
  const invites = invitesChanged(draft, was);
  $("plan-save").textContent = invites ? "Send" : event ? "Save" : "Add";
  $("plan-save").disabled = !!event && !isChanged(plan);
}

const two = (n) => String(n).padStart(2, "0");
const clockText = (ms) => `${two(new Date(ms).getHours())}:${two(new Date(ms).getMinutes())}`;

/** A time from its day and clock fields, or nothing while one is empty. */
function timeOf(on, at) {
  if (!$(on).value) return undefined;
  const day = dateValue($(on).value);
  if (plan.draft.allDay) return utcDate(day);
  if (!$(at).value) return undefined;
  const [hours, minutes] = $(at).value.split(":").map(Number);
  return new Date(day).setHours(hours, minutes, 0, 0);
}

/** Takes in what's in the form, and keeps it. */
function read() {
  if (!plan?.draft) return;
  const { draft, was } = plan;
  // As they were, for those that are the same but for the spaces around them.
  const text = (field, before) => ($(field).value.trim() === before.trim() ? before : $(field).value);
  const names = new Map(was.attendees.map((p) => [p.address.toLowerCase(), p]));
  plan.draft = {
    ...draft,
    calendar: valueOf($("plan-calendar")),
    title: text("plan-title", was.title),
    location: text("plan-place", was.location),
    notes: text("plan-notes", was.notes),
    attendees: invited.entries.map((entry) => {
      const { name, address } = parseEntry(entry);
      return names.get(address.toLowerCase()) ?? { name, address };
    }),
    reminder: valueOf($("plan-alert")),
    showAs: $("plan-shown").value && was.showAs in SHOWN_AS ? valueOf($("plan-shown")) : draft.showAs,
    teams: $("plan-call").ariaChecked === "true",
    private: $("plan-private").ariaChecked === "true",
  };
  if (isChanged(plan)) keep(plan);
  showSave();
}

/** The draft with other times. */
function retimed(make) {
  read();
  plan.draft = make(plan.draft);
  showTimes();
  read();
}

for (const field of ["plan-title", "plan-place", "plan-notes"]) $(field).addEventListener("input", () => read());
for (const field of ["plan-alert", "plan-shown"]) $(field).addEventListener("change", () => read());
$("plan-calendar").addEventListener("change", () => {
  setPref("calendar", valueOf($("plan-calendar")));
  retimed((draft) => draft);
});
$("plan-repeat").addEventListener("change", () => {
  const kind = valueOf($("plan-repeat"));
  retimed((draft) => ({ ...draft, repeat: kind === "none" ? null : repeats(draft)[kind].rule }));
});
for (const name of ["plan-all-day", "plan-call", "plan-private"]) {
  $(name).addEventListener("click", () => {
    const on = $(name).ariaChecked !== "true";
    if (name === "plan-all-day") {
      if (on) timed = { start: plan.draft.start, end: plan.draft.end };
      return retimed((draft) => withAllDay(draft, on, timed));
    }
    $(name).ariaChecked = String(on);
    read();
  });
}
for (const field of ["starts-on", "starts-at"]) {
  $(field).addEventListener("change", () => {
    const at = timeOf("starts-on", "starts-at");
    // An emptied field goes back to what it was.
    retimed((draft) => (at === undefined ? draft : withStart(draft, at)));
  });
}
for (const field of ["ends-on", "ends-at"]) {
  $(field).addEventListener("change", () => {
    const at = timeOf("ends-on", "ends-at");
    retimed((draft) => (at === undefined ? draft : withEnd(draft, draft.allDay ? at + DAY_MS : at)));
  });
}
$("plan-title").addEventListener("keydown", (e) => e.key === "Enter" && $("plan-title").blur());

/** Has the notes' box fit them. */
function grow() {
  const box = $("plan-notes");
  box.style.height = "auto";
  box.style.height = `${box.scrollHeight + 2}px`;
}
$("plan-notes").addEventListener("input", grow);

// ---- saving ----

acts($("plan-save"), "click", async () => {
  invited.commit();
  read();
  const saved = plan;
  const { event, key, draft, was } = saved;
  const wrong = draft.attendees.find(({ address }) => !isAddress(address));
  if (wrong) throw new Error(`“${wrong.address}” isn't an email address.`);
  const scope = event ? await askScope(event, "Change which?") : "one";
  if (!scope) return;
  const invites = invitesChanged(draft, was);
  $("plan").inert = saved.saving = true;
  $("plan-save").textContent = "Saving…";
  const body = { draft, before: event && was, scope, key, remote: event?.remote, zone: ZONE(), span: shownSpan() };
  try {
    await ask(event ? "PUT" : "POST", event ? `/api/events/${event.id}` : "/api/events", body);
  } catch (error) {
    delete saved.saving;
    // The user didn't wait for it.
    if (plan !== saved) return tellUnsaved(saved, ` ${error.message}`);
    $("plan").inert = false;
    showSave();
    throw error;
  }
  forgetRead();
  if (plan === saved) {
    goTo(startsAt(draft));
    plan = undefined;
    forget();
    await leave();
  } else showCalendar().catch(() => {});
  problem();
  say(invites ? "Invitation sent" : event ? "Saved" : "Added to your calendar");
});
