// A field's email addresses, as the desktop app reads and writes them
// (apps/desktop/src/lib/addresses.ts).

/** Its entries: split at commas and semicolons outside quotes and angle brackets. */
export function splitAddresses(field) {
  const parts = [];
  let [start, quoted, angle] = [0, false, false];
  for (let i = 0; i < field.length; i++) {
    const c = field[i];
    if (c === "\\" && quoted) i++;
    else if (c === '"') quoted = !quoted;
    else if (c === "<" && !quoted) angle = true;
    else if (c === ">" && !quoted) angle = false;
    else if (/[,;\n]/.test(c) && !quoted && !angle) {
      parts.push(field.slice(start, i));
      start = i + 1;
    }
  }
  return [...parts, field.slice(start)].map((part) => part.trim()).filter(Boolean);
}

/** Who an entry names. */
export function parseEntry(entry) {
  const found = /^\s*(.*?)\s*<([^<>]*)>\s*$/.exec(entry);
  if (!found) return { name: "", address: entry.trim() };
  const quoted = /^"(.*)"$/.exec(found[1]);
  return { name: quoted ? quoted[1].replace(/\\(.)/g, "$1") : found[1], address: found[2].trim() };
}

/** Someone's entry: `Name <address>`, the name quoted if it has a comma or the like in it. */
export function entryFor({ name, address }) {
  if (!name || name === address) return address;
  const safe = /[",;:<>@()[\]\\]/.test(name) ? `"${name.replace(/["\\]/g, "\\$&")}"` : name;
  return `${safe} <${address}>`;
}

export const isAddress = (text) => /^[^\s@<>,;"]+@[^\s@<>,;"]+$/.test(text);
