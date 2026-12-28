// Times typed in words, for the Snooze and Remind me palettes: "fri 3pm",
// "in 2 hours", "tomorrow morning", "jan 5 at 10:30".

const HOUR_MS = 60 * 60 * 1000;
const MINUTE_MS = 60 * 1000;
/** When a day starts, as for the presets. */
const MORNING = 9;

const DAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
const MONTHS = [
  "january",
  "february",
  "march",
  "april",
  "may",
  "june",
  "july",
  "august",
  "september",
  "october",
  "november",
  "december",
];

const NUMBER = String.raw`(\d{1,3}|an?|one|two|three|four|five|six)`;
const WORDS: Record<string, number> = { a: 1, an: 1, one: 1, two: 2, three: 3, four: 4, five: 5, six: 6 };
const numberOf = (word: string) => WORDS[word] ?? Number(word);

/** The index in `names` of the one `word` starts (three letters at least, "sept" and "tues" too), or -1. */
const named = (names: string[], word: string) =>
  word.length < 3 ? -1 : names.findIndex((name) => name.startsWith(word));

/** Whether this computer writes 5 January as 5/1. */
function dayComesFirst() {
  const parts = new Intl.DateTimeFormat().formatToParts(new Date(2026, 0, 31));
  return parts.findIndex((p) => p.type === "day") < parts.findIndex((p) => p.type === "month");
}

/**
 * The time `text` says, in Unix ms, always after `now`; null if it says none, or one that has passed. A day alone
 * is 9 AM, a time alone the next time it's that late. A weekday is the next one.
 */
