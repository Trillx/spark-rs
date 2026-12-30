export const $ = (id) => document.getElementById(id);

/** What this device signs in with, once paired. Kept for this address alone,
 * port and all, where a cookie would go to everything the server's computer serves. */
const KEPT = "credential";

export const keepCredential = (credential) => localStorage.setItem(KEPT, credential);

/** The server's response, or an error in words for the user. */
async function request(method, path, body) {
  let response;
  try {
    response = await fetch(path, {
      method,
      headers: {
        Authorization: `Bearer ${localStorage.getItem(KEPT) ?? ""}`,
        ...(body !== undefined && { "Content-Type": "application/json" }),
      },
      body: JSON.stringify(body),
    });
  } catch {
    throw new Error("Can't reach your server. Check that Tailscale is on.");
  }
  if (!response.ok) {
    const answer = await response.json().catch(() => ({}));
    const error = new Error(answer.error ?? `The server answered ${response.status}.`);
    error.unpaired = response.status === 401;
    throw error;
  }
  return response;
}

export const ask = async (method, path, body) => (await request(method, path, body)).json();

export const download = async (path) => (await request("GET", path)).blob();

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

/** Settings of this device alone, by name. */
const PREFS = {
  right: "done",
  farRight: "delete",
  left: "snooze",
  farLeft: "pin",
  /** What the reader shows after Done, Delete or Snooze: "list" or "next". */
  after: "list",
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
