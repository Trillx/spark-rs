// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test as nodeTest } from "node:test";
import * as desktop from "./assistantText.ts";
// The phone app's copy.
import * as phone from "../../../server/web/markdown.js";

for (const [app, { citedIds, inline, parseAnswer, plainAnswer }] of [
  ["desktop", desktop],
  ["phone", phone as unknown as typeof desktop],
] as const) {
  const test = (name: string, run: () => void) => nodeTest(`${name} (${app})`, run);

  test("Answers read as paragraphs, lists and quotes", () => {
    const blocks = parseAnswer(
      "Two emails need you:\n\n- **Ana** wants the contract [[12]]\n- Bob asks about *Friday*\n  - lunch at 1\n\n1. First\n2. Second\n\n> quoted\n\n### Next steps\nDone.",
    );
    assert.deepEqual(blocks[0], { kind: "p", lines: [[{ kind: "text", text: "Two emails need you:" }]] });
    assert.equal(blocks[1].kind, "list");
    if (blocks[1].kind !== "list") return;
    assert.equal(blocks[1].ordered, false);
    assert.equal(blocks[1].items.length, 2);
    assert.deepEqual(blocks[1].items[0], [
      {
        kind: "p",
        lines: [
          [
            { kind: "strong", children: [{ kind: "text", text: "Ana" }] },
            { kind: "text", text: " wants the contract " },
            { kind: "cite", id: 12 },
          ],
        ],
      },
    ]);
    // The indented line is a list inside the second item.
    assert.equal(blocks[1].items[1][1].kind, "list");
    assert.deepEqual(blocks[2], {
      kind: "list",
      ordered: true,
      start: 1,
      items: [[{ kind: "p", lines: [[{ kind: "text", text: "First" }]] }], [{ kind: "p", lines: [[{ kind: "text", text: "Second" }]] }]],
    });
    assert.equal(blocks[3].kind, "quote");
    assert.deepEqual(blocks[4], { kind: "p", lines: [[{ kind: "text", text: "Next steps" }]], strong: true });
  });

  test("Only web and mail links become links", () => {
    assert.deepEqual(inline("[site](https://example.com) and [x](javascript:alert(1))"), [
      { kind: "link", href: "https://example.com", children: [{ kind: "text", text: "site" }] },
      { kind: "text", text: " and " },
      { kind: "text", text: "x" },
    ]);
  });

  test("Link addresses can hold parentheses", () => {
    const rust = "https://en.wikipedia.org/wiki/Rust_(programming_language)";
    assert.deepEqual(inline(`See [Rust](${rust}).`), [
      { kind: "text", text: "See " },
      { kind: "link", href: rust, children: [{ kind: "text", text: "Rust" }] },
      { kind: "text", text: "." },
    ]);
    assert.equal(plainAnswer(`See [Rust](${rust}).`, []), `See Rust (${rust}).`);
  });

  test("Unclosed marks and HTML stay text", () => {
    assert.deepEqual(inline("2 * 3 and **half"), [{ kind: "text", text: "2 * 3 and **half" }]);
    assert.deepEqual(inline("<img src=x onerror=alert(1)>"), [{ kind: "text", text: "<img src=x onerror=alert(1)>" }]);
    assert.deepEqual(inline("snake_case_name"), [{ kind: "text", text: "snake_case_name" }]);
  });

  test("Citations number the sources in first-cited order", () => {
    const text = "Due Friday [[7]]. Also [[3, 7]] and [[3]].";
    assert.deepEqual(citedIds(text), [7, 3]);
    assert.equal(plainAnswer("**Due** Friday [[7]]. Also [[3,7]].", [7, 3]), "Due Friday [1]. Also [2][1].");
    // Numbered as the chips are: an email the panel doesn't know has no chip and no number.
    assert.equal(plainAnswer("Unknown [[999]], real [[1]].", [1]), "Unknown, real [1].");
    assert.equal(plainAnswer("Bonjour ! Prêt [[1]] ?", [1]), "Bonjour ! Prêt [1] ?");
    assert.deepEqual(inline("[[3, 7]]"), [
      { kind: "cite", id: 3 },
      { kind: "cite", id: 7 },
    ]);
  });

  test("Reading an answer doesn't change how its citations are counted", () => {
    // The panel reads each line, then counts the citations in the whole text.
    inline("Yes [[123]]");
    assert.deepEqual(citedIds("Yes [[123]]"), [123]);
    assert.equal(plainAnswer("Yes [[123]]", [123]), "Yes [1]");
  });
}

nodeTest("Text appears at an even pace without half a citation", () => {
  const { revealTo } = desktop;
  const text = "See [[1234]] now";
  assert.equal(revealTo(text, 0, 3, false), 3);
  // "See [" would cut into the citation: it shows whole.
  assert.equal(revealTo(text, 3, 3, false), 12);
  assert.equal(revealTo(text, 12, 30, false), text.length);
  // A citation still arriving waits, unless nothing more is coming.
  assert.equal(revealTo("See [[12", 2, 30, false), 4);
  assert.equal(revealTo("See [[12", 2, 30, true), 8);
});

/** Every character of an answer, with what it's in. */
function letters(nodes: unknown[], at = ""): string[] {
  return nodes.flatMap((node, i) => {
    if (Array.isArray(node)) return letters(node, `${at}/${i}`);
    const { kind, text, id, ordered, strong, ...inside } = node as Record<string, unknown>;
    if (kind === "cite") return [`${at}/cite ${id}`];
    if (typeof text === "string") return [...text].map((letter) => `${at}/${kind} ${letter}`);
    const within = (inside.lines ?? inside.items ?? inside.blocks ?? inside.children) as unknown[];
    return letters(within, `${at}/${kind}${ordered ?? ""}${strong ?? ""}`);
  });
}

nodeTest("An answer that's still coming reads as the start of what it will be (phone)", () => {
  const answer = [
    "You have **four things** that need you, and *the rest* can wait.",
    "**Needs a reply**",
    "- **Ana** asks if the *hole pattern* is final [[12]]. A short yes.\n- **Bob** has [[3, 44]]\n  - *nested* too",
    "1. The [parts portal](https://example.com/a_(b)) has an order.\n2. 40 brackets at **$3**",
    "> Hello **number** 0",
    "### After that\nRun `make tea`. 2*3 = 6 and 4 * 5 = 20. [sic] ok.",
    "```\na **b** [c\n```",
    "Done, **`all`** of it.",
  ].join("\n\n");
  const all = letters(phone.parseAnswer(answer));
  for (let cut = 1; cut <= answer.length; cut++) {
    const soFar = answer.slice(0, cut);
    const now = letters(phone.parseAnswer(phone.settle(soFar)));
    assert.deepEqual(now, all.slice(0, now.length), `after ${JSON.stringify(soFar.slice(-30))}`);
  }
  assert.equal(letters(phone.parseAnswer(phone.settle(answer))).length, all.length);
  // What can't be told yet waits.
  assert.equal(phone.settle("See [[12"), "See ");
  assert.equal(phone.settle("See [the si"), "See ");
  assert.equal(phone.settle("One\n-"), "One\n");
  assert.equal(phone.settle("It's **ve"), "It's **ve**");
});
