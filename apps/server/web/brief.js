// "Catch me up", over the Inbox's cards: what's new in a few lines, and what
// needs the user first. The server has the AI write it (src/brief.rs), and
// says what the user has seen to since.
import { bringUpToDate, perform } from "./actions.js";
import { $, acts, ask, avatar, el, icon, lines, problem, still, when } from "./common.js";
import { leave } from "./gestures.js";
import { List, accountMark, beside, foldCard, folded, scope } from "./list.js";

/** With fewer unread conversations, the Inbox says it all by itself. */
const ENOUGH = 3;
/** How soon to look again after losing the connection. */
const AGAIN_MS = 1_000;

const NAME = "brief";
const path = (name) => (scope() === undefined ? name : `${name}?account=${scope()}`);

class Brief extends List {
  /** What it's following as it's written: { ends, of }. */
  following;

  get picks() {
    return false;
  }

  /** Takes what the Inbox has. */
  take({ accounts, brief }) {
    const { following } = this;
    if (following && following.of !== scope()) following.ends.abort();
    // The lines it follows may be ahead.
    else if (following && brief?.kept?.state === "writing") brief.kept = this.data.brief.kept;
    this.data = { accounts, brief };
    this.render();
    if (brief?.kept?.state === "writing") this.follow();
  }

  /** Shows `kept` in place of what there is. */
  say(kept) {
    const [had, said] = [new Set(this.slots.keys()), this.box.querySelector(".gist")];
    this.data = { ...this.data, brief: { ...this.data.brief, kept } };
    this.render();
    if (still()) return;
    const come = [...this.slots].filter(([id]) => !had.has(id)).map(([, slot]) => slot);
    const gist = !said && this.box.querySelector(".gist");
    for (const made of gist ? [gist, ...come] : come) {
      made.animate([{ opacity: 0, transform: "translateY(10px)" }, {}], {
        duration: 380,
        easing: "cubic-bezier(0.2, 0.8, 0.2, 1)",
      });
    }
  }

  /** Shows it as it's written. */
  async follow() {
    if (this.following) return;
    const following = (this.following = { ends: new AbortController(), of: scope() });
    try {
      for await (const kept of lines(path("/api/brief/live"), following.ends)) {
        if (scope() !== following.of) break;
        this.say(kept);
      }
    } catch {
      // The phone went to sleep, or offline.
    }
    this.following = undefined;
    if (this.data.brief?.kept?.state === "writing" && !document.hidden) setTimeout(bringUpToDate, AGAIN_MS);
  }

  row(row, act) {
    if (row.text === undefined) return super.row(row, act);
    const who = row.from || row.address || "No sender";
    const tick = el("button", "tick", icon("done"));
    tick.ariaLabel = `Mark ${who} done`;
    tick.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      act("done");
    });
    const made = el(
      "a",
      row.unread ? "mail point unread" : "mail point",
      avatar(row.sender, row.address),
      el(
        "span",
        "said",
        el("span", "who", row.unread && el("span", "sr", "Unread. "), el("strong", "", who), accountMark(row, this.accounts)),
        el("span", "", row.text),
      ),
      tick,
    );
    made.href = `#mail-${row.id}`;
    made.draggable = false;
    return made;
  }
}

const brief = new Brief($("brief"), undefined, ({ brief: now }, slot) => {
  if (now?.kept) return [keptCard(now.kept, now.fresh, slot)];
  return now?.fresh >= ENOUGH ? [offer(now.fresh)] : [];
});
beside.push(brief);
document.addEventListener("visibilitychange", () => document.hidden && brief.following?.ends.abort());

/** Has the AI read what's unread. */
async function catchUp() {
  if (folded.has(NAME)) foldCard(NAME, brief.box.firstElementChild, brief);
  brief.data.brief.fresh = 0;
  brief.say({ state: "writing", at: Date.now(), items: [], handled: 0 });
  try {
    const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
    await ask("POST", "/api/brief", { account: scope(), zone });
    brief.follow();
  } catch (error) {
    await bringUpToDate();
    problem(error);
  }
}

