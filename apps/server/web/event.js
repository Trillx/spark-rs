// An event of the calendar on a page of its own: when and where it is, its
// call, who's there, the user's answer, and changing or deleting their own.
import { say } from "./actions.js";
import { linked } from "./body.js";
import { accountOf, calendarOf, calendars, change, forgetRead, knownEvent, shownSpan, titleOf } from "./calendar.js";
import { $, acts, ask, dot, el, icon, writes } from "./common.js";
import { alertLabel, eventTime, isOff } from "./dates.js";
import { answerButtons, joinLink, line, peopleLine, peopleOf } from "./invite.js";
import { sheet } from "./sheet.js";

/** An event's address in the app. */
export const EVENT = /^event-(\d+)$/;

/** The event that's open. */
let open;
let leave;
/** `go` leaves the page. */
export const onEventLeft = (go) => (leave = go);

/** Where the user is, for the times of a change. */
export const ZONE = () => Intl.DateTimeFormat().resolvedOptions().timeZone;

/** Opens event `id`: as the calendar has it at once, and then as it is now. */
export async function openEvent(id) {
  open = id;
  const had = knownEvent(id);
  $("event").replaceChildren();
  if (had) show(had);
  await calendars();
  const now = await ask("GET", `/api/events/${id}`).catch((error) => {
    if (error.status !== 404) throw error;
  });
  if (open !== id) return;
  // It's gone, or its id is another one's by now.
  if (!now || (had && now.remote !== had.remote)) {
    forgetRead();
    await leave();
    return say("That event is no longer in your calendar");
  }
  show(now);
}

export const closeEvent = () => (open = undefined);

/** The place, less the call's link that has a line of its own. */
function placeOf({ location, callLink }) {
  const where = (location ?? "").split(callLink || "\n").join(" ").replace(/^[\s,;|]+|[\s,;|]+$/g, "");
  // Outlook's and Google's names for the call aren't places.
  return callLink && /^(?:microsoft teams[^,;]*|google meet)$/i.test(where) ? "" : where;
}

/** A place: an address as a link to the map, and any links in it. */
function placeLink(where) {
  if (/https?:\/\//i.test(where) || !/\d.*,|,.*\d/.test(where)) return linked(where);
  const made = el("a", "", where);
  return [
    Object.assign(made, {
      href: `https://maps.apple.com/?q=${encodeURIComponent(where)}`,
      target: "_blank",
      rel: "noopener noreferrer",
    }),
  ];
}

function show(e) {
  const looks = JSON.stringify([e, calendarOf(e)]);
  if ($("event").looks === looks && $("event").children.length) return;
  $("event").looks = looks;
  const calendar = calendarOf(e);
  const own = !!calendar?.own && e.response === "organizer";
  const where = placeOf(e);
  const join = !e.canceled && joinLink(e.callLink);
  if (join) {
    join.className = "joins";
    join.prepend(icon("video"));
  }
  const me = accountOf(e)?.email.toLowerCase();
  const others = peopleOf(e)
    .map(({ address }) => address)
    .filter((address) => /@/.test(address) && address.toLowerCase() !== me);
  const write = others.length > 0 && writes(`compose-${encodeURIComponent(others.join(", "))}`, "act", icon("unread"), "Email them");
  const notes = e.notes?.trim() && el("div", "described", ...linked(e.notes.trim()));
  notes?.addEventListener("click", ({ target }) => target.closest("a") || notes.classList.add("whole"));
  const send = async (answer) => {
    await ask("POST", `/api/events/${e.id}/answer`, { answer, remote: e.remote });
    e.response = answer;
    change(e.id, { response: answer });
    forgetRead();
  };
  const edit = own && el("a", "act", icon("compose"), "Edit");
  if (edit) edit.href = `#event-edit-${e.id}`;
  const remove = own && el("button", "act danger", icon("delete"), "Delete");
  if (remove) acts(remove, "click", () => askDelete(e));
  const away = e.webLink && el("a", "act", icon("out"), /google\./.test(e.webLink) ? "Google Calendar" : "Outlook");
  if (away) Object.assign(away, { href: e.webLink, target: "_blank", rel: "noopener noreferrer" });
  $("event").replaceChildren(
    el(
      "section",
      "card about-event",
      el("p", "quiet whose-event", dot(calendar?.color ?? ""), calendar?.name ?? "Calendar"),
      el("h2", isOff(e) ? "off" : "", titleOf(e)),
      el("p", "at", eventTime(e), e.repeats && el("span", "quiet", " · Repeats")),
      e.canceled && el("p", "bad", "Canceled"),
      join,
      e.response !== "organizer" && !e.canceled && e.organizer && answerButtons(e.response, send),
      where && line("place", ...placeLink(where)),
      peopleOf(e).length > 1 && peopleLine(e),
      e.reminder !== undefined && line("remind", alertLabel(e.reminder, e.allDay)),
      e.private && line("lock", "Private: others see only that you're busy"),
      notes && line("text", notes),
    ),
    el("div", "event-acts", edit, write, away, remove),
  );
}

/** Which of a repeating event's days a change is for: "one" at once for others, `undefined` for never mind. */
export async function askScope(e, title, note) {
  if (!e.repeats) return "one";
  const scopes = [
    { label: "Only this one", value: "one" },
    { label: "This one and those after it", value: "future" },
    { label: "All of them", value: "all" },
  ];
  return sheet(title, scopes, { note });
}

async function askDelete(e) {
  const note = e.attendees.length ? "The people invited get an email that it's canceled." : undefined;
  let scope;
  if (e.repeats) scope = await askScope(e, "Delete which?", note);
  else {
    const sure = [{ label: "Delete the event", value: "one", icon: "delete", danger: true }];
    scope = await sheet(titleOf(e), sure, { note });
  }
  if (!scope) return;
  say("Deleting…");
  try {
    await ask("DELETE", `/api/events/${e.id}`, { scope, zone: ZONE(), span: shownSpan(), remote: e.remote });
  } catch (error) {
    say("It wasn't deleted");
    throw error;
  }
  forgetRead();
  if (open === e.id) await leave();
  say("Deleted");
}
