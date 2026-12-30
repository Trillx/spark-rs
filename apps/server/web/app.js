import { ACTIONS, SWIPES, onChange, toast } from "./actions.js";
import { ASSISTANT, onChat, openAssistant, pickChat, showChats } from "./assistant.js";
import "./brief.js";
import { CALENDAR, calendarTitle, onMonth, openCalendar, showCalendar } from "./calendar.js";
import {
  CONNECT,
  CONNECTION,
  connectionTitle,
  leaveConnections,
  onConnected,
  onNamed,
  openConnect,
  openConnection,
  showConnections,
} from "./connections.js";
import { $, acts, ask, el, keepCredential, pref, problem, server, setPref, still, when } from "./common.js";
import { EVENT, closeEvent, onEventLeft, openEvent } from "./event.js";
import { pullToRefresh } from "./gestures.js";
import {
  badge,
  listTitle,
  openInbox,
  openList,
  openSearch,
  picking,
  redraw,
  refreshLists,
  showAccounts,
  showFolders,
  stopPicking,
} from "./list.js";
import { WRITES, leaveComposer, onClose, openComposer, unfinished } from "./compose.js";
import { showOutbox } from "./outbox.js";
import { PLANS, leavePlan, onPlanned, openPlan, unplanned } from "./plan.js";
import { showReminders } from "./reminders.js";
import { showProvider } from "./provider.js";
import { showQuiet } from "./quiet.js";
import { closeMail, onLeave, openMail } from "./reader.js";
import { closeSheet } from "./sheet.js";

