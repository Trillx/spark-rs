// An email's body. Its HTML is untrusted, so it shows in a sandboxed frame
// with a policy of its own: no scripts, forms or frames, only its styles and
// pictures (tracking pixels are gone by then). `allow-same-origin` is for this
// side to size the frame. The desktop app does the same (MessageBody.tsx).
//
// Safari runs none of our listeners in a frame without `allow-scripts`. So
// links open by themselves, and the frame's size is looked at now and then.
//
// On a dark phone an email shows as on the desktop: in its own dark design if
// it has one, on a white sheet if it's built to stay light, and otherwise with
// its colors adapted to the dark card (dark.js).
import { ask, el } from "./common.js";
import { backdropColor, cssColor, darkColors } from "./dark.js";

const darkDevice = matchMedia("(prefers-color-scheme: dark)");

const SANDBOX = "allow-same-origin allow-popups allow-popups-to-escape-sandbox";

/** A runaway layout stops growing here. */
const MAX_HEIGHT = 50_000;
/** No email is made for a screen wider than this. */
const MAX_WIDTH = 2_000;

/** `:root:root` outranks the email's own rules, so its height is its content's. */
const FRAME_CSS = `
:root:root { height: auto !important; min-height: 0 !important; overflow-y: hidden !important; overflow-x: auto; color-scheme: light; -webkit-text-size-adjust: 100%; text-size-adjust: 100%; }
:root:root > body { height: auto !important; min-height: 0 !important; box-sizing: border-box; }
body { margin: 0; background: #fff; color: #141414; font: 16px/1.5 -apple-system, system-ui, sans-serif; overflow-wrap: break-word; }
img { max-width: 100%; height: auto; }
img[src^="cid:" i] { visibility: hidden; }
table { max-width: 100%; }
pre { white-space: pre-wrap; }
a { color: #0062cc; }
#spark-quoted[hidden] { display: none !important; }
`;

/** On the dark `card`. An email being adapted is hidden until `adaptColors` has run, so it doesn't flash. */
const darkFrameCss = (card, adapting) => `
:root:root { color-scheme: dark; ${adapting ? "visibility: hidden;" : ""} }
body { background: ${cssColor(card)}; color: #dee3eb; }
a { color: #62aeff; }
`;

/** Where mail apps' replies start their quote of earlier mail (MessageBody.tsx has which is whose). */
const QUOTE_MARKERS = [
  ".gmail_quote_container",
  ".gmail_quote",
  "#divRplyFwdMsg",
  "#appendonsend",
  "[id^='mail-editor-reference-message-container']",
  "div[style*='border-top:solid #E1E1E1' i]",
  "div[style*='border-top:solid #B5C4DF' i]",
  ".moz-cite-prefix",
  "blockquote[type='cite' i]",
  ".yahoo_quoted",
  ".protonmail_quote",
  ".zmail_extra",
  // Ours and Spark's: also around a forwarded email, which stays.
  "[name='messageReplySection']:has(> blockquote[type='cite' i])",
].join(", ");

/** How a plain-text reply's quote starts: an attribution line, Outlook's header, or "> " lines. */
const TEXT_QUOTE = [
  /^(?:On\b[^]{0,300}?|[^\n]{1,200}\s)wrote:\s*(?:\n|$)/,
  /^-{2,}\s*Original Message\s*-{2,}/i,
  /^From:[^\n]*\n(?:Sent|Date):/,
  /^>/,
];

/** Web and email addresses written out in text, without the punctuation that
 * ends a sentence. Brackets are part of one only in pairs. */