/** Puts it away until there's more to catch up on. */
function away(label) {
  const button = el("button", "all", icon("close"));
  button.ariaLabel = label;
  acts(button, "click", async () => {
    await ask("DELETE", path("/api/brief"));
    await bringUpToDate();
  });
  return button;
}

function offer(fresh) {
  const start = el("button", "fold", icon("assistant"), "Catch me up", el("span", "total", `${fresh} unread`), icon("next"));
  acts(start, "click", catchUp);
  return el("section", "card brief", el("h2", "", start, away("Not now")));
}

/** Where more is on its way. */
const COMING = el("div", "coming", ...[1, 2].map(() => el("div", "", el("span"), el("span", "", el("i"), el("i")))));
COMING.ariaHidden = "true";

function keptCard({ at, state, problem: why, about, older, missed, gist, items, handled, rest }, fresh, slot) {
  const staying = brief.staying(items);
  const seen = handled + items.length - staying.length;
  const shut = folded.has(NAME);
  const names = [...new Set(staying.map((row) => row.from || row.address))].slice(0, 5);
  const fold = el(
    "button",
    "fold",
    icon("assistant"),
    "Catch me up",
    staying.length > 0 && el("span", "total", staying.length),
    shut && el("span", "whose", names.join(", ")),
    icon("down"),
  );
  fold.ariaExpanded = String(!shut);
  fold.addEventListener("click", () => foldCard(NAME, made, brief));
  const made = el("section", "card brief", el("h2", "", fold, away("Put this away")));
  if (shut) return made;

  const writing = state === "writing";
  const reads = el("p", "thinks", el("span", "orb"), el("span", "doing", about ? `Reading ${about} conversations…` : "Reading your mail…"));
  const line = !seen ? gist : staying.length ? `${seen} seen to, ${staying.length} to go.` : "That’s all seen to.";
  if (line) made.append(el("p", "gist", line));
  else if (writing) made.append(reads);
  for (const [heading, rows] of [
    ["Needs you", staying.filter((row) => row.needs)],
    ["Good to know", staying.filter((row) => !row.needs)],
  ]) {
    if (rows.length) made.append(el("h3", "", heading), ...rows.map(slot));
  }
  if (writing) {
    made.append(COMING);
    return made;
  }
  const left = rest ? brief.staying(rest.rows) : [];
  if (left.length) made.append(restOf(rest.text, left, slot));
  const again = el("button", "plain", state === "failed" ? "Try again" : `Update (${fresh} new)`);
  acts(again, "click", catchUp);
  if (state === "failed") made.append(el("p", "bad", why));
  const notes = [`As of ${when(at)}`, older && `${older} older left out`, missed && `${missed} not in here`];
  const note = el("span", "quiet", notes.filter(Boolean).join(" · "));
  made.append(el("div", "as-of", note, (state === "failed" || fresh > 0) && again));
  return made;
}

/** Whether what needn't be looked at shows. */
let restOpen = false;

function restOf(text, rows, slot) {
  const names = [...new Set(rows.map((row) => row.from || row.address))].join(", ");
  const tick = el("button", "tick", icon("done"));
  tick.ariaLabel = rows.length > 1 ? `Mark all ${rows.length} done` : "Mark it done";
  acts(tick, "click", async () => {
    await leave(made);
    await perform(rows.map((row) => row.id), "done");
  });
  const summary = el(
    "summary",
    "",
    el("span", "avatar", rows.length),
    el("span", "said", el("span", "", text || "The rest"), el("span", "snippet", names)),
    tick,
  );
  const made = el("details", "rest", summary, ...rows.map(slot));
  made.open = restOpen;
  made.addEventListener("toggle", () => (restOpen = made.open));
  return made;
}
