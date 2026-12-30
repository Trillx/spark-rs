// The other apps the user connected for the assistant. The server holds the
// sign-ins and asks the apps, so what's connected here is there on every device.
import { toast } from "./actions.js";
import { $, acts, ask, el, icon, problem } from "./common.js";
import { sheet } from "./sheet.js";

/** What opens one of them, by its address in the app. */
export const CONNECTION = /^connection-(\d+)$/;
/** What opens the form for a new one. */
export const CONNECT = "connect";

const RULES = { allow: "Goes ahead", ask: "Asks you first", off: "Off" };
/** Rows of tools shown before the user looks for one. */
const MANY = 12;

/** Goes to another address in this one's place, and back. */
let go;
let back;
export const onConnected = (goTo, goBack) => ([go, back] = [goTo, goBack]);

const stateOf = ({ signedOut, problem: why, tools, on }) => {
  if (signedOut) return "Sign in to use it";
  if (why) return why;
  const count = `${tools} ${tools === 1 ? "tool" : "tools"}`;
  return on === tools ? count : `${on} of ${count} on`;
};

// ---- the list, in Settings ----

export async function showConnections() {
  const all = await ask("GET", "/api/connections");
  $("connections").replaceChildren(
    ...all.map((one) => {
      const bad = one.signedOut || one.problem;
      const said = el("span", "name", el("strong", "", one.name), el("span", bad ? "bad" : "quiet", stateOf(one)));
      const row = el("a", "choice", icon("link"), said, icon("next"));
      row.href = `#connection-${one.id}`;
      return row;
    }),
  );
  $("connections").hidden = !all.length;
}

// ---- a new one ----

/** Ends the wait for a sign-in in the browser. */
let waits;

export function openConnect() {
  $("connect-form").reset();
  $("connect-form").hidden = false;
  $("connect-sign-in").replaceChildren();
}

/** Stops what the views here are at. */
export function leaveConnections() {
  waits?.();
  waits = undefined;
}

acts($("connect-form"), "submit", async () => {
  const asked = { url: $("connect-url").value, key: $("connect-key").value };
  const { id, signIn } = await ask("POST", "/api/connections", asked);
  document.activeElement?.blur();
  if (!signIn) return go(`connection-${id}`);
  $("connect-form").hidden = true;
  offerSignIn($("connect-sign-in"), id, signIn, () => go(`connection-${id}`));
});

/** Shows the way to the app's own sign-in, and runs `then` once the server says it worked. */
function offerSignIn(box, id, page, then) {
  const link = el("a", "go", "Sign in");
  Object.assign(link, { href: page, target: "_blank", rel: "noopener noreferrer" });
  const says = el("p", "quiet", `You'll sign in at ${new URL(page).host}. Come back here when it says it's connected.`);
  box.replaceChildren(says, link);
  link.addEventListener("click", () => {
    link.textContent = "Open the sign-in again";
    link.classList.add("again");
    says.textContent = "Waiting for you to sign in…";
  });
  leaveConnections();
  let ended = false;
  let timer;
  const look = async () => {
    // Asleep, or under the browser, it looks again once it's back.
    const one = document.hidden ? undefined : await ask("GET", `/api/connections/${id}`).catch(() => undefined);
    if (ended) return;
    if (!one || one.signedOut) timer = setTimeout(look, 1_500);
    else {
      leaveConnections();
      toast(`${one.name} is connected`, { ms: 4_000 });
      then();
    }
  };
  waits = () => {
    ended = true;
    clearTimeout(timer);
  };
  timer = setTimeout(look, 1_500);
}

// ---- one of them ----

/** The one that's open, as the server has it. */
let shown;
export const connectionTitle = () => shown?.name ?? "Connection";

let titled;
/** Tells `told` when the open one's name is known. */
export const onNamed = (told) => (titled = told);

export async function openConnection(id) {
  if (shown?.id !== id) {
    shown = undefined;
    $("tool-search").value = "";
    $("connection-body").hidden = true;
    $("connection-sign-in").replaceChildren();
  }
  take(await ask("GET", `/api/connections/${id}`));
}

function take(one) {
  shown = one;
  titled?.();
  $("connection-body").hidden = false;
  const bad = one.signedOut || one.problem;
  $("connection-state").className = bad ? "bad" : "quiet";
  $("connection-state").textContent = one.signedOut
    ? "It wants you to sign in before the assistant can use it."
    : (one.problem ?? `Connected at ${one.address}. ${stateOf(one)}.`);
  $("connection-again").hidden = !one.signedOut || !!$("connection-sign-in").childElementCount;
  $("connection-again").textContent = one.pasted ? "Paste a new key" : "Sign in";
  // Never signed in to, there's nothing to set yet.
  const empty = one.signedOut && !one.list.length;
  for (const id of ["connection-rules", "connection-read", "connection-tools"]) $(id).hidden = empty;
  $("connection-lookups").value = one.lookups;
  $("connection-changes").value = one.changes;
  showTools();
}

