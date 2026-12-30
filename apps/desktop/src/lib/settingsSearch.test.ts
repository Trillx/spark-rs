import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { rankCommands } from "./commandRank.ts";
import { PAGE_KEYWORDS, SETTINGS, findSetting, type SettingEntry } from "./settingsSearch.ts";

const read = (name: string) => readFileSync(new URL(`../components/${name}.tsx`, import.meta.url), "utf8");
const source = ["Settings", "InboxAutomationPage", "LabelsPage", "RulesPage", "TemplatesPage", "ServerPage", "ConnectionsPage", "About"].map(read).join("\n");

/** The names written out on the pages: those of rows, of groups, and the ones given for the search. */
const all = (pattern: RegExp) => [...source.matchAll(pattern)].map((m) => m[1]);
const rows = all(/<(?:Row|ModelRow)\s+(?:id="[^"]*"\s+)?label="([^"]+)"/g);
const groups = all(/<Group\s+title="([^"]+)"/g);
const marked = all(/data-setting=(?:\{[^}]*\? undefined : )?"([^"]+)"/g);

/** In a form or a list that something else on its page opens, or not a setting. */
const NOT_LISTED = new Set([
  // Adding an account
  ...["Gmail", "Microsoft 365", "Account", "Servers", "Email", "Password", "App password", "Label", "Shared mailbox"],
  ...["Application (client) ID", "Directory (tenant) ID", "Client ID", "Client secret", "IMAP (incoming)", "SMTP (outgoing)"],
  // Making a label
  "Name",
  // Connecting to a server
  ...["Server address", "Pairing code"],
  // Connecting an app, and one that's connected
  ...["The app's MCP address", "API key, if it gave you one", "To look something up, the assistant", "To change something, it"],
  ...["Your server", "It needs your server", "Sign in in your browser", "What it may do", "Sign in", "This connection", "Tools", "Disconnect"],
  "All signatures",
  "No mail accounts yet",
  "spark-cli is missing",
]);

test("every setting on the pages can be found", () => {
  assert.ok(rows.length > 35 && groups.length > 20 && marked.length > 15, `${rows.length} ${groups.length} ${marked.length}`);
  const listed = new Set(SETTINGS.flatMap((s) => [s.at ?? s.label, s.group]));
  const missing = [...rows, ...groups, ...marked].filter((name) => !listed.has(name) && !NOT_LISTED.has(name));
  assert.deepEqual(missing, [], "add them to SETTINGS, or to NOT_LISTED here");
});

test("everything the search lists is on a page", () => {
  const there = new Set([...rows, ...groups, ...marked]);
  for (const s of SETTINGS) {
    for (const name of [s.at ?? s.label, s.group, s.or]) if (name) assert.ok(there.has(name), `${name} (${s.page})`);
  }
  const ids = SETTINGS.map((s) => `${s.page}/${s.group ?? ""}/${s.label}`);
  assert.equal(new Set(ids).size, ids.length);
});

test("people's own words find settings", () => {
  const entries = SETTINGS.map((s) => ({
    id: s.label,
    label: s.label,
    keywords: `${s.group ?? ""} ${PAGE_KEYWORDS[s.page]} ${s.keywords ?? ""}`,
  }));
  const found = (query: string) => rankCommands(entries, query).map((e) => e.id);
  for (const [query, label] of [
    ["dark mode", "Theme"],
    ["unsend", "Undo Send"],
    ["spell check", "Autocorrect"],
    ["dictionary", "Autocorrect"],
    ["startup", "Open at sign-in"],
    ["tracking", "Load remote images"],
    ["popup", "Show meeting pop-up"],
    ["otp", "Sign-in codes"],
    ["outlook", "Add an account"],
    ["sync", "Check for new mail"],
    ["update", "Updates"],
    ["taskbar", "Badge count"],
    ["bcc", "Automatic Cc and Bcc"],
    ["drafts", "Auto-Drafts"],
    ["auto drafts", "Auto-Drafts"],
    ["iphone", "Connect to your server"],
    ["erp", "Connect an app"],
  ]) {
    assert.equal(found(query)[0], label, query);
  }
  assert.deepEqual(found("sound").slice().sort(), ["Meeting pop-up sound", "New mail sound"]);
});

/** Just enough of a page: names, and what's inside them. */
interface Node {
  dataset: { setting: string };
  inside: Node[];
  querySelectorAll: () => Node[];
}
const node = (setting: string, ...inside: Node[]): Node => ({
  dataset: { setting },
  inside,
  querySelectorAll: () => inside.flatMap((n) => [n, ...n.querySelectorAll()]),
});

test("a setting is found under its own heading, or the closest thing that's there", () => {
  const page = node("", node("Sound"), node("Meeting pop-up", node("Sound"), node("Preview")), node("Theme"));
  const find = (s: Partial<SettingEntry>) =>
    findSetting(page as unknown as ParentNode, { page: "notifications", label: "", ...s }) as unknown as Node | null;
  assert.equal(find({ label: "New mail sound", at: "Sound" }), page.inside[0]);
  assert.equal(find({ label: "Sound", group: "Meeting pop-up" }), page.inside[1].inside[0]);
  assert.equal(find({ label: "Gone", group: "Meeting pop-up" }), page.inside[1]);
  // Its group isn't there: not something else with its name.
  assert.equal(find({ label: "Sound", group: "Terminal colors", or: "Theme" }), page.inside[2]);
  assert.equal(find({ label: "Gone" }), null);
});
