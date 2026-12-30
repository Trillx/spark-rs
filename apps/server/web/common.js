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

export function when(ms) {
  const date = new Date(ms);
  const now = new Date();
  const options =
    date.toDateString() === now.toDateString()
      ? { hour: "numeric", minute: "2-digit" }
      : date.getFullYear() === now.getFullYear()
        ? { month: "short", day: "numeric" }
        : { year: "numeric", month: "short", day: "numeric" };
  return date.toLocaleString(undefined, options);
}