export function parseWhen(text: string, now = Date.now(), dayFirst = dayComesFirst()): number | null {
  let rest = ` ${text.toLowerCase().replace(/[,.]/g, " ").replace(/\s+/g, " ").trim()} `;
  if (!rest.trim()) return null;
  /** Takes what matches out of the text; whole words only. */
  const take = (pattern: string) => {
    const hit = new RegExp(`(?<= )${pattern}(?= )`).exec(rest);
    if (hit) rest = `${rest.slice(0, hit.index)}${rest.slice(hit.index + hit[0].length)}`.replace(/\s+/g, " ");
    return hit;
  };

  // "in 2 hours", "30 min", "1h 30m": from now, to the minute.
  let offset = 0;
  for (const [pattern, unit] of [
    [String.raw`(?:hours?|hrs?|h)`, HOUR_MS],
    [String.raw`(?:minutes?|mins?|m)`, MINUTE_MS],
  ] as const) {
    const hit = take(`(?:in )?${NUMBER} ?${pattern}`);
    if (hit) offset += numberOf(hit[1]) * unit;
  }
  if (offset) {
    take("and");
    return rest.trim() ? null : Math.ceil((now + offset) / MINUTE_MS) * MINUTE_MS;
  }

  // ---- the day ----

  const today = new Date(now);
  const year = today.getFullYear();
  /** Midnight `days` from today, or of another date. */
  const from = (days: number, months = 0) => new Date(year, today.getMonth() + months, today.getDate() + days);
  let day: Date | null = null;
  /** The hour the day's own word says, e.g. tonight. */
  let dayHour: number | null = null;
  /** A weekday's name today is today if the time is still to come, else in a week. */
  let weekly = false;
  /** A date without a year is the next one. */
  let yearly = false;

  /** A real date (not Feb 30), this year unless it says. */
  const dated = (y: string | undefined, month: number, date: number) => {
    const d = new Date(y ? Number(y) : year, month, date);
    if (d.getMonth() !== month || d.getDate() !== date) return false;
    day = d;
    yearly = !y;
    return true;
  };

  let hit = take(String.raw`(\d{4})-(\d{1,2})-(\d{1,2})`);
  if (hit) {
    if (!dated(hit[1], Number(hit[2]) - 1, Number(hit[3]))) return null;
  } else if ((hit = take(String.raw`(\d{1,2})/(\d{1,2})(?:/(\d{4}))?`))) {
    const [month, date] = dayFirst ? [hit[2], hit[1]] : [hit[1], hit[2]];
    if (!dated(hit[3], Number(month) - 1, Number(date))) return null;
  } else if ((hit = take(`(?:in )?${NUMBER} ?(days?|d|weeks?|wks?|w|months?)`))) {
    const n = numberOf(hit[1]);
    if (hit[2].startsWith("mo")) {
      day = from(0, n);
      // The last day of a shorter month, rather than into the one after.
      if (day.getDate() !== today.getDate()) day.setDate(0);
    } else day = from(hit[2].startsWith("w") ? n * 7 : n);
  } else if (take("today")) {
    day = from(0);
  } else if (take("tonight")) {
    day = from(0);
    dayHour = 20;
  } else if (take("(?:tomorrow|tomorow|tmrw|tmr|tom)")) {
    day = from(1);
  } else if (take("next week")) {
    day = from((1 - today.getDay() + 7) % 7 || 7);
  } else if (take("next month")) {
    day = new Date(year, today.getMonth() + 1, 1);
  } else if (take("(?:this |the )?weekend")) {
    day = from((6 - today.getDay() + 7) % 7 || 7);
  } else {
    // "jan 5", "5 january 2027", "friday": the words that are left, one by one.
    const words = rest.trim().split(" ");
    const m = words.findIndex((w) => named(MONTHS, w) >= 0);
    if (m >= 0) {
      const month = named(MONTHS, words[m]);
      const number = (w: string | undefined) => /^(\d{1,2})(?:st|nd|rd|th)?$/.exec(w ?? "")?.[1];
      const after = number(words[m + 1]);
      const date = after ?? number(words[m - 1]);
      if (!date) return null;
      const first = after ? m : m - 1;
      const y = /^\d{4}$/.test(words[first + 2] ?? "") ? words[first + 2] : undefined;
      if (!dated(y, month, Number(date))) return null;
      words.splice(first, y ? 3 : 2);
      rest = ` ${words.join(" ")} `;
    } else {
      const d = words.findIndex((w) => named(DAYS, w) >= 0);
      if (d >= 0) {
        day = from((named(DAYS, words[d]) - today.getDay() + 7) % 7);
        weekly = true;
        words.splice(d, 1);
        if (["next", "this", "on"].includes(words[d - 1])) words.splice(d - 1, 1);
        rest = ` ${words.join(" ")} `;
      }
    }
  }

  // ---- the time ----

  let hour: number | null = null;
  let minute = 0;
  hit = take(String.raw`(?:at |@ ?)?(\d{1,2})(?::(\d{2}))? ?([ap])m?`);
  if (hit) {
    hour = Number(hit[1]);
    if (hour < 1 || hour > 12) return null;
    hour = (hour % 12) + (hit[3] === "p" ? 12 : 0);
    minute = Number(hit[2] ?? 0);
  } else if ((hit = take(String.raw`(?:at |@ ?)?(\d{1,2}):(\d{2})`) ?? take(String.raw`(?:at |@ ?)(\d{1,2})`))) {
    hour = Number(hit[1]);
    minute = Number(hit[2] ?? 0);
  } else if (day && (hit = take(String.raw`(\d{1,2})`))) {
    hour = Number(hit[1]);
  } else if (take("(?:at )?noon")) hour = 12;
  else if (take("(?:in the |this )?morning")) hour = MORNING;
  else if (take("(?:in the |this )?afternoon")) hour = 14;
  else if (take("(?:in the |this )?(?:evening|night)")) hour = 18;
  if ((hour ?? 0) > 23 || minute > 59) return null;

  take("on");
  if (rest.trim() || (!day && hour === null)) return null;

  const at = new Date(day ?? from(0));
  at.setHours(hour ?? dayHour ?? MORNING, minute, 0, 0);
  if (at.getTime() <= now) {
    if (!day) at.setDate(at.getDate() + 1);
    else if (weekly) at.setDate(at.getDate() + 7);
    else if (yearly) at.setFullYear(at.getFullYear() + 1);
  }
  return at.getTime() > now ? at.getTime() : null;
}
