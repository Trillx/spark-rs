import { $, acts, ask, el, keepCredential, problem, when } from "./common.js";
import { closeMail, openMail, showInbox } from "./mail.js";

const ios =
  /iPhone|iPad/.test(navigator.userAgent) ||
  // iPads say they're Macs.
  (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
const installed = navigator.standalone || matchMedia("(display-mode: standalone)").matches;

/** An email's address in the app, which its notification has for a tag. */
const MAIL = /^mail-(\d+)$/;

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

function showLists() {
  $("notify").value = state.settings.notify;
  $("recent").replaceChildren(
    ...state.recent.map(({ title, body, at, tag }) => {
      if (!MAIL.test(tag)) return row(title, body, at);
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
      const text = `${d.current ? "This device. " : ""}Notifications ${d.push ? "on" : "off"}`;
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
}

const VIEWS = { inbox: "Inbox", reader: "", settings: "Settings" };

/** The view that's open; none until this device is paired. */
let view;
/** The Inbox was open just before, so going back is going there. */
let fromInbox = false;
/** How far down the Inbox was. */
let scrolled = 0;

/** Opens the view the address says. */
function route() {
  const asked = location.hash.slice(1);
  const id = MAIL.exec(asked)?.[1];
  if (view === "inbox") scrolled = scrollY;
  fromInbox = view === "inbox";
  view = id ? "reader" : asked === "settings" ? "settings" : "inbox";
  for (const name in VIEWS) $(name).hidden = name !== view;
  $("title").textContent = VIEWS[view];
  $("back").hidden = view === "inbox";
  $("gear").hidden = view !== "inbox";
  scrollTo(0, view === "inbox" ? scrolled : 0);
  problem();
  if (id) openMail(Number(id));
  else closeMail();
}

/** What a device that isn't paired sees. */
function showPairing() {
  view = undefined;
  closeMail();
  for (const name of [...Object.keys(VIEWS), "back", "gear"]) $(name).hidden = true;
  $("title").textContent = "spark-rs";
  $("install").hidden = !ios || installed;
  $("pair").hidden = ios && !installed;
}

async function load() {
  try {
    [state] = await Promise.all([ask("GET", "/api/state"), showInbox()]);
  } catch (error) {
    if (!error.unpaired) throw error;
    showPairing();
    return;
  }
  $("install").hidden = $("pair").hidden = true;
  if (!view) route();
  showLists();
  const mine = await subscription();
  let on = !!mine && !!state.pushEndpoint;
  // The browser gave this device a new address.
  if (on && mine.endpoint !== state.pushEndpoint) await ask("PUT", "/api/push", mine.toJSON());
  if (canPush && Notification.permission !== "granted") on = false;
  showPush(on);
}

/** `load`, with what went wrong shown. */
const refresh = () => load().then(() => problem(), problem);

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
acts($("notify"), "change", () => ask("PUT", "/api/settings", { notify: $("notify").value }));

acts($("back"), "click", () => (fromInbox ? history.back() : location.replace("#")));

if (canPush) {
  navigator.serviceWorker.register("/sw.js").catch(problem);
  // A notification was tapped.
  navigator.serviceWorker.addEventListener("message", ({ data }) => {
    if (location.hash === data.open) route();
    else location.hash = data.open;
  });
}
history.scrollRestoration = "manual";
addEventListener("hashchange", () => {
  if (!view) return;
  route();
  if (view === "inbox") refresh();
});
document.addEventListener("visibilitychange", () => document.hidden || refresh());
setInterval(() => document.hidden || !view || refresh(), 30_000);
refresh();