const change = async (changes) => take(await ask("PUT", `/api/connections/${shown.id}`, changes));

const ruleOf = (tool) => tool.rule ?? (tool.looks ? shown.lookups : shown.changes);

function showTools() {
  const wanted = $("tool-search").value.toLowerCase().split(/\s+/).filter(Boolean);
  const fits = ({ title, name, does }) => {
    const text = `${title} ${name} ${does}`.toLowerCase();
    return wanted.every((word) => text.includes(word));
  };
  const groups = [
    ["Looks things up", shown.list.filter((t) => t.looks && fits(t))],
    ["Makes changes", shown.list.filter((t) => !t.looks && fits(t))],
  ];
  const made = groups.flatMap(([heading, tools]) => {
    if (!tools.length) return [];
    const rows = el("div", "card tools-of", ...tools.map(toolRow));
    if (!wanted.length && tools.length > MANY) {
      for (const row of [...rows.children].slice(MANY)) row.hidden = true;
      const more = el("button", "more", `Show all ${tools.length}`);
      more.addEventListener("click", () => {
        for (const row of rows.children) row.hidden = false;
        more.remove();
      });
      rows.append(more);
    }
    return [el("h3", "", heading), rows];
  });
  if (!made.length) made.push(el("p", "quiet", wanted.length ? "No tool fits that." : "It has no tools."));
  $("tool-search").hidden = shown.list.length <= MANY;
  $("connection-tools").replaceChildren(...made);
}

function toolRow(tool) {
  const rule = ruleOf(tool);
  const row = el(
    "button",
    "choice",
    el("span", "name", el("strong", "", tool.title), el("span", "quiet", tool.does)),
    el("span", `rule ${rule}`, RULES[rule]),
  );
  acts(row, "click", async () => {
    const kind = tool.looks ? shown.lookups : shown.changes;
    const choice = (value, label) => ({ label, value, on: (tool.rule ?? "same") === value });
    const rule = await sheet(
      tool.title,
      [
        choice("same", `Like the others: ${RULES[kind].toLowerCase()}`),
        choice("allow", "Go ahead without asking"),
        choice("ask", "Ask me first"),
        choice("off", "Off"),
      ],
      { note: tool.does },
    );
    if (rule) await change({ tool: { name: tool.name, rule: rule === "same" ? null : rule } });
  });
  return row;
}

$("tool-search").addEventListener("input", showTools);
for (const kind of ["lookups", "changes"]) {
  $(`connection-${kind}`).addEventListener("change", (e) =>
    change({ [kind]: e.target.value }).catch((error) => {
      e.target.value = shown[kind];
      problem(error);
    }),
  );
}

acts($("connection-again"), "click", async () => {
  const { id, pasted } = shown;
  let key;
  if (pasted) {
    const field = { type: "password", autocomplete: "off", label: "The new key" };
    key = await sheet("Paste a new key", [], { field, done: "Use it" });
    if (!key) return;
  }
  const { signIn } = await ask("POST", `/api/connections/${id}/sign-in`, { key: key ?? "" });
  if (!signIn) return openConnection(id);
  $("connection-again").hidden = true;
  offerSignIn($("connection-sign-in"), id, signIn, () => {
    $("connection-sign-in").replaceChildren();
    openConnection(id).catch(problem);
  });
});

acts($("connection-read"), "click", async () => {
  take(await ask("POST", `/api/connections/${shown.id}/tools`));
  toast("Up to date", { ms: 2_000 });
});

acts($("connection-rename"), "click", async () => {
  const field = { type: "text", value: shown.name, maxLength: 40, label: "Its name" };
  const name = await sheet("Rename it", [], { field, done: "Save", note: "You can call it by this name when you ask the assistant." });
  if (name) await change({ name });
});

acts($("connection-remove"), "click", async () => {
  const { id, name } = shown;
  const sure = await sheet(`Disconnect ${name}?`, [{ label: "Disconnect it", value: true, icon: "delete", danger: true }], {
    note: "The assistant can't use it anymore, on any of your devices. Nothing changes in the app itself.",
  });
  if (!sure) return;
  await ask("DELETE", `/api/connections/${id}`);
  shown = undefined;
  back();
});
