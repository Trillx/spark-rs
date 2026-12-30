// An invitation: the event an email carries, on a card in place of its body,
// with the user's answer. As the desktop app's InviteCard.tsx has it.
import { ask, el, icon, problem } from "./common.js";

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
function service(link) {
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

const line = (name, ...what) => el("div", "detail", icon(name), el("div", "", ...what));

function peopleLine({ organizer, attendees }) {
  const all = [organizer && { ...organizer, note: "Organizer" }, ...attendees].filter(Boolean);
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
  const answers = el("div", "rsvp");

  const choose = async (answer) => {
    const before = invite.answer;
    invite.answer = answer;
    show();
    try {
      problem();
      await ask("POST", `/api/mail/${id}/answer`, { answer });
    } catch (error) {
      invite.answer = before;
      show();
      problem(new Error(`Your answer wasn't sent. ${error.message}`));
    }
  };
  /** Shows the three answers, or the one that was given. */
  const show = (changing) => {
    const given = !changing && ANSWERS[invite.answer];
    if (given) {
      const change = el("button", "plain", "Change");
      change.addEventListener("click", () => show(true));
      return answers.replaceChildren(el("strong", invite.answer, icon(given.icon), given.given), change);
    }
    answers.replaceChildren(
      ...Object.entries(ANSWERS).map(([answer, { label, icon: name }]) => {
        const button = el("button", answer, icon(name), label);
        button.addEventListener("click", () => choose(answer));
        return button;
      }),
    );
  };
  if (invite.canAnswer) show();

  const [told, tone] = news(invite) ?? [];
  let call;
  if (/^https?:/i.test(invite.callLink ?? "")) {
    call = el("a", "", `Join with ${service(invite.callLink)}`);
    Object.assign(call, { href: invite.callLink, target: "_blank", rel: "noopener noreferrer" });
  }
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
    invite.canAnswer && answers,
    call && line("video", call),
    invite.location && line("place", invite.location),
    peopleLine(invite),
    about && line("text", about),
  );
}
