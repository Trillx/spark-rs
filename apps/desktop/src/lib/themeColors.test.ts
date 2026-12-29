import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { chipFill, contrast } from "./userLabels.ts";

// The light and dark themes' colors as styles.css has them. Words need 4.5:1 against what's behind them (WCAG AA).

const css = readFileSync(new URL("../styles.css", import.meta.url), "utf8");

/** The colors set by the rules whose selector ends with `selector`. */
function colors(selector: string) {
  const found = new Map<string, string>();
  for (const [, before, body] of css.matchAll(/([^{}]*)\{([^{}]*)\}/g)) {
    if (!before.trim().endsWith(selector)) continue;
    for (const [, name, value] of body.matchAll(/--([\w-]+): (#[0-9a-f]{6});/g)) found.set(name, value);
  }
  return (name: string) => {
    const value = found.get(name);
    assert.ok(value, `--${name} is a color of ${selector}`);
    return value;
  };
}
const THEMES = { light: colors('[data-theme="spark-light"]'), dark: colors('[data-theme="spark-dark"]') };

const reads = (ink: string, behind: string, what: string) => {
  const ratio = contrast(ink, behind);
  assert.ok(ratio >= 4.5, `${what}: ${ink} on ${behind} is ${ratio.toFixed(2)}`);
};

for (const [theme, color] of Object.entries(THEMES)) {
  const page = color("color-base-100");
  const selected = color("spark-row-selected");
  const fill = color("spark-priority-fill");

  test(`${theme}: gray text reads`, () => {
    for (const behind of [page, color("color-base-200"), color("spark-chip"), color("spark-popover"), selected, fill]) {
      reads(color("spark-text-2"), behind, "text-2");
    }
    reads(color("spark-text-3"), page, "text-3");
  });

  test(`${theme}: colors read as words`, () => {
    for (const name of ["primary", "secondary", "success", "warning", "error", "info", "accent"]) {
      const ink = color(`color-${name}`);
      for (const behind of [page, color("spark-popover"), selected]) reads(ink, behind, name);
      reads(ink, chipFill(ink, page), `${name} on its own tint`);
    }
  });

  test(`${theme}: words in the Priority and pin colors read`, () => {
    for (const behind of [page, selected, fill, color("spark-priority-line")]) reads(color("spark-priority-ink"), behind, "priority");
    for (const behind of [page, selected]) reads(color("spark-pin-ink"), behind, "pin");
  });
}

test("white reads on what's solid blue or red", () => {
  for (const name of ["primary", "error"]) {
    reads("#ffffff", THEMES.light(`color-${name}`), `light ${name}`);
    const dark = colors(`[data-theme="spark-dark"] :is(.btn-${name}, .text-${name}-content)`);
    reads("#ffffff", dark(`color-${name}`), `dark ${name}`);
  }
});

test("dark is the same chosen or from the system", () => {
  const blocks = [
    ['[data-theme="spark-dark"]', ":root:not([data-theme])"],
    ['[data-theme="spark-dark"]', ':root:not([data-theme="spark-light"])'],
  ];
  const names = (prefix: string) => [...new Set([...css.matchAll(new RegExp(`--(${prefix}-[\\w-]+):`, "g"))].map((m) => m[1]))];
  const same = (chosen: string, system: string, prefix: string) => {
    const [a, b] = [colors(chosen), colors(system)];
    let compared = 0;
    for (const name of names(prefix)) {
      let ours: string;
      try {
        ours = b(name);
      } catch {
        // Not set for the system's dark, or not a plain color.
        continue;
      }
      assert.equal(a(name), ours, name);
      compared++;
    }
    assert.ok(compared > 5);
  };
  same(blocks[0][0], blocks[0][1], "color");
  same(blocks[1][0], blocks[1][1], "spark");
});
