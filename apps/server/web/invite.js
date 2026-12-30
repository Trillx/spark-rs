// An invitation: the event an email carries, on a card in place of its body,
// with the user's answer. As the desktop app's InviteCard.tsx has it. Events
// in the calendar show some of the same.
import { ask, el, icon, problem, server } from "./common.js";
import { dateText, eventDays } from "./dates.js";

const DAY_MS = 86_400_000;
/** People shown before "N more". */
const PEOPLE = 6;

const ANSWERS = {
  accepted: { label: "Accept", given: "You're going", icon: "done" },
  tentative: { label: "Maybe", given: "You might go", icon: "someday" },
  declined: { label: "Decline", given: "You're not going", icon: "close" },
};
const SAID = { accepted: "Going", tentative: "Maybe", declined: "Not going" };

/** All-day and floating times are as written, read as UTC; others show in local time. */
const zoneOf = ({ allDay, floating }) => (allDay || floating ? "UTC" : undefined);

/** "Tue, Jan 6, 10:00 – 10:45 AM", or with "all day". */
function times(invite) {
  const { start, end, allDay } = invite;
  const timeZone = zoneOf(invite);
  const format = (options) => new Intl.DateTimeFormat(undefined, { ...options, timeZone });
  const day = format({ weekday: "short", month: "short", day: "numeric" });
  const time = format({ hour: "numeric", minute: "2-digit" });
  // An all-day event ends the day after its last.
  const last = allDay && end ? Math.max(start, end - DAY_MS) : (end ?? start);
  const oneDay = day.format(start) === day.format(last);
  if (allDay) return `${oneDay ? day.format(start) : `${day.format(start)} – ${day.format(last)}`}, all day`;
  const from = `${day.format(start)}, ${time.format(start)}`;
  if (last === start) return from;
  return oneDay
    ? `${day.format(start)}, ${time.formatRange(start, last)}`
    : `${from} – ${day.format(last)}, ${time.format(last)}`;
}

/** "Google Meet", "Zoom" and so on, or else where the link goes. */
export function service(link) {
  const { hostname } = new URL(link);
  const on = (domain) => hostname === domain || hostname.endsWith(`.${domain}`);
  if (on("meet.google.com")) return "Google Meet";
  if (on("teams.microsoft.com") || on("teams.live.com")) return "Microsoft Teams";
  if (on("zoom.us") || on("zoomgov.com")) return "Zoom";
  if (on("webex.com")) return "Webex";
  return hostname;
}

/** What the email says of the event, unless it asks the user to it. */
function news({ kind, canceled, organizer, attendees }) {
  const name = attendees[0]?.name ?? "Someone";
  if (kind === "reply") {
    const { answer } = attendees[0] ?? {};
    const did = { accepted: "accepted", tentative: "might come to", declined: "declined" }[answer] ?? "replied to";
    return [`${name} ${did} this event`, answer];
  }
  if (kind === "proposal") return [`${name} proposed a new time`, "tentative"];
  if (kind === "cancellation" || canceled) {
    return [organizer ? `${organizer.name} canceled this event` : "The event was canceled", "declined"];
  }
}

/** A link to an event's call, or nothing if it has none. */
export function joinLink(link, label) {
  if (!/^https?:/i.test(link ?? "")) return undefined;
  const made = el("a", "", label ?? `Join with ${service(link)}`);
  return Object.assign(made, { href: link, target: "_blank", rel: "noopener noreferrer" });
}

/** The people of an event, its organizer first. */
export const peopleOf = ({ organizer, attendees }) =>
  [organizer && { ...organizer, note: "Organizer" }, ...attendees.filter((p) => p.address !== organizer?.address)].filter(
    Boolean,
  );

export const line = (name, ...what) => el("div", "detail", icon(name), el("div", "", ...what));

export function peopleLine(event) {
  const all = peopleOf(event);
  if (!all.length) return undefined;
  const person = ({ name, address, answer, note }) => {
    const said = note ?? SAID[answer];
    return el("div", "", name || address, said && el("span", "quiet", ` · ${said}`));
  };
  const box = line("people", ...all.slice(0, PEOPLE).map(person));
  if (all.length > PEOPLE) {
    const more = el("button", "plain", `${all.length - PEOPLE} more`);
    more.addEventListener("click", () => more.replaceWith(...all.slice(PEOPLE).map(person)));
    box.lastChild.append(more);
  }
  return box;
}

/**
 * The answers to an event, or the one that was given (`answer`). `send` tells
 * the organizer the one that's chosen, which goes back if that fails.
 */
export function answerButtons(answer, send) {
  const box = el("div", "rsvp");
  const choose = async (chosen) => {
    const before = answer;
    answer = chosen;
    show();
    try {
      problem();
      await send(chosen);
    } catch (error) {
      answer = before;
      show();
      problem(new Error(`Your answer wasn't sent. ${error.message}`));
    }
  };
  const show = (changing) => {
    const given = !changing && ANSWERS[answer];
    if (given) {
      const change = el("button", "plain", "Change");
      change.addEventListener("click", () => show(true));
      return box.replaceChildren(el("strong", answer, icon(given.icon), given.given), change);
    }
    box.replaceChildren(
      ...Object.entries(ANSWERS).map(([name, { label, icon: sign }]) => {
        const button = el("button", name, icon(sign), label);
        button.addEventListener("click", () => choose(name));
        return button;
      }),
    );
  };
  show();
  return box;
}

/** The card for the `invite` of email `id`. */
export function inviteCard(id, invite) {
  const part = (options) =>
    new Intl.DateTimeFormat(undefined, { ...options, timeZone: zoneOf(invite) }).format(invite.start);
  const tile = el(
    "div",
    "date",
    el("span", "", part({ month: "short" })),
    el("strong", "", part({ day: "numeric" })),
    el("span", "", part({ weekday: "short" })),
  );
  tile.ariaHidden = "true";
  const send = async (answer) => {
    await ask("POST", `/api/mail/${id}/answer`, { answer });
    invite.answer = answer;
  };

  const [told, tone] = news(invite) ?? [];
  const call = joinLink(invite.callLink);
  // What else is on then.
  const day = server.calendar && !invite.floating && el("a", "", "See that day in your calendar");
  if (day) day.href = `#calendar-${dateText(eventDays(invite).first)}`;
  const about = invite.description?.trim() && el("div", "described", invite.description.trim());
  about?.addEventListener("click", () => about.classList.add("whole"));
  return el(
    "section",
    "invite",
    told && el("p", `told ${tone ?? ""}`, told),
    el(
      "div",
      "event",
      tile,
      el(
        "div",
        "",
        el("strong", "", invite.summary || "No title"),
        el("span", "quiet", times(invite) + (invite.repeats ? " · Repeats" : "")),
      ),
    ),
    invite.canAnswer && answerButtons(invite.answer, send),
    call && line("video", call),
    invite.location && line("place", invite.location),
    peopleLine(invite),
    about && line("text", about),
    day && line("invitations", day),
  );
}
