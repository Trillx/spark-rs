export const $ = (id) => document.getElementById(id);

/** What this device signs in with, once paired. Kept for this address alone,
 * port and all, where a cookie would go to everything the server's computer serves. */
const KEPT = "credential";

export const keepCredential = (credential) => localStorage.setItem(KEPT, credential);

const bearer = () => `Bearer ${localStorage.getItem(KEPT) ?? ""}`;
const UNREACHABLE = "Can't reach your server. Check that Tailscale is on.";

/** The server's response, or an error in words for the user. */
async function request(method, path, body, signal) {
  let response;
  try {
    response = await fetch(path, {
      method,
      headers: {
        Authorization: bearer(),
        ...(body !== undefined && { "Content-Type": "application/json" }),
      },
      body: JSON.stringify(body),
      signal,
    });
  } catch {
    throw new Error(UNREACHABLE);
  }
  if (!response.ok) {
    const answer = await response.json().catch(() => ({}));
    const error = new Error(answer.error ?? `The server answered ${response.status}.`);
    error.status = response.status;
    error.unpaired = response.status === 401;
    throw error;
  }
  return response;
}

/** Tells the server something as the page goes to sleep, which can't wait for an answer. */
export const tell = (path) =>
  fetch(path, { method: "POST", headers: { Authorization: bearer() }, keepalive: true }).catch(() => {});

export const ask = async (method, path, body, signal) => (await request(method, path, body, signal)).json();

/** The server says something at least this often on a connection that's alive. */
const SILENCE_MS = 25_000;

/**
 * What the server says on `path` as it says it, a line of JSON at a time,
 * until `ends` (an AbortController) is aborted. With a `body`, that's sent there.
 */
export async function* lines(path, ends, body) {
  let late;
  const heard = () => {
    clearTimeout(late);
    late = setTimeout(() => ends.abort(), SILENCE_MS);
  };
  heard();
  try {
    const response = await request(body ? "POST" : "GET", path, body, ends.signal);
    const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
    let text = "";
    while (true) {
      const { value, done } = await reader.read();
      if (done) return;
      heard();
      const all = (text + value).split("\n");
      text = all.pop();
      for (const line of all) if (line) yield JSON.parse(line);
    }
  } finally {
    clearTimeout(late);
    ends.abort();
  }
}

export const download = async (path) => (await request("GET", path)).blob();

/** Takes a file to the server, telling `progress` how much of it is there (0 to 1). Resolves to its name there. */
export function upload(file, progress) {
  return new Promise((resolve, reject) => {
    const request = new XMLHttpRequest();
    request.open("POST", "/api/files");
    request.setRequestHeader("Authorization", bearer());
    request.setRequestHeader("Content-Type", "application/octet-stream");
    request.upload.onprogress = (e) => progress(e.loaded / (e.total || 1));
    request.onload = () => {
      if (request.status === 200) resolve(JSON.parse(request.responseText).path);
      else reject(new Error(`Your server didn't take the file (${request.status}).`));
    };
    request.onerror = () => reject(new Error(UNREACHABLE));
    request.send(file);
  });
}

export function size(bytes) {
  if (bytes < 1_000_000) return `${Math.max(1, Math.round(bytes / 1000))} KB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

export function problem(error) {
  $("problem").textContent = error?.message ?? "";
  $("problem").hidden = !error;
}

/** Runs what a control does, with the control off meanwhile, and shows what went wrong. */
export function acts(control, event, act) {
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

/** An element with a class and what goes in it; text is never read as HTML. */
export function el(tag, name, ...children) {
  const made = document.createElement(tag);
  if (name) made.className = name;
  made.append(...children.filter((child) => child != null && child !== false));
  return made;
}

export function icon(name, label) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const use = document.createElementNS(svg.namespaceURI, "use");
  use.setAttribute("href", `#i-${name}`);
  svg.append(use);
  svg.setAttribute("class", "icon");
  if (label) {
    svg.setAttribute("role", "img");
    svg.setAttribute("aria-label", label);
  } else {
    svg.setAttribute("aria-hidden", "true");
  }
  return svg;
}

