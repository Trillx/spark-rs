import type { AccountView, AutoLabel, Label, Message } from "../types";

// What the UI works out about the user's own labels: which a conversation
// has, the picker's checks, names, colors. The definitions themselves come
// from lib/labels.ts. Only type imports, so `npm test` can run it.

// ---- on emails ----

/** `ids` as labels, in the order they're listed; ids of labels that are gone are left out. */
export function labelsOf(ids: readonly number[] | undefined, labels: readonly Label[]): Label[] {
  return ids?.length ? labels.filter((l) => ids.includes(l.id)) : [];
}

export const hasLabel = (m: Message, label: number) => m.labels?.includes(label) ?? false;

/**
 * The labels on any email of `m`'s conversation, in the order the user made them (their ids go up).
 * `m`'s own array when that's all of them, so a row that shows nothing new stays the same object.
 */
export function threadLabels(m: Message, conversation: readonly Message[]): number[] | undefined {
  const own = m.labels ?? [];
  if (!conversation.some((x) => x.labels?.some((id) => !own.includes(id)))) return m.labels;
  return [...new Set([...own, ...conversation.flatMap((x) => x.labels ?? [])])].sort((a, b) => a - b);
}

/** `ids` with `label` put on or taken off. Undefined when none is left, as the store leaves it out. */
export function withLabel(ids: readonly number[] | undefined, label: number, on: boolean): number[] | undefined {
  const rest = (ids ?? []).filter((id) => id !== label);
  const next = on ? [...rest, label].sort((a, b) => a - b) : rest;
  return next.length ? next : undefined;
}

/** How many of a row's labels show as chips; "+2" stands for the rest. */
export const ROW_LABELS = 2;

/** A row's labels: those that show, and those behind "+1". */
export function rowLabels(all: readonly Label[]): { shown: Label[]; more: Label[] } {
  return { shown: all.slice(0, ROW_LABELS), more: all.slice(ROW_LABELS) };
}

/**
 * How a row's chip gives way when the line is full: a short name ("PO", "FYI") stays whole, a longer one
 * is cut short, the user's (3) before the Auto-Label (1).
 */
export const chipShrink = (name: string, share: 1 | 3) =>
  name.length <= 5 ? "shrink-0" : share === 3 ? "min-w-9 shrink-[3]" : "min-w-9 shrink";

/** Whether all, none or some of the emails a picker is for have a label. */
export type LabelState = "on" | "off" | "mixed";

/**
 * Each label's check for a set of emails, by label id. For conversations, pass each as its row shows
 * it (`asThread`), which has the labels of all its emails. No emails: all off.
 */
export function labelStates(messages: readonly Message[], labels: readonly Label[]): Map<number, LabelState> {
  return new Map(
    labels.map((l) => {
      const count = messages.filter((m) => hasLabel(m, l.id)).length;
      return [l.id, count === 0 ? "off" : count === messages.length ? "on" : "mixed"];
    }),
  );
}

/** What a click on a label in the picker does: takes it off if all have it, else puts it on the rest. */
export const nextState = (state: LabelState | undefined) => state !== "on";

/**
 * Whether email `m` is in a label's list: it has the label, or it's someone else's (not from `own`,
 * the user's addresses in lowercase) in a conversation that does. So the row is the newest email's, as
 * in an Auto-Label's list, and the user's replies aren't listed for a label they don't have.
 */
export function inUserLabelList(label: number, m: Message, labeled: boolean, own: ReadonlySet<string>): boolean {
  return hasLabel(m, label) || (labeled && !own.has(m.address.toLowerCase()));
}

// ---- names ----

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** What's wrong with a name for a label (`id`: the one being renamed), in words for the user; null if nothing is. */
export function nameProblem(
  name: string,
  labels: readonly Label[],
  autoNames: readonly string[],
  id: number | null = null,
): string | null {
  if (!name.trim()) return "Give the label a name.";
  const taken = labels.find((l) => l.id !== id && same(l.name, name));
  if (taken) return `There's already a label called “${taken.name}”.`;
  // Gmail and Outlook know labels by name only, so the two would be one there.
  const auto = autoNames.find((n) => same(n, name));
  return auto ? `“${auto}” is an Auto-Label. Choose another name.` : null;
}

/** Labels whose name has every word of `query`. */
export function findLabels(query: string, labels: readonly Label[]): Label[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return labels.filter((l) => words.every((w) => l.name.toLowerCase().includes(w)));
}

/** What deleting a label does, for its confirmation. */
export function deleteText(name: string, accounts: readonly AccountView[]): string {
  const real = accounts.filter((a) => !a.demo);
  const gmail = real.some((a) => a.kind === "gmail");
  const outlook = real.some((a) => a.kind === "microsoft");
  const there = [gmail && "the label in Gmail", outlook && "the category in Outlook"].filter(Boolean);
  const too = there.length ? `, and ${there.join(" and ")} ${there.length > 1 ? "are" : "is"} deleted too` : "";
  return `“${name}” comes off all its emails${too}. The emails themselves stay where they are.`;
}

// ---- search ----

/** `label:po`, or `label:"purchase orders"` for a name with spaces. */
export const LABEL_QUERY = /(?:^|\s)label:(?:"([^"]*)"?|(\S+))/i;

/** `label:` as the search field would have it for this name. */
export const labelQuery = (name: string) => `label:${/\s/.test(name) ? `"${name}"` : name}`;

