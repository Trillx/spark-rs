// GIPHY's answers, as the GIF picker uses them. GIPHY gives each GIF in many
// renditions; the picker shows a small one and sends one that mail takes.

/** One rendition of a GIF. */
export interface Rendition {
  url: string;
  width: number;
  height: number;
}

export interface Gif {
  id: string;
  title: string;
  /** Small and light, for the picker's grid. */
  preview: Rendition;
  /** What goes in the email. */
  send: Rendition;
}

export interface GifPage {
  gifs: Gif[];
  /** The offset of the next page, or null at the end. */
  next: number | null;
}

/**
 * The biggest GIF the picker sends. Readers (spark-rs too) stop showing
 * inline pictures over 5 MB, and a few of them would fill a 25 MB email.
 */
export const SEND_MAX_BYTES = 4 * 1024 * 1024;

/** Best first: the GIF as it was made, then GIPHY's smaller cuts of it. */
const SEND_ORDER = ["original", "downsized_medium", "downsized", "downsized_small", "fixed_width"];
/** Lightest first; webp where GIPHY has it, since the grid only shows them. */
const PREVIEW_ORDER = ["fixed_width_downsampled", "fixed_width", "fixed_width_small", "downsized"];

type Raw = Record<string, unknown>;

const record = (value: unknown): Raw => (value && typeof value === "object" ? (value as Raw) : {});
/** GIPHY sends numbers as strings. */
const count = (value: unknown) => {
  const n = typeof value === "number" ? value : typeof value === "string" ? Number(value) : NaN;
  return Number.isFinite(n) && n > 0 ? n : null;
};
const https = (value: unknown) => (typeof value === "string" && value.startsWith("https://") ? value : null);

function rendition(raw: unknown, field: "url" | "webp"): (Rendition & { size: number | null }) | null {
  const r = record(raw);
  const url = https(r[field]);
  const width = count(r.width);
  const height = count(r.height);
  if (!url || !width || !height) return null;
  return { url, width, height, size: count(field === "webp" ? r.webp_size : r.size) };
}

/**
 * The rendition to send: the best one under `SEND_MAX_BYTES`. GIPHY can point
 * a smaller cut at the original file while giving it a smaller size, so a
 * file's size is the biggest any rendition using it reports.
 */
export function sendRendition(images: unknown): Rendition | null {
  const all = record(images);
  // The same file, whatever its query says.
  const file = (url: string) => url.replace(/[?#].*$/, "");
  const sizes = new Map<string, number>();
  for (const raw of Object.values(all)) {
    const r = rendition(raw, "url");
    if (r?.size) sizes.set(file(r.url), Math.max(r.size, sizes.get(file(r.url)) ?? 0));
  }
  for (const name of SEND_ORDER) {
    const r = rendition(all[name], "url");
    const size = r && sizes.get(file(r.url));
    if (r && size && size <= SEND_MAX_BYTES) return { url: r.url, width: r.width, height: r.height };
  }
  return null;
}

function previewRendition(images: unknown): Rendition | null {
  const all = record(images);
  for (const name of PREVIEW_ORDER) {
    const r = rendition(all[name], "webp") ?? rendition(all[name], "url");
    if (r) return { url: r.url, width: r.width, height: r.height };
  }
  return null;
}

/** A page of GIPHY's search or trending results; ones it can't send are left out. */
export function parseGiphy(body: unknown, seen: ReadonlySet<string> = new Set()): GifPage {
  const root = record(body);
  const data = Array.isArray(root.data) ? root.data : [];
  const gifs: Gif[] = [];
  const ids = new Set(seen);
  for (const item of data) {
    const g = record(item);
    const id = typeof g.id === "string" ? g.id : "";
    // GIPHY's pages can overlap.
    if (!id || ids.has(id)) continue;
    const send = sendRendition(g.images);
    const preview = previewRendition(g.images) ?? send;
    if (!send || !preview) continue;
    ids.add(id);
    const title = typeof g.title === "string" ? g.title.trim() : "";
    gifs.push({ id, title: title || "GIF", preview, send });
  }
  const page = record(root.pagination);
  const offset = count(page.offset) ?? 0;
  const got = count(page.count) ?? 0;
  const total = count(page.total_count);
  const next = offset + got;
  return { gifs, next: got > 0 && total !== null && next < total ? next : null };
}
