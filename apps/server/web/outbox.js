// The Scheduled list: mail waiting for its time to go out, or for its mail
// server to be reached.
import { bringUpToDate, say } from "./actions.js";
import { $, acts, ask, avatar, el, icon, whenDue } from "./common.js";
import { askLater } from "./later.js";
import { sheet } from "./sheet.js";

export async function showOutbox() {
  const waiting = await ask("GET", "/api/outbox");
  const looks = JSON.stringify([new Date().toDateString(), waiting]);
  if ($("scheduled").looks === looks) return;
  $("scheduled").looks = looks;
  $("scheduled").replaceChildren(
    waiting.length
      ? el("section", "card rows", ...waiting.map(row))
      : el("p", "empty", icon("later"), "Nothing waits to be sent."),
  );
}

function row(send) {
  const { to, subject, at, later, failed } = send;
  const due = failed ? `Not sent yet: ${failed}` : `Goes ${whenDue(at).replace(/^T/, "t")}`;
  const made = el(
    "button",
    "mail",
    avatar(to, to),
    el(
      "span",
      "said",
      el("span", "who", el("strong", "", `To: ${to}`)),
      el("span", "subject", subject || "No subject"),
      el("span", failed ? "snippet due bad" : "snippet due", icon(later ? "later" : "sent"), due),
    ),
  );
  acts(made, "click", () => choose(send));
  return made;
}

async function choose({ id, subject, later, failed }) {
  const chosen = await sheet(
    subject || "No subject",
    [
      { label: failed ? "Try again now" : "Send now", value: "now", icon: "sent" },
      later && { label: "Change the time…", value: "later", icon: "later" },
      { label: "Edit", value: "edit", icon: "compose" },
      { label: "Move to Drafts", value: "keep", icon: "drafts" },
    ],
    { note: failed },
  );
  const path = `/api/outbox/${id}`;
  if (chosen === "now") {
    await ask("PUT", path, { at: null });
    say("Sending…");
  }
  if (chosen === "later") {
    const at = await askLater("Send later");
    if (!at) return;
    await ask("PUT", path, { at });
    say(`Goes ${whenDue(at).replace(/^T/, "t")}`);
  }
  if (chosen === "edit" || chosen === "keep") {
    const { draft } = await ask("DELETE", path);
    if (chosen === "edit") return void (location.hash = `draft-${draft}`);
    say("Moved to Drafts");
  }
  if (chosen) await bringUpToDate();
}
