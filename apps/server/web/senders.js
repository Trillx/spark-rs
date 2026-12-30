// Who mail is from: accepting and blocking senders, and leaving mailing
// lists. What they come to is in src/senders.rs.
import { bringUpToDate, leaving, say, toast } from "./actions.js";
import { ask } from "./common.js";
import { redraw } from "./list.js";
import { refreshMail } from "./reader.js";
import { sheet } from "./sheet.js";

const TOLD = {
  accepted: { sender: "Sender accepted", all: "New senders accepted" },
  blocked: { sender: "Sender blocked", all: "New senders blocked" },
};

const screen = ({ sender, domain }) => (domain ? { domain } : { sender });

/**
 * Accepts or blocks ("accepted", "blocked") a `sender`, everyone at a
 * `domain`, or everyone who waits (in `account`, or in any). With `done`,
 * that conversation is marked done too. Offers Undo.
 */
export async function judge(decision, { sender, domain, account, done }) {
  const all = !sender && !domain;
  const asked = all
    ? { everyone: decision, account }
    : { changes: [{ screen: screen({ sender, domain }), decision }] };
  const { undo } = await ask("POST", "/api/gatekeeper", asked);
  const { was } = done ? await ask("POST", "/api/mail", { ids: [done], change: "done" }) : {};
  const told = domain ? `Everyone at ${domain} ${decision}` : TOLD[decision][all ? "all" : "sender"];
  toast(done ? `${told}, marked done` : told, {
    act: async () => {
      if (was) await ask("POST", "/api/undo", was);
      await ask("POST", "/api/gatekeeper", { changes: undo });
      await refreshMail();
    },
  });
}

/** `judge` for conversations `ids`, which leave the list they're in. */
export async function judgeAway(ids, decision, who) {
  for (const id of ids) leaving.add(id);
  redraw();
  try {
    await judge(decision, who);
  } finally {
    await bringUpToDate();
    for (const id of ids) leaving.delete(id);
    redraw();
  }
}

/**
 * Asks whom to block for mail from `address`. Resolves to that, or
 * `undefined`. Everyone at the domain is offered while the sender waits:
 * one who was accepted would stay so, whatever's decided about the domain.
 */
export const askBlock = ({ from, address, domain, waiting }) =>
  sheet(
    `Block ${from || address}?`,
    [
      { label: `Block ${address}`, value: { sender: address }, icon: "block", danger: true },
      waiting && domain && { label: `Block everyone at ${domain}`, value: { domain }, icon: "block", danger: true },
    ],
    { note: "Their mail goes to Blocked, from now on too." },
  );

/** Leaves the mailing list email `id` came from, after asking. */
export async function unsubscribe({ id, from, address }) {
  const sure = await sheet(
    "Unsubscribe?",
    [{ label: `Unsubscribe from ${from || address}`, value: true, icon: "unsubscribe" }],
    { note: "This asks the mailing list to take you off it." },
  );
  if (!sure) return;
  say("Unsubscribing…");
  let result;
  try {
    result = await ask("POST", `/api/mail/${id}/unsubscribe`);
  } catch (error) {
    // In its place, rather than beside it.
    return toast(`Couldn't unsubscribe. ${error.message}`, { ms: 12_000 });
  }
  if (result.kind === "page") {
    say("Finish on the list's page");
    await sheet("Finish on the list's page", [{ label: "Open the page", href: result.url, icon: "link" }], {
      note: "This list has you confirm there.",
    });
  } else say(result.kind === "email" ? `Asked ${result.to} to take you off the list` : "Unsubscribed");
}
