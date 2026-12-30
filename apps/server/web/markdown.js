// The assistant's answers: the Markdown models write, read into a tree of
// { kind, … } that assistant.js shows as elements, so nothing in an answer
// runs as HTML. Citations are `[[1234]]`, for email 1234. The desktop app's
// assistantText.ts without its types, whose tests run on this too.

const BULLET = /^(\s*)[-*•+]\s+(.*)$/;
const NUMBERED = /^(\s*)(\d{1,9})[.)]\s+(.*)$/;
/** Every citation in a text. Only for `matchAll` and `replace`, which don't leave state behind. */
const CITE = /\[\[\s*(\d+(?:\s*,\s*\d+)*)\s*\]\]/g;
/** A Markdown link, whose address may hold a pair of parentheses, as Wikipedia's often do. */
const LINK = /\[([^\]]+)\]\(((?:[^()\s]|\([^()\s]*\))+)\)/g;
const LINK_HERE = new RegExp(`^${LINK.source}`);
/** A citation where the text continues. */
const CITE_HERE = /^\[\[\s*(\d+(?:\s*,\s*\d+)*)\s*\]\]/;

export function parseAnswer(text) {
  return blocks(text.replace(/\r\n?/g, "\n").split("\n"));
}

function blocks(lines) {
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }
    const fence = /^\s*(```|~~~)/.exec(line);
    if (fence) {
      const code = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(fence[1])) code.push(lines[i++]);
      i++;
      out.push({ kind: "code", text: code.join("\n") });
      continue;
    }
    if (/^\s*>/.test(line)) {
      const quoted = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) quoted.push(lines[i++].replace(/^\s*>\s?/, ""));
      out.push({ kind: "quote", blocks: blocks(quoted) });
      continue;
    }
    if (BULLET.test(line) || NUMBERED.test(line)) {
      const [list, next] = listAt(lines, i);
      out.push(list);
      i = next;
      continue;
    }
    const heading = /^\s*#{1,6}\s+(.*)$/.exec(line);
    if (heading) {
      out.push({ kind: "p", lines: [inline(heading[1])], strong: true });
      i++;
      continue;
    }
    const para = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !BULLET.test(lines[i]) &&
      !NUMBERED.test(lines[i]) &&
      !/^\s*(>|```|~~~|#{1,6}\s)/.test(lines[i])
   ) {
      para.push(inline(lines[i++].trim()));
    }
    out.push({ kind: "p", lines: para });
  }
  return out;
}

/** The list starting at line `i`, and the line after it. */
function listAt(lines, i) {
  const first = NUMBERED.exec(lines[i]);
  const ordered = first !== null;
  const indent = (first?.[1] ?? BULLET.exec(lines[i])[1]).length;
  const items = [];
  while (i < lines.length) {
    const line = lines[i];
    const item = ordered ? NUMBERED.exec(line) : BULLET.exec(line);
    if (item && item[1].length <= indent) {
      items.push([ordered ? item[3] : item[2]]);
      i++;
      continue;
    }
    // Indented lines belong to the item above: more of its text, or a list inside it.
    const indented = line.length - line.trimStart().length > indent;
    if (items.length && line.trim() && indented) {
      items[items.length - 1].push(line.slice(Math.min(indent + 2, line.length - line.trimStart().length)));
      i++;
      continue;
    }
    // A blank line inside a list keeps it going if the next line carries on.
    if (!line.trim() && i + 1 < lines.length && (ordered ? NUMBERED : BULLET).test(lines[i + 1])) {
      i++;
      continue;
    }
    break;
  }
  return [
    { kind: "list", ordered, start: ordered ? Number(first[2]) : 1, items: items.map((item) => blocks(item)) },
    i,
  ];
}

/** Bold, italics, code, links and citations in one line. Unclosed marks stay as text. */
export function inline(text) {
  const out = [];
  let plain = "";
  const flush = () => {
    if (plain) out.push({ kind: "text", text: plain });
    plain = "";
  };
  let i = 0;
  while (i < text.length) {
    const rest = text.slice(i);
    const cite = CITE_HERE.exec(rest);
    if (cite) {
      flush();
      for (const id of cite[1].split(",")) out.push({ kind: "cite", id: Number(id.trim()) });
      i += cite[0].length;
      continue;
    }
    if (rest[0] === "`") {
      const end = rest.indexOf("`", 1);
      if (end > 1) {
        flush();
        out.push({ kind: "code", text: rest.slice(1, end) });
        i += end + 1;
        continue;
      }
    }
    const strong = /^(\*\*|__)(?=\S)([\s\S]*?\S)\1/.exec(rest);
    if (strong) {
      flush();
      out.push({ kind: "strong", children: inline(strong[2]) });
      i += strong[0].length;
      continue;
    }
    const em = /^([*_])(?=[^\s*_])([\s\S]*?[^\s*_])\1(?![*_\w])/.exec(rest);
    if (em && (rest[0] === "*" || !/\w/.test(text[i - 1] ?? ""))) {
      flush();
      out.push({ kind: "em", children: inline(em[2]) });
      i += em[0].length;
      continue;
    }
    const link = LINK_HERE.exec(rest);
    if (link) {
      flush();
      const href = safeHref(link[2]);
      if (href) out.push({ kind: "link", href, children: inline(link[1]) });
      else out.push(...inline(link[1]));
      i += link[0].length;
      continue;
    }
    plain += text[i];
    i++;
  }
  flush();
  return out;
}

