// Which commands the Command Center shows for what's typed, best first, and the ones used lately.
// Settings' search ranks with it too.

/** What ranking reads of a command. */
export interface Rankable {
  id: string;
  label: string;
  keywords?: string;
}

const RECENT_KEY = "spark-rs:recent-commands";
/** How many are remembered, and how many Recent shows: some are only there for certain emails. */
const REMEMBERED = 20;
export const RECENT_SHOWN = 4;

/**
 * Never under Recent, whose first command is what Enter runs: what sends, deletes or blocks, or
 * changes a whole list.
 */
const NOT_RECENT =
  /^(?:trash|delete-forever|empty|spam|unsubscribe.*|block-.*|accept-all|mark-all-.*|send-.*|draft-.*|priority-senders)$/;

/** The words in a text; one with a hyphen counts by its parts too, so "drafts" starts one in Auto-Drafts. */
const wordsOf = (text: string) =>
  (text.toLowerCase().match(/[\p{L}\p{N}+@.-]+/gu) ?? []).flatMap((w) => (w.includes("-") ? [w, ...w.split("-").filter(Boolean)] : [w]));

/** How well a command fits: 0 is best, null not at all. */
function fit(c: Rankable, query: string, typed: string[]): number | null {
  const label = c.label.toLowerCase().replace(/…$/, "");
  if (label === query) return 0;
  if (label.startsWith(query)) return 1;
  const inLabel = wordsOf(label);
  if (typed.every((t) => inLabel.some((w) => w.startsWith(t)))) return 2;
  const inAny = [...inLabel, ...wordsOf(c.keywords ?? "")];
  if (typed.every((t) => inAny.some((w) => w.startsWith(t)))) return 3;
  const text = `${label} ${c.keywords ?? ""}`.toLowerCase();
  return typed.every((t) => text.includes(t)) ? 4 : null;
}

/** The commands that match every word of `query`, best first; equals go by how lately they were used, then as listed. */
export function rankCommands<T extends Rankable>(commands: T[], query: string, recent: string[] = []): T[] {
  const typed = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!typed.length) return commands;
  const whole = typed.join(" ");
  const lately = (c: T) => {
    const i = recent.indexOf(c.id);
    return i < 0 ? recent.length : i;
  };
  return commands
    .flatMap((c, i) => {
      const score = fit(c, whole, typed);
      return score === null ? [] : [{ c, i, score, used: lately(c) }];
    })
    .sort((a, b) => a.score - b.score || a.used - b.used || a.i - b.i)
    .map(({ c }) => c);
}

/** The ones used lately that are on offer now, latest first. */
export function recentCommands<T extends Rankable>(commands: T[], recent: string[]): T[] {
  return recent.flatMap((id) => commands.find((c) => c.id === id) ?? []).slice(0, RECENT_SHOWN);
}

export function loadRecentCommands(): string[] {
  try {
    const saved = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id) => typeof id === "string") : [];
  } catch {
    return [];
  }
}

export function rememberCommand(id: string) {
  if (NOT_RECENT.test(id)) return;
  const next = [id, ...loadRecentCommands().filter((x) => x !== id)].slice(0, REMEMBERED);
  localStorage.setItem(RECENT_KEY, JSON.stringify(next));
}