const ios =
  /iPhone|iPad/.test(navigator.userAgent) ||
  // iPads say they're Macs.
  (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
const installed = navigator.standalone || matchMedia("(display-mode: standalone)").matches;

/** An email's address in the app, which its notification has for a tag. */
const MAIL = /^mail-(\d+)$/;
const LIST = /^list-(.+)$/;
/** A chat's, for the notification of its answer. */
const CHAT = /^chat-(\w+)$/;
/** The notifications that open something. */
const OPENS = /^(?:(?:mail|draft|event)-\d+|scheduled)$/;
/** The ones about an email that didn't go out. */
const UNSENT = /^(?:draft-\d+|scheduled|unsent)$/;

function row(title, text, at) {
  return el(
    "li",
    "",
    el("div", "", el("strong", "", title), el("span", "", text)),
    at && el("time", "", when(at)),
  );
}

const canPush = "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;
let state;

const keyBytes = (key) =>
  Uint8Array.from(atob(key.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));

async function subscription() {
  if (!canPush) return null;
  return (await navigator.serviceWorker.ready).pushManager.getSubscription();
}

/** Subscribes to the server's key, dropping a subscription to another one. */
async function subscribe() {
  const { pushManager } = await navigator.serviceWorker.ready;
  const key = keyBytes(state.pushKey);
  const old = await pushManager.getSubscription();
  const oldKey = old?.options.applicationServerKey;
  if (old && !(oldKey && new Uint8Array(oldKey).every((byte, i) => byte === key[i]))) {
    await old.unsubscribe();
  }
  const made = await pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  await ask("PUT", "/api/push", made.toJSON());
}

function showPush(on) {
  const blocked = canPush && Notification.permission === "denied";
  $("push-state").textContent = !canPush
    ? "This browser can't show notifications."
    : on
      ? "On for this device."
      : blocked
        ? "Blocked for spark-rs. Allow them in this device's settings, then come back."
        : "Off for this device.";
  $("push-on").hidden = !canPush || blocked || on;
  $("push-off").hidden = !on;
  $("test").hidden = !on;
}

function showSettings() {
  $("notify").value = state.settings.notify;
  $("events").value = state.settings.events ? "on" : "off";
  $("events-row").hidden = !state.calendar;
  showQuiet(state.quiet, state.calendar && state.settings.events);
  $("gatekeeper").value = state.gatekeeper;
  $("badge").value = state.settings.badge;
  $("recent").replaceChildren(
    ...state.recent.map(({ title, body, at, tag }) => {
      if (!OPENS.test(tag)) return row(title, body, at);
      const link = el("a", "", title);
      link.href = `#${tag}`;
      return row(link, body, at);
    }),
  );
  $("no-recent").hidden = state.recent.length > 0;
  $("accounts").replaceChildren(
    ...state.accounts.map(({ label, email, status }) => {
      const text = !status.signedIn
        ? `Not signed in. On your server, run: spark-server sign-in ${email}`
        : (status.problem ?? (status.lastSync ? email : `${email}\nChecking for mail…`));
      const li = row(label, text, status.problem ? null : status.lastSync);
      li.classList.toggle("bad", !status.signedIn || !!status.problem);
      return li;
    }),
  );
  $("devices").replaceChildren(
    ...state.devices.map((d) => {
      const text = d.computer
        ? "Computer"
        : `${d.current ? "This device. " : ""}Notifications ${d.push ? "on" : "off"}`;
      const li = row(d.name, text);
      const remove = el("button", "", "Remove");
      remove.ariaLabel = `Remove ${d.name}`;
      acts(remove, "click", async () => {
        if (!confirm(`Remove ${d.name}? It'll need a new pairing code to come back.`)) return;
        if (d.current) await (await subscription())?.unsubscribe();
        await ask("DELETE", `/api/devices/${d.id}`);
        await load();
      });
      li.append(remove);
      return li;
    }),
  );
  showAdded();
}

/** The devices there were when the code that shows was made. */
let devicesBefore;

acts($("add-device"), "click", async () => {
  const { code } = await ask("POST", "/api/pairing");
  devicesBefore = new Set(state.devices.map((d) => d.id));
  $("own-address").textContent = location.host;
  $("new-code").textContent = code;
  $("add-device").textContent = "New code";
  $("adding-device").hidden = false;
  $("device-added").hidden = true;
});

/** Says the device that the code was for is in, once it is. */
function showAdded() {
  const added = devicesBefore && state.devices.find((d) => !devicesBefore.has(d.id));
  if (!added) return;
  devicesBefore = undefined;
  $("add-device").textContent = "Connect another device";
  $("adding-device").hidden = true;
  $("device-added").textContent = `${added.name} is connected.`;
  $("device-added").hidden = false;
}

setInterval(() => document.hidden || !devicesBefore || view !== "settings" || refresh(), 3_000);

// ---- getting around ----

const VIEWS = ["inbox", "list", "scheduled", "reminders", "folders", "search", "reader", "compose", "calendar", "event", "plan", "assistant", "chats", "settings", "connect", "connection"];
const TITLES = {
  inbox: "Inbox",
  scheduled: "Scheduled",
  reminders: "Reminders",
  folders: "Folders",
  event: "Event",
  assistant: "Assistant",
  chats: "Past chats",
  settings: "Settings",
  connect: "Connect an app",
};
/** Settings, at what the assistant needs. */
const AI_SETTINGS = "settings-ai";
/** The views the bar at the bottom goes to, and the ones it shows in. */
const TABS = {
  inbox: "inbox",
  folders: "folders",
  list: "folders",
  scheduled: "folders",
  reminders: "folders",
  calendar: "calendar",
  search: "search",
  assistant: "assistant",
};

/** The view that's open; none until this device is paired. */
let view;
/** The addresses gone through to get here, this one last. */
let trail = [];
/** How far down each was. */
const scrolled = new Map();
/** The next address takes this one's place. */
let replacing = false;
/** The way back was a swipe, which the phone drew itself. */
let drawn = false;

function viewOf(address) {
  if (MAIL.test(address)) return "reader";
  if (LIST.test(address)) return "list";
  if (WRITES.test(address)) return "compose";
  if (CALENDAR.test(address)) return "calendar";
  if (EVENT.test(address)) return "event";
  if (PLANS.test(address)) return "plan";
  if (ASSISTANT.test(address)) return "assistant";
  if (address === AI_SETTINGS) return "settings";
  if (CONNECTION.test(address)) return "connection";
  return VIEWS.includes(address) ? address : "inbox";
}

const titleOf = (address) => {
  const name = viewOf(address);
  if (name === "reader") return "Back";
  if (name === "calendar") return calendarTitle();
  if (name === "connection") return connectionTitle();
  return name === "list" ? listTitle() : (TITLES[name] ?? "Search");
};

/** Goes to `address` in place of the one that's open. */
function replace(address) {
  if (location.hash.slice(1) === address) return;
  replacing = true;
  location.replace(`#${address}`);
}

const goBack = () => (trail.length > 1 ? history.back() : replace(""));

/** The view coming in. */
let sliding;

/** Opens the view the address says, sliding it in from where it is. */
function route() {
  let address = location.hash.slice(1);
  if (CHAT.test(address)) {
    pickChat(CHAT.exec(address)[1]);
    address = "assistant";
    history.replaceState(history.state, "", "#assistant");
  }
  let way = "forward";
  if (view) scrolled.set(trail.at(-1), scrollY);
  if (replacing || !trail.length) {
    way = "none";
    trail.splice(-1, 1, address);
  } else if (address === trail.at(-2)) {
    way = "back";
    trail.pop();
  } else if (address !== trail.at(-1)) trail.push(address);
  replacing = false;
  const first = !view;
  view = viewOf(address);
  if (view === "inbox") openInbox();
  if (view === "list") openList(LIST.exec(address)[1]);
  if (view === "search") openSearch();
  if (view === "calendar") openCalendar(address);
  // A transition opens it a moment later, when it may have changed again.
  const open = () => address === trail.at(-1) && showView(address, way);
  if (first || way === "none" || drawn || still() || !document.startViewTransition) return open();
  document.documentElement.dataset.way = way;
  const slide = (sliding = document.startViewTransition(open));
  // The next one cuts it short.
  slide.ready.catch(() => {});
  slide.finished.finally(() => slide === sliding && delete document.documentElement.dataset.way);
}

function showView(address, way) {
  closeSheet();
  stopPicking();
  problem();
  for (const name of VIEWS) $(name).hidden = name !== view;
  if (view === "reader") openMail(Number(MAIL.exec(address)[1]));
  else closeMail();
  if (view === "compose") openComposer(address);
  else leaveComposer();
  if (view === "event") openEvent(Number(EVENT.exec(address)[1])).catch(problem);
  else closeEvent();
  if (view === "plan") openPlan(address).catch(problem);
  else leavePlan();
  leaveConnections();
  if (address === CONNECT) openConnect();
  if (view === "connection") openConnection(Number(CONNECTION.exec(address)[1])).catch(problem);
  document.body.dataset.view = view;
  // Asked about an email, it isn't the tab but on top of that email.
  document.body.classList.toggle("within", view === "assistant" && address !== "assistant");
  showTitle();
  for (const tab of $("tabs").children) {
    if (tab.dataset.tab === TABS[view]) tab.ariaCurrent = "page";
    else tab.removeAttribute("aria-current");
  }
  const lists = view === "inbox" || view === "list" || view === "search";
  $("scope").classList.toggle("off", !lists);
  if (view === "calendar") showCalendar().catch(problem);
  scrollTo(0, way === "forward" ? 0 : (scrolled.get(address) ?? 0));
  if (view === "assistant") openAssistant(address, way).catch(problem);
  if (view === "chats") showChats().catch(problem);
  if (view === "settings") {
    showProvider().catch(problem);
    showConnections().catch(problem);
    if (address === AI_SETTINGS) $("ai").scrollIntoView();
  }
}

function showTitle() {
  const address = location.hash.slice(1);
  // Under Folders are lists of their own, and an email can open the calendar at its day.
  const under = document.body.classList.contains("within") || (view === "calendar" && address !== "calendar");
  const root = view in TABS && (view === "folders" || TABS[view] !== "folders") && !under;
  $("title").textContent = view === "reader" ? "" : titleOf(address);
  $("back").hidden = root;
  $("back").lastChild.textContent = titleOf(trail.at(-2) ?? "");
}

// Headings stop under it.
new ResizeObserver(() => {
  document.documentElement.style.setProperty("--header", `${document.querySelector("header").offsetHeight}px`);
}).observe(document.querySelector("header"));

/** Says here too when an email didn't go out: notifications may be off. */
function tellUnsent() {
  const newest = state.recent[0]?.at ?? 0;
  const told = Number(localStorage.getItem("told") ?? newest);
  localStorage.setItem("told", newest);
  const note = state.recent.find(({ at, tag }) => at > told && UNSENT.test(tag));
  if (!note) return;
  const act = OPENS.test(note.tag) ? () => void (location.hash = note.tag) : undefined;
  toast(`${note.title}. ${note.body}`, { act, label: "Open", ms: 30_000 });
}

/** What a device that isn't paired sees. */
function showPairing() {
  view = undefined;
  trail = [];
  closeMail();
  for (const name of [...VIEWS, "back"]) $(name).hidden = true;
  document.body.dataset.view = "pairing";
  $("scope").classList.add("off");
  $("title").textContent = "spark-rs";
  $("install").hidden = !ios || installed;
  $("pair").hidden = ios && !installed;
}

/** This device's clock, once the server knows it. */
let clock;

/** Tells the server this device's clock, which alerts before events go by. */
async function tellClock() {
  const { timeZone: zone, hour12 } = new Intl.DateTimeFormat(undefined, { hour: "numeric" }).resolvedOptions();
  if (clock?.zone === zone && clock.hour12 === hour12) return;
  if (state.clock?.zone !== zone || state.clock.hour12 !== hour12) await ask("PUT", "/api/clock", { zone, hour12 });
  clock = { zone, hour12 };
}

/** What the server had of this app when it opened. */
let version;

async function load({ sync = false } = {}) {
  try {
    [state] = await Promise.all([ask("GET", "/api/state"), refreshLists({ sync })]);
  } catch (error) {
    if (!error.unpaired) throw error;
    showPairing();
    return;
  }
  version ??= state.version;
  server.ai = state.ai;
  server.calendar = state.calendar;
  server.apps = state.apps;
  document.querySelector('[data-tab="calendar"]').hidden = !state.calendar;
  // The server was updated, so this page is an old one.
  if (state.version !== version && view === "inbox" && !picking()) return location.reload();
  $("install").hidden = $("pair").hidden = true;
  if (!view) {
    route();
    if (view === "list") await refreshLists();
    // The phone closed the app while something was being written.
    const kept = unfinished() ?? unplanned();
    if (kept && view === "inbox") location.hash = kept.address;
  }
  if (view === "folders") await showFolders();
  if (view === "scheduled") await showOutbox();
  if (view === "reminders") await showReminders();
  if (view === "calendar") await showCalendar({ sync });
  if (view === "list") showTitle();
  showAccounts();
  if (typeof badge() === "number") navigator.setAppBadge?.(badge()).catch(() => {});
  showSettings();
  tellUnsent();
  await tellClock();
  const mine = await subscription();
  let on = !!mine && !!state.pushEndpoint;
  // The browser gave this device a new address.
  if (on && mine.endpoint !== state.pushEndpoint) await ask("PUT", "/api/push", mine.toJSON());
  if (canPush && Notification.permission !== "granted") on = false;
  showPush(on);
}

/** `load`, with what went wrong shown. What went wrong elsewhere meanwhile stays. */
function refresh(options) {
  const before = $("problem").textContent;
  return load(options).then(() => $("problem").textContent === before && problem(), problem);
}

$("name").value = ios ? (/iPhone/.test(navigator.userAgent) ? "iPhone" : "iPad") : "";
acts($("pair"), "submit", async () => {
  const asked = { code: $("code").value, name: $("name").value };
  const { credential } = await ask("POST", "/api/pair", asked);
  keepCredential(credential);
  $("code").value = "";
  await load();
});
acts($("push-on"), "click", async () => {
  // First, while the tap still counts: iPhones ask only right after one.
  const allowed = await Notification.requestPermission();
  if (allowed === "granted") await subscribe();
  await load();
});
acts($("push-off"), "click", async () => {
  await ask("DELETE", "/api/push");
  await (await subscription())?.unsubscribe();
  await load();
});
acts($("test"), "click", async () => {
  const { sent } = await ask("POST", "/api/test");
  await load();
  if (!sent) throw new Error("This device's notifications had ended. Turn them on again.");
});
const settings = () =>
  ask("PUT", "/api/settings", {
    notify: $("notify").value,
    badge: $("badge").value,
    events: $("events").value === "on",
  });
for (const name of ["notify", "badge", "events"]) acts($(name), "change", settings);
acts($("gatekeeper"), "change", async () => {
  await ask("PUT", "/api/gatekeeper", { mode: $("gatekeeper").value });
  await refreshLists();
});

for (const name of ["right", "farRight", "left", "farLeft"]) {
  const choices = SWIPES.map((action) => new Option(ACTIONS[action]?.label ?? "Nothing", action));
  $(name).append(...choices);
  $(name).value = pref(name);
  $(name).addEventListener("change", () => setPref(name, $(name).value));
}
for (const name of ["after", "undo-for", "after-reply"]) {
  const kept = { "undo-for": "undo", "after-reply": "afterReply" }[name] ?? name;
  $(name).value = pref(kept);
  $(name).addEventListener("change", () => setPref(kept, $(name).value));
}

$("back").addEventListener("click", (e) => {
  e.preventDefault();
  goBack();
});
for (const tab of $("tabs").children) {
  tab.addEventListener("click", (e) => {
    e.preventDefault();
    const to = tab.dataset.tab === "inbox" ? "" : tab.dataset.tab;
    if (view === tab.dataset.tab) {
      if (view === "search") $("q").focus();
      scrollTo({ top: 0, behavior: still() ? "auto" : "smooth" });
    } else {
      replace(to);
      // While the tap still counts: phones show their keyboard only right after one.
      if (to === "search") setTimeout(() => $("q").focus({ preventScroll: true }));
    }
  });
}
onLeave((id) => (id === undefined ? goBack() : replace(`mail-${id}`)));
onChat(() => goBack());
onConnected(replace, goBack);
onNamed(showTitle);
/** Goes back, and resolves once that's done. */
const goneBack = () => {
  const left = new Promise((done) => {
    addEventListener("hashchange", () => setTimeout(done), { once: true });
    setTimeout(done, 500);
  });
  goBack();
  return left;
};
onClose(goneBack);
onPlanned(goneBack);
onEventLeft(goneBack);
onMonth(showTitle);
onChange(() => refresh(), redraw);
pullToRefresh(
  $("pull"),
  () => ["inbox", "list", "scheduled", "reminders", "folders", "calendar"].includes(view) && !picking() && !document.querySelector("dialog"),
  () => refresh({ sync: true }),
);

if (canPush) {
  navigator.serviceWorker.register("/sw.js").catch(problem);
  navigator.serviceWorker.addEventListener("message", ({ data }) => {
    // New mail came, or its notification was tapped.
    if (!data.open) refresh();
    else if (location.hash === data.open) showView(data.open.slice(1), "none");
    else location.hash = data.open;
  });
}
history.scrollRestoration = "manual";
addEventListener("popstate", (e) => {
  // Safari that can't say may have.
  drawn = e.hasUAVisualTransition ?? ios;
});
addEventListener("hashchange", () => {
  if (!view) return;
  route();
  drawn = false;
  if (!["reader", "compose", "calendar", "event", "plan", "assistant", "chats", "connect", "connection"].includes(view)) refresh();
});
document.addEventListener("visibilitychange", () => document.hidden || refresh());
setInterval(() => document.hidden || !view || refresh(), 30_000);
refresh();
