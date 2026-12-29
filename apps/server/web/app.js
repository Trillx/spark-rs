const $ = (id) => document.getElementById(id);

const ios =
  /iPhone|iPad/.test(navigator.userAgent) ||
  // iPads say they're Macs.
  (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
const installed = navigator.standalone || matchMedia("(display-mode: standalone)").matches;

/** What this device signs in with, once paired. Kept for this address alone,
 * port and all, where a cookie would go to everything the server's computer serves. */
const KEPT = "credential";

/** The server's answer, or an error in words for the user. */
async function ask(method, path, body) {
  let response;
  try {
    response = await fetch(path, {
      method,
      headers: {
        Authorization: `Bearer ${localStorage.getItem(KEPT) ?? ""}`,
        ...(body && { "Content-Type": "application/json" }),
      },
      body: body && JSON.stringify(body),
    });
  } catch {
    throw new Error("Can't reach your server. Check that Tailscale is on.");
  }
  const answer = await response.json().catch(() => ({}));
  if (!response.ok) {
    const error = new Error(answer.error ?? `The server answered ${response.status}.`);
    error.unpaired = response.status === 401;
    throw error;
  }
  return answer;
}

function problem(error) {
  $("problem").textContent = error?.message ?? "";
  $("problem").hidden = !error;
}

/** Runs what a control does, with the control off meanwhile, and shows what went wrong. */
function acts(control, event, act) {
  control.addEventListener(event, async (e) => {
    e.preventDefault();
    const button = control.tagName === "FORM" ? control.querySelector("button") : control;
    button.disabled = true;
    try {
      problem();
      await act();
    } catch (error) {
      problem(error);
    } finally {
      button.disabled = false;
    }
  });
}

function when(ms) {
  const date = new Date(ms);
  const today = date.toDateString() === new Date().toDateString();
  return date.toLocaleString(
    undefined,
    today ? { hour: "numeric", minute: "2-digit" } : { month: "short", day: "numeric" },
  );
}

function row(title, text, at) {
  const li = $("row").content.firstElementChild.cloneNode(true);
  li.querySelector("strong").textContent = title;
  li.querySelector("span").textContent = text;
  if (at) li.querySelector("time").textContent = when(at);
  else li.querySelector("time").remove();
  return li;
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
  $("recent").replaceChildren(...state.recent.map((r) => row(r.title, r.body, r.at)));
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
      const remove = document.createElement("button");
      remove.textContent = "Remove";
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

async function load() {
  try {
    state = await ask("GET", "/api/state");
  } catch (error) {
    if (!error.unpaired) throw error;
    $("home").hidden = true;
    $("install").hidden = !ios || installed;
    $("pair").hidden = ios && !installed;
    return;
  }
  $("install").hidden = $("pair").hidden = true;
  $("home").hidden = false;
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
  localStorage.setItem(KEPT, credential);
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

if (canPush) navigator.serviceWorker.register("/sw.js").catch(problem);
document.addEventListener("visibilitychange", () => document.hidden || refresh());
setInterval(() => document.hidden || $("home").hidden || refresh(), 30_000);
refresh();
