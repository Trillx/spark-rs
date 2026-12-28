// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import { parseWhen } from "./when.ts";

/** Local time, so the tests hold in any time zone. */
const at = (y: number, m: number, d: number, h = 9, min = 0) => new Date(y, m - 1, d, h, min).getTime();
/** A Wednesday. */
const NOW = at(2026, 10, 28, 12, 10);

function says(cases: Record<string, number | null>, dayFirst = false) {
  for (const [text, time] of Object.entries(cases)) {
    const got = parseWhen(text, NOW, dayFirst);
    assert.equal(got, time, `${text}: ${got && new Date(got).toString()}`);
  }
}

test("Lengths of time count from now", () => {
  says({
    "in 2 hours": at(2026, 10, 28, 14, 10),
    "2h": at(2026, 10, 28, 14, 10),
    "30 min": at(2026, 10, 28, 12, 40),
    "1h 30m": at(2026, 10, 28, 13, 40),
    "an hour": at(2026, 10, 28, 13, 10),
    "in 3 days": at(2026, 10, 31),
    "2 weeks": at(2026, 11, 11),
    "in a month": at(2026, 11, 28),
    "in 2 days at 4pm": at(2026, 10, 30, 16),
  });
});

test("Days are at 9 AM unless a time is given", () => {
  says({
    tomorrow: at(2026, 10, 29),
    "Tomorrow 3pm": at(2026, 10, 29, 15),
    "tomorrow at 15:30": at(2026, 10, 29, 15, 30),
    "tomorrow evening": at(2026, 10, 29, 18),
    "3:15 pm tomorrow": at(2026, 10, 29, 15, 15),
    tonight: at(2026, 10, 28, 20),
    fri: at(2026, 10, 30),
    "friday 8": at(2026, 10, 30, 8),
    "on tues at noon": at(2026, 11, 3, 12),
    "next monday": at(2026, 11, 2),
    "next week": at(2026, 11, 2),
    weekend: at(2026, 10, 31),
    "12am friday": at(2026, 10, 30, 0),
  });
});

test("Today's weekday is today while the time is to come, else in a week", () => {
  says({ "wed 5pm": at(2026, 10, 28, 17), wed: at(2026, 11, 4), "wed 11am": at(2026, 11, 4, 11) });
});

test("A time alone is the next time it's that late", () => {
  says({ "5pm": at(2026, 10, 28, 17), "9am": at(2026, 10, 29), "at 8": at(2026, 10, 29, 8), noon: at(2026, 10, 29, 12) });
});

test("Dates without a year are the next ones", () => {
  says({
    "nov 5": at(2026, 11, 5),
    "5 Nov 10:30": at(2026, 11, 5, 10, 30),
    "January 5th at 2pm": at(2027, 1, 5, 14),
    "mar 3 2028": at(2028, 3, 3),
    "2026-12-24 17:00": at(2026, 12, 24, 17),
    "11/5": at(2026, 11, 5),
  });
  says({ "11/12": at(2026, 12, 11) }, true);
});

test("What isn't a time to come says nothing", () => {
  says({
    "": null,
    "later today": null,
    pick: null,
    "today 9am": null,
    "2026-01-01": null,
    "feb 30": null,
    "13/13": null,
    "tomorrow 25:00": null,
    "13pm": null,
    "friday lunch": null,
    "5": null,
  });
});