/** Only web and mail links open; anything else shows as its text. */
function safeHref(href) {
  return /^(https?:\/\/|mailto:)/i.test(href) ? href : null;
}

/** The emails an answer cites, in the order it first cites them: the Sources list and its numbers. */
export function citedIds(text) {
  const ids = [];
  for (const m of text.matchAll(CITE)) {
    for (const id of m[1].split(",").map((x) => Number(x.trim()))) if (!ids.includes(id)) ids.push(id);
  }
  return ids;
}

/**
 * Plain text for the clipboard: Markdown marks gone, citations numbered as the chips are, by
 * `order` (the cited emails the panel knows), and ones it doesn't know left out.
 */
export function plainAnswer(text, order) {
  return text
    .replace(/(\s*)\[\[\s*(\d+(?:\s*,\s*\d+)*)\s*\]\]/g, (_, space, ids) => {
      const numbers = ids
        .split(",")
        .map((id) => order.indexOf(Number(id.trim())) + 1)
        .filter((n) => n > 0)
        .map((n) => `[${n}]`)
        .join("");
      // A citation left out takes the space before it along.
      return numbers ? space + numbers : "";
    })
    .replace(/(\*\*|__)(.+?)\1/g, "$2")
    .replace(/`([^`]+)`/g, "$1")
    .replace(LINK, "$1 ($2)")
    .trim();
}

/**
 * `text`, which more is coming to, so that it reads as what it will be: marks that are open are
 * closed, and what can't be told yet waits, such as half a link or a list's mark on its own.
 */
export function settle(text) {
  // In code, everything is what it is, but for the mark that ends it.
  const fences = text.match(/^\s*(?:```|~~~)/gm)?.length ?? 0;
  if (fences % 2) return text.replace(/\n[`~]{0,2}$/, "");
  if (fences && /\n(?:```|~~~)$/.test(text)) return text;
  const at = text.lastIndexOf("\n") + 1;
  let line = text.slice(at);
  if (/^\s*(?:[-*•+>]+|\d{1,9}[.)]?|#{1,6}|`+|~+)?\s*$/.test(line)) return text.slice(0, at);
  line = line.slice(0, whole(line));
  const [end, marks] = openMarks(line);
  line = line.slice(0, end);
  return text.slice(0, at) + (marks ? line.trimEnd() + marks : line);
}

/** Where `line` stops before a link or a citation that's still coming. */
function whole(line) {
  const cite = line.lastIndexOf("[[");
  if (cite >= 0 && !line.includes("]]", cite)) return cite;
  const open = line.lastIndexOf("[");
  if (open < 0 || line[open - 1] === "[") return line.length;
  const rest = line.slice(open);
  return !LINK_HERE.test(rest) && /^\[[^\]]{0,200}(?:\](?:\(\S*)?)?$/.test(rest) ? open : line.length;
}

/** Where `line` stops before marks at its end that could be anything, and what closes the open ones. */
function openMarks(line) {
  const bullet = /^\s*[-*•+]\s/.exec(line)?.[0].length ?? 0;
  const open = [];
  let i = bullet;
  while (i < line.length) {
    if (line[i] === "`") {
      const close = line.indexOf("`", i + 1);
      if (close < 0) {
        if (!line.slice(i + 1).trim()) return openMarks(line.slice(0, i));
        return [line.length, "`" + open.reverse().join("")];
      }
      i = close + 1;
      continue;
    }
    if (line[i] !== "*") {
      i++;
      continue;
    }
    let left = /^\*+/.exec(line.slice(i))[0].length;
    const next = i + left;
    if (/\S/.test(line[i - 1] ?? "")) while (open.length && left >= open.at(-1).length) left -= open.pop().length;
    if (left && next === line.length) return [next - left, open.reverse().join("")];
    // A star in a sum, as in 2*3, opens nothing.
    if (left && /\S/.test(line[next]) && (left > 1 || !/\w/.test(line[i - 1] ?? ""))) open.push(left > 1 ? "**" : "*");
    i = next;
  }
  return [line.length, open.reverse().join("")];
}