/** The labels `label:` means: the one with that name, or while it's being typed, those that start with it. */
export function searchedLabels(
  text: string,
  labels: readonly Label[],
  autoNames: Readonly<Record<AutoLabel, { name: string }>>,
): { labels: number[]; auto: AutoLabel[] } {
  // "purchase-orders" finds "Purchase orders" too, as in Gmail.
  const plain = (s: string) => s.trim().toLowerCase().replace(/[\s-]+/g, " ");
  const wanted = plain(text);
  const all = [
    ...labels.map((l) => ({ name: plain(l.name), id: l.id })),
    ...(Object.keys(autoNames) as AutoLabel[]).map((a) => ({ name: plain(autoNames[a].name), auto: a })),
  ];
  const exact = all.filter((l) => l.name === wanted);
  const found = exact.length ? exact : wanted ? all.filter((l) => l.name.startsWith(wanted)) : [];
  return {
    labels: found.flatMap((l) => ("id" in l ? [l.id] : [])),
    auto: found.flatMap((l) => ("auto" in l ? [l.auto] : [])),
  };
}

// ---- colors ----

/** Colors to choose from, in the order new labels get them. */
export const LABEL_COLORS = [
  "#3d8bff",
  "#3ccb6e",
  "#ff9f2e",
  "#9a6bff",
  "#ff5b5b",
  "#2cc5d2",
  "#ff6bc6",
  "#f5c400",
  "#8b6b4a",
  "#7d8794",
];

/** A new label's color: the first no label has, or once all are taken, the one fewest have. */
export function nextColor(labels: readonly Label[]): string {
  const uses = (color: string) => labels.filter((l) => l.color.toLowerCase() === color).length;
  return LABEL_COLORS.reduce((best, color) => (uses(color) < uses(best) ? color : best));
}

/** "#abc" or "abcdef" as "#rrggbb", or null if it isn't a color. */
export function hexColor(text: string): string | null {
  const hex = text.trim().replace(/^#/, "").toLowerCase();
  if (/^[0-9a-f]{6}$/.test(hex)) return `#${hex}`;
  return /^[0-9a-f]{3}$/.test(hex) ? `#${[...hex].map((c) => c + c).join("")}` : null;
}

type Channels = [number, number, number];

const channels = (hex: string): Channels => {
  const n = parseInt((hexColor(hex) ?? "#7d8794").slice(1), 16);
  return [n >> 16, (n >> 8) & 255, n & 255];
};
const toHex = (c: Channels) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;
/** `share` of `b` over `a`. */
const mix = (a: Channels, b: Channels, share: number) => a.map((v, i) => v + (b[i] - v) * share) as Channels;

function luminance(c: Channels) {
  const [r, g, b] = c.map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function ratio(a: Channels, b: Channels) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/** WCAG contrast of two colors, 1 to 21. */
export const contrast = (a: string, b: string) => ratio(channels(a), channels(b));

/** How strongly a chip is filled with its label's color. */
export const CHIP_TINT = 0.12;

/** `color`'s chip fill as it looks over `behind`. */
export const chipFill = (color: string, behind: string) => toHex(mix(channels(behind), channels(color), CHIP_TINT));

/**
 * What chips are shown on, per theme (styles.css): the page, rows under the pointer or selected, popovers and
 * the Priority card. Dark includes the Terminal theme.
 */
export const CHIP_BACKDROPS = {
  light: ["#ffffff", "#f5f6f8", "#e5f2ff", "#fff4e5", "#ffe2bf"],
  dark: ["#1f2124", "#282a2e", "#2f3237", "#193350", "#332e27", "#473b23", "#0c0c0c", "#0f2a0d", "#221d0b"],
};

/** `color`, moved toward black or white only as far as it takes to read on every one of `backdrops`. */
function readable(color: string, backdrops: string[], toward: Channels, wanted: number): string {
  const base = channels(color);
  for (let share = 0; share < 1; share += 0.04) {
    const ink = channels(toHex(mix(base, toward, share)));
    if (backdrops.every((b) => ratio(ink, channels(b)) >= wanted)) return toHex(ink);
  }
  return toHex(toward);
}

const inks = new Map<string, { light: string; dark: string }>();

/**
 * A chip's text in the light and the dark theme. The label's own color where it reads, else a darker or
 * lighter one: the user can choose any color, a pale yellow too.
 */
export function chipInk(color: string): { light: string; dark: string } {
  let ink = inks.get(color);
  if (!ink) {
    const over = (backdrops: string[]) => backdrops.map((b) => chipFill(color, b));
    ink = {
      light: readable(color, over(CHIP_BACKDROPS.light), [0, 0, 0], 4.5),
      dark: readable(color, over(CHIP_BACKDROPS.dark), [255, 255, 255], 4.5),
    };
    inks.set(color, ink);
  }
  return ink;
}

/** A chip's style. `light-dark()` follows the theme's `color-scheme`. */
export function chipStyle(color: string) {
  const { light, dark } = chipInk(color);
  const tint = Math.round(CHIP_TINT * 255).toString(16).padStart(2, "0");
  return { color: `light-dark(${light}, ${dark})`, backgroundColor: `${hexColor(color) ?? "#7d8794"}${tint}` };
}

/** A label's icon in the sidebar, which is dark in every theme: a dark color gets lighter, to be seen. */
export const sidebarInk = (color: string) => readable(color, ["#282a2e", "#2f3237", "#0053cf"], [255, 255, 255], 2.2);
