import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { chipFill, contrast } from "./userLabels.ts";

// The light theme's colors as styles.css has them. Words need 4.5:1 against what's behind them (WCAG AA).

const css = readFileSync(new URL("../styles.css", import.meta.url), "utf8");
// The light theme comes first; the dark one and Terminal set the same names further down.
const color = (name: string) => {
  const found = new RegExp(`--${name}: (#[0-9a-f]{6});`).exec(css);
  assert.ok(found, `--${name} is a color in styles.css`);
  return found[1];
};
const reads = (ink: string, behind: string, what: string) => {
  const ratio = contrast(ink, behind);
  assert.ok(ratio >= 4.5, `${what}: ${ratio.toFixed(2)}`);
};

const PAGE = color("color-base-100");
const SELECTED = color("spark-row-selected");

test("the light theme's gray text reads", () => {
  for (const behind of [PAGE, color("color-base-200"), color("spark-chip"), SELECTED, color("spark-priority-fill")]) {
    reads(color("spark-text-2"), behind, `text-2 on ${behind}`);
  }
  reads(color("spark-text-3"), PAGE, "text-3");
});

test("its colors read as words, and white reads on them", () => {
  for (const name of ["primary", "secondary", "success", "warning", "error", "info", "accent"]) {
    const ink = color(`color-${name}`);
    reads(ink, PAGE, name);
    reads("#ffffff", ink, `white on ${name}`);
  }
  for (const name of ["primary", "success", "warning", "error"]) {
    const ink = color(`color-${name}`);
    reads(ink, SELECTED, `${name} on a selected row`);
    reads(ink, chipFill(ink, PAGE), `${name} on its own tint`);
  }
});

test("words in the Priority and pin colors read", () => {
  for (const behind of [PAGE, SELECTED, color("spark-priority-fill"), color("spark-priority-line")]) {
    reads(color("spark-priority-ink"), behind, `priority on ${behind}`);
  }
  reads(color("spark-pin-ink"), PAGE, "pin");
  reads(color("spark-pin-ink"), SELECTED, "pin on a selected row");
});
