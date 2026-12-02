import { invoke, isTauri } from "@tauri-apps/api/core";
import { announceSettingsChanged } from "./api";
import { parseGiphy, type GifPage } from "./lib/gifs";

// Mirrors src-tauri/src/gifs.rs. The GIPHY key goes in once and never comes
// back: the Rust side only says whether one is saved.

/**
 * The browser preview (`npm run dev`) asks GIPHY itself, with a key kept in
 * this tab only, so the picker can be tried without the desktop app.
 */
let browserKey = "";

const GIPHY = "https://api.giphy.com/v1/gifs";

export function hasGifKey(): Promise<boolean> {
  if (isTauri()) return invoke("has_gif_key");
  return Promise.resolve(!!browserKey);
}

/** Saves the key, or with `""` removes it; resolves to whether one is saved. */
export async function saveGifKey(key: string): Promise<boolean> {
  if (!isTauri()) {
    browserKey = key.trim();
    return !!browserKey;
  }
  const saved = await invoke<boolean>("save_gif_key", { key });
  announceSettingsChanged();
  return saved;
}

/** A page of GIFs for `query`, or trending ones while it's empty. */
export async function searchGifs(query: string, offset: number, seen?: ReadonlySet<string>): Promise<GifPage> {
  return parseGiphy(isTauri() ? await invoke("search_gifs", { query, offset }) : await browserSearch(query, offset), seen);
}

/** A GIF from GIPHY as a data URL, to go in the body. */
export async function downloadGif(url: string): Promise<string> {
  if (isTauri()) return invoke("download_gif", { url });
  const response = await fetch(url);
  if (!response.ok) throw new Error(`GIPHY couldn't send the GIF (${response.status}).`);
  const blob = await response.blob();
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(new Error("Couldn't read the GIF."));
    reader.readAsDataURL(blob.type === "image/gif" ? blob : new Blob([blob], { type: "image/gif" }));
  });
}

async function browserSearch(query: string, offset: number): Promise<unknown> {
  if (!browserKey) throw new Error("Add your GIPHY API key to search for GIFs.");
  const q = query.trim();
  const params = new URLSearchParams({ api_key: browserKey, limit: "24", offset: String(offset), rating: "pg" });
  if (q) params.set("q", q);
  const response = await fetch(`${GIPHY}/${q ? "search" : "trending"}?${params}`);
  if (response.status === 401 || response.status === 403) throw new Error("GIPHY didn't accept the API key.");
  if (!response.ok) throw new Error(`GIPHY couldn't answer (${response.status}).`);
  return response.json();
}