/** What the server can do: whether it has an AI provider set up and a calendar, and the apps connected to it. */
export const server = { ai: false, calendar: false, apps: [] };

/** Settings of this device alone, by name. */
const PREFS = {
  right: "done",
  farRight: "delete",
  left: "snooze",
  farLeft: "pin",
  /** What the reader shows after Done, Delete or Snooze: "list" or "next". */
  after: "list",
  /** Seconds to undo a send. */
  undo: "10",
  /** What becomes of a conversation once it's answered: "nothing" or "done". */
  afterReply: "nothing",
  /** The account last written from. */
  from: "",
  /** The calendar last added to, and those that are hidden. */
  calendar: "",
  hiddenCalendars: "[]",
};

export const pref = (name) => localStorage.getItem(name) ?? PREFS[name];

export const setPref = (name, value) => localStorage.setItem(name, value);

export const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Whole days from today's to `ms`'s, negative for the past. */
export function daysTo(ms) {
  const day = (at) => new Date(at).setHours(0, 0, 0, 0);
  return Math.round((day(ms) - day(Date.now())) / 86_400_000);
}

const words = (ms, options) => new Date(ms).toLocaleString(undefined, options);
export const time = (ms) => words(ms, { hour: "numeric", minute: "2-digit" });
const weekday = (ms) => words(ms, { weekday: "short" });
const day = (ms) => {
  const year = new Date(ms).getFullYear() !== new Date().getFullYear() && { year: "numeric" };
  return words(ms, { month: "short", day: "numeric", ...year });
};

/** When mail came: "9:41 AM", "Yesterday", "Tue", "Oct 18". */
export function when(ms) {
  const days = daysTo(ms);
  if (days >= 0) return time(ms);
  if (days === -1) return "Yesterday";
  return days > -7 ? weekday(ms) : day(ms);
}

/** When something is due: "Today, 6:00 PM", "Tomorrow, 9:00 AM", "Sat, 9:00 AM", "Oct 30, 9:00 AM". */
export function whenDue(ms) {
  const days = daysTo(ms);
  const on = days <= 0 ? "Today" : days === 1 ? "Tomorrow" : days < 7 ? weekday(ms) : day(ms);
  return `${on}, ${time(ms)}`;
}

/** `whenDue`, in the middle of a sentence. */
export const byWhen = (ms) => whenDue(ms).replace(/^To/, "to");

/** Brings up the keyboard right at a tap, which phones insist on, for a field that comes later. */
export const holdKeys = () => $("hold").focus({ preventScroll: true });
document.addEventListener("click", (e) => e.target.closest("[data-types]") && holdKeys(), true);

/** A link that opens the composer at `address`. */
export function writes(address, name, ...children) {
  const made = el("a", name, ...children);
  made.href = `#${address}`;
  made.dataset.types = "";
  return made;
}

/** A dot in a calendar's color. */
export function dot(color) {
  const made = el("span", "dot");
  made.style.background = color;
  return made;
}

/** A sender's initials in a circle, in a color that's always theirs. */
export function avatar(name, address) {
  const words = name.replace(/["'(<]/g, "").split(/[\s,]+/).filter(Boolean);
  const letters = words.length > 1 ? words[0][0] + words.at(-1)[0] : (words[0] ?? "?").slice(0, 2);
  const made = el("span", "avatar", letters.toUpperCase());
  let hash = 0;
  for (const letter of address) hash = (hash * 31 + letter.charCodeAt(0)) >>> 0;
  made.style.background = COLORS[hash % COLORS.length];
  made.ariaHidden = "true";
  return made;
}

/** White reads on each, as in the desktop app (apps/desktop/src/lib/format.ts). */
const COLORS = [
  "#e11d48", "#047857", "#7c3aed", "#db2777", "#0e7490",
  "#4f46e5", "#c2410c", "#0f766e", "#15803d", "#a21caf",
];
