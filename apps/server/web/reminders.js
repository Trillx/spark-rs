// The Reminders list: mail that comes back at a time, unless it was answered.
import { bringUpToDate, movedReminder, perform, toast, undoRemind } from "./actions.js";
import { $, acts, ask, avatar, el, icon } from "./common.js";
import { askLater, remindText } from "./later.js";
import { sheet } from "./sheet.js";

export async function showReminders() {
  const reminders = await ask("GET", "/api/reminders");
  const looks = JSON.stringify([new Date().toDateString(), reminders]);
  if ($("reminders").looks === looks) return;
  $("reminders").looks = looks;
  const card = (title, some) => (some.length ? [el("h2", "period", title), el("section", "card rows", ...some.map(row))] : []);
  $("reminders").replaceChildren(
    ...(reminders.length
      ? [...card("In your Inbox", reminders.filter((r) => r.due)), ...card("To come", reminders.filter((r) => !r.due))]
      : [el("p", "empty", icon("remind"), "No reminders. Set one under More on an email, or when you write one.")]),
  );
}

function row(reminder) {
  const { who, address, subject, onReceived } = reminder;
  const made = el(
    "button",
    "mail",
    avatar(who, address ?? who),
    el(
      "span",
      "said",
      el("span", "who", el("strong", "", onReceived ? who : `To: ${who}`)),
      el("span", "subject", subject || "No subject"),
      el("span", "snippet due", icon("remind"), remindText(reminder)),
    ),
  );
  acts(made, "click", () => choose(reminder));
  return made;
}

async function choose({ id, subject, email, due, at }) {
  const chosen = await sheet(subject || "No subject", [
    email && { label: "Open the email", value: "open", icon: "text" },
    due && { label: "Done", value: "done", icon: "done" },
    { label: due ? "Remind me again…" : "Change the time…", value: "later", icon: "remind" },
    { label: "Remove the reminder", value: "remove", icon: "delete", danger: true },
  ]);
  if (chosen === "open") return void (location.hash = `mail-${email}`);
  if (chosen === "done" && email) return void (await perform([email], "done"));
  const path = `/api/reminders/${id}`;
  if (chosen === "done") {
    await ask("PUT", path, { at: null });
    toast("Marked done", { act: () => ask("PUT", path, { at }) });
  }
  if (chosen === "later") {
    const time = await askLater("Remind me");
    if (!time) return;
    await ask("PUT", path, { at: time });
    movedReminder(time, () => ask("PUT", path, { at }));
  }
  if (chosen === "remove") {
    const changes = await ask("DELETE", path);
    toast("Reminder removed", { act: undoRemind(changes) });
  }
  if (chosen) await bringUpToDate();
}
