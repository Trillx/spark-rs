// Emails to start from, whose blanks fill in from who a message is to and
// who it's from. As the desktop app's lib/templates.ts has them.
import { say } from "./actions.js";
import { ask } from "./common.js";
import { sheet } from "./sheet.js";

const BLANK = "span[data-placeholder]";

/** A name's first and last parts: "Ana Ruiz", or "Ruiz, Ana" as address books write it. */
function nameParts(name) {
  const full = name.replace(/^["']|["']$/g, "").trim();
  const comma = full.split(",").map((part) => part.trim());
  if (comma.length === 2 && comma[0] && comma[1]) {
    return { FirstName: comma[1].split(/\s+/)[0], LastName: comma[0], FullName: `${comma[1]} ${comma[0]}` };
  }
  const words = full.split(/\s+/).filter(Boolean);
  return { FirstName: words[0] ?? "", LastName: words.length > 1 ? words.at(-1) : "", FullName: full };
}

/** A template's HTML with the blanks filled in that the names of `recipient` and the user (`mine`) are for. */
function filled(html, recipient, mine) {
  const names = { recipient: nameParts(recipient), my: nameParts(mine) };
  const page = new DOMParser().parseFromString(html, "text/html");
  for (const blank of page.querySelectorAll(BLANK)) {
    const [, who, part] = /^(recipient|my)(\w+)$/.exec(blank.dataset.placeholder) ?? [];
    const value = names[who]?.[part];
    if (value) blank.replaceWith(value);
  }
  return page.body.innerHTML;
}

const labelOf = (blank) => blank.dataset.label || blank.textContent;

/** The blanks left in `editor`, ready for a tap; typing goes around them. */
export function blanksIn(editor) {
  const blanks = [...editor.querySelectorAll(BLANK)];
  for (const blank of blanks) blank.contentEditable = "false";
  return blanks;
}

/** Asks what goes in the blank that was tapped. Resolves to whether one was filled in. */
export async function fillBlank({ target }) {
  const blank = target.closest?.(BLANK);
  if (!blank) return false;
  const field = { type: "text", autocapitalize: "sentences", label: labelOf(blank), placeholder: labelOf(blank) };
  const text = await sheet(labelOf(blank), [], { field, done: "Fill in" });
  if (!text?.trim()) return false;
  blank.replaceWith(text.trim());
  return true;
}

/** Whether to send with the blanks in `editor` left, which go then. */
export async function sureOfBlanks(editor) {
  const blanks = blanksIn(editor);
  if (!blanks.length) return true;
  const names = [...new Set(blanks.map(labelOf))].join(", ");
  const sure = await sheet("Some blanks aren't filled in", [{ label: "Send without them", value: true, icon: "sent" }], {
    note: `${names}. Tap one in your message to fill it in.`,
  });
  if (sure) for (const blank of blanks) blank.remove();
  return !!sure;
}

/** The recipient's name: as it's written there, or as their mail has it. */
async function nameOf({ name, address } = {}) {
  if (name || !address) return name ?? "";
  const found = await ask("GET", `/api/people?q=${encodeURIComponent(address)}`).catch(() => []);
  return found.find((person) => person.address.toLowerCase() === address.toLowerCase())?.name ?? "";
}

/**
 * Asks which template to use for the message to `recipient` ({ name, address })
 * from the user, `mine`. Resolves to its `subject` and `html`, or `undefined`.
 * What's `written` ({ subject, html }) can be saved as one.
 */
export async function askTemplate({ recipient, mine, written }) {
  const templates = await ask("GET", "/api/templates");
  const chosen = await sheet(
    "Templates",
    [
      ...templates.map((t) => ({ label: t.name, detail: t.subject.slice(0, 24), value: t, icon: "template" })),
      written && { label: "Save this message as one…", value: "save", icon: "compose", types: true },
      templates.length > 0 && { label: "Delete one…", value: "delete", icon: "delete" },
    ],
    { note: templates.length ? undefined : "An email you write often can be a template. Write it, then save it here." },
  );
  if (chosen === "save") await save(written);
  else if (chosen === "delete") await remove(templates);
  else if (chosen) {
    ask("POST", `/api/templates/${chosen.id}/used`).catch(() => {});
    return { subject: chosen.subject, html: filled(chosen.html, await nameOf(recipient), mine) };
  }
  return undefined;
}

async function save({ subject, html }) {
  const field = { type: "text", autocapitalize: "sentences", maxLength: 80, label: "Name", placeholder: "Name", value: subject };
  const name = await sheet("Name this template", [], { field, done: "Save" });
  if (!name?.trim()) return;
  await ask("POST", "/api/templates", { name, subject, html });
  say("Saved as a template");
}

async function remove(templates) {
  const id = await sheet(
    "Delete a template",
    templates.map((t) => ({ label: t.name, value: t.id, icon: "delete", danger: true })),
  );
  if (id === undefined) return;
  await ask("DELETE", `/api/templates/${id}`);
  say("Template deleted");
}