const LINK =
  /\bhttps?:\/\/(?:[^\s<>"()]|\([^\s<>"()]*\))*(?:\([^\s<>"()]*\)|[^\s<>"().,;:!?'*\]}])|(?<![\w.%+-])[\w.%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,}\b/gi;

/** `text`'s pieces, its addresses as links. */
export function linked(text) {
  const parts = [];
  let last = 0;
  for (const { 0: found, index } of text.matchAll(LINK)) {
    const a = el("a", "", found);
    if (/^http/i.test(found)) Object.assign(a, { href: found, target: "_blank", rel: "noopener noreferrer" });
    else {
      a.href = `#compose-${encodeURIComponent(found)}`;
      a.dataset.types = "";
    }
    parts.push(text.slice(last, index), a);
    last = index + found.length;
  }
  return [...parts, text.slice(last)];
}

/** The "•••" that shows or hides a reply's quote of earlier mail. */
function quoteToggle(show) {
  const button = el("button", "quote", "•••");
  const set = (shown) => {
    button.ariaExpanded = String(shown);
    button.ariaLabel = shown ? "Hide quoted text" : "Show quoted text";
    show(shown);
  };
  button.addEventListener("click", () => set(button.ariaExpanded !== "true"));
  set(false);
  return button;
}

function textBody(text) {
  const paragraphs = text.trim().replace(/\r\n?/g, "\n").split(/\n{2,}/);
  const start = paragraphs.findIndex((p) => TEXT_QUOTE.some((quote) => quote.test(p.trimStart())));
  const block = (part) => el("div", "text", ...linked(part.join("\n\n")));
  // One that's all quote shows it.
  if (start < 1) return [block(paragraphs)];
  const quoted = block(paragraphs.slice(start));
  return [
    block(paragraphs.slice(0, start)),
    quoteToggle((shown) => (quoted.hidden = !shown)),
    quoted,
  ];
}

/** Moves a reply's quote, from its marker to the end, into a hidden `#spark-quoted`. */
function foldQuote(doc) {
  const { body } = doc;
  let start = body.querySelector(QUOTE_MARKERS);
  if (!start) return false;
  // Outlook rules a line above its header block.
  if (start.previousElementSibling?.tagName === "HR") start = start.previousElementSibling;
  const before = doc.createRange();
  before.setStart(body, 0);
  before.setEndBefore(start);
  if (!before.toString().trim() && !before.cloneContents().querySelector("img")) return false;
  const quote = doc.createRange();
  quote.setStartBefore(start);
  quote.setEndAfter(body.lastChild);
  const folded = doc.createElement("div");
  folded.id = "spark-quoted";
  folded.hidden = true;
  folded.append(quote.extractContents());
  body.append(folded);
  return true;
}

const XLINK = "http://www.w3.org/1999/xlink";

/**
 * How a dark device shows an email: in its own dark design ("native"), kept
 * "light", or with its colors changed ("adapt"). Spark's test, which
 * MessageBody.tsx explains.
 */
function emailScheme(doc) {
  const meta = (name) => doc.querySelector(`meta[name="${name}" i]`)?.getAttribute("content")?.toLowerCase() ?? "";
  if (meta("supported-color-schemes").includes("dark")) return "native";
  const styles = [...doc.querySelectorAll("style")].map((style) => style.textContent).join("\n");
  const declaresDark =
    meta("color-scheme").includes("dark") || /(?:supported-)?color-scheme\s*:[^;}]*dark/i.test(styles);
  const light =
    [...doc.querySelectorAll("style[media], link[media]")].some((found) =>
      /prefers-color-scheme/i.test(found.getAttribute("media")),
    ) ||
    (doc.querySelector('meta[http-equiv="X-UA-Compatible" i]') && !declaresDark) ||
    doc.querySelector('img[src*="ssl-images-amazon"], #aapl-desktop, #aapl-mobile');
  return light ? "light" : "adapt";
}

/**
 * The document for an email's frame, how it's shown (`emailScheme`) and
 * whether it folds a quote. `card` is the dark color it's on, if it's dark.
 */
function frameDocument(html, card) {
  const doc = new DOMParser().parseFromString(html, "text/html");
  // Before its <meta http-equiv> tags go: they count.
  const scheme = card ? emailScheme(doc) : "light";
  const dark = scheme !== "light";
  const banned = "script, meta[http-equiv], base, link, iframe, frame, frameset, object, embed, template";
  for (const found of doc.querySelectorAll(banned)) found.remove();
  for (const link of doc.querySelectorAll("a, area")) {
    const href = (link.getAttribute("href") ?? link.getAttributeNS(XLINK, "href") ?? "").trim();
    link.removeAttribute("href");
    link.removeAttributeNS(XLINK, "href");
    if (!/^(?:https?|mailto|tel):/i.test(href)) continue;
    link.setAttribute(link instanceof SVGElement ? "xlink:href" : "href", href);
    link.setAttribute("target", "_blank");
    link.setAttribute("rel", "noopener noreferrer");
  }
  // It's as dark as it's shown, whatever this device's theme: always-true and always-false queries.
  const query = /\(\s*prefers-color-scheme\s*:\s*(dark|light)\s*\)/gi;
  const answer = (_, asked) => ((asked.toLowerCase() === "dark") === dark ? "(color)" : "(monochrome)");
  for (const style of doc.querySelectorAll("style")) {
    style.textContent = style.textContent.replace(query, answer);
    if (style.media) style.media = style.media.replace(query, answer);
  }
  const quoted = foldQuote(doc);
  doc.head.insertAdjacentHTML(
    "afterbegin",
    `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: https:; style-src 'unsafe-inline'; font-src data:">
     <meta name="referrer" content="no-referrer"><meta name="viewport" content="width=device-width">
     <meta name="color-scheme" content="${dark ? "dark" : "light"}">
     <style>${FRAME_CSS}${dark ? darkFrameCss(card, scheme === "adapt") : ""}</style>`,
  );
  return { srcdoc: `<!doctype html>${doc.documentElement.outerHTML}`, scheme, quoted };
}

/** Changes the colors that don't read on the dark `card`, then shows the document. */
function adaptColors(doc, card) {
  try {
    for (const { el, color, background } of darkColors(doc, card)) {
      if (color) el.style.setProperty("color", cssColor(color), "important");
      if (background) el.style.setProperty("background-color", cssColor(background), "important");
    }
  } finally {
    doc.documentElement.style.setProperty("visibility", "visible");
  }
}

/** Whether the frame has its email, all of it. */
const parsed = (frame) =>
  frame.contentDocument?.URL === "about:srcdoc" && frame.contentDocument.readyState !== "loading";

/**
 * Keeps the frame as tall as its email, and shrinks one that's too wide for
 * the screen to fit, for as long as the frame is on the page. `each` runs
 * first every time.
 */
function keepFitting(frame, each) {
  const began = performance.now();
  let shown, screen, natural;
  const fit = () => {
    if (!frame.isConnected) return;
    each();
    const doc = frame.contentDocument;
    const width = frame.clientWidth;
    if (width && doc?.URL === "about:srcdoc" && doc.body) {
      const { documentElement: root, body } = doc;
      if (doc !== shown || width !== screen) {
        [shown, screen, natural] = [doc, width, width];
        for (const name of ["width", "max-width", "zoom"]) body.style.removeProperty(name);
      }
      // Shrunk to fit, it may turn out to need more still.
      for (let i = 0; i < 4 && root.scrollWidth > width + 1 && natural < MAX_WIDTH; i++) {
        natural = Math.min(MAX_WIDTH, Math.ceil((natural * root.scrollWidth) / width));
        body.style.setProperty("width", `${natural}px`, "important");
        body.style.setProperty("max-width", "none", "important");
        body.style.setProperty("zoom", width / natural, "important");
      }
      const height = Math.min(Math.ceil(root.getBoundingClientRect().height), MAX_HEIGHT);
      if (frame.style.height !== `${height}px`) frame.style.height = `${height}px`;
    }
    setTimeout(fit, performance.now() - began < 5_000 ? 60 : 500);
  };
  fit();
}

/** Puts the pictures an email has inside it in place, once the server has them. */
async function showImages(frame, id) {
  const images = await ask("GET", `/api/mail/${id}/images`);
  const name = (src) => {
    const cid = src.trim().slice(4);
    try {
      return decodeURIComponent(cid);
    } catch {
      return cid;
    }
  };
  const put = () => {
    for (const img of frame.contentDocument.querySelectorAll('img[src^="cid:" i]')) {
      const data = images[name(img.getAttribute("src"))];
      if (data) img.src = data;
    }
  };
  while (frame.isConnected && !parsed(frame)) await new Promise((done) => setTimeout(done, 30));
  if (frame.isConnected) put();
}

/** Fills `box` with the body of email `id`: its HTML, or else its text. */
export function showBody(box, id, { html, text }) {
  if (!html) {
    box.append(...textBody(text));
    return;
  }
  const sheet = el("div", "sheet");
  box.append(sheet);
  let frame;
  let quoteShown = false;
  const showQuote = () => {
    const folded = frame.contentDocument?.getElementById("spark-quoted");
    if (folded) folded.hidden = !quoteShown;
  };
  /** Shows the email for the device's theme, and again once that changes. */
  const show = () => {
    const dark = darkDevice.matches;
    const card = dark && backdropColor(box);
    const { srcdoc, scheme, quoted } = frameDocument(html, card);
    // As tall as the last one, so the page doesn't jump.
    const height = frame?.style.height ?? "";
    frame = el("iframe");
    frame.setAttribute("sandbox", SANDBOX);
    frame.title = "Email";
    frame.referrerPolicy = "no-referrer";
    frame.style.height = height;
    frame.srcdoc = srcdoc;
    sheet.classList.toggle("white", scheme === "light");
    sheet.replaceChildren(frame);
    let ready = false;
    keepFitting(frame, () => {
      if (dark !== darkDevice.matches) return show();
      if (ready || !parsed(frame)) return;
      ready = true;
      if (scheme === "adapt") adaptColors(frame.contentDocument, card);
      showQuote();
    });
    // Pictures that don't come leave their place empty.
    if (/["'=(]cid:/i.test(html)) showImages(frame, id).catch(() => {});
    return quoted;
  };
  if (show()) {
    box.append(
      quoteToggle((shown) => {
        quoteShown = shown;
        showQuote();
      }),
    );
  }
}
