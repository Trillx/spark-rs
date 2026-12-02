import { test } from "node:test";
import assert from "node:assert/strict";
import { SEND_MAX_BYTES, parseGiphy, sendRendition } from "./gifs.ts";

const media = (name: string) => `https://media2.giphy.com/media/abc/${name}.gif?cid=1`;
const webp = (name: string) => `https://media2.giphy.com/media/abc/${name}.webp?cid=1`;

/** A GIF as GIPHY describes it, with numbers as strings. */
function giphyGif(id: string, originalBytes: number) {
  return {
    id,
    title: " This Is Fine GIF ",
    images: {
      original: { width: "480", height: "270", size: String(originalBytes), url: media("giphy"), webp: webp("giphy") },
      downsized_medium: { width: "480", height: "270", size: "3500000", url: media("giphy-downsized-medium") },
      downsized: { width: "400", height: "225", size: "1500000", url: media("giphy-downsized") },
      fixed_width: { width: "200", height: "113", size: "600000", url: media("200w"), webp: webp("200w"), webp_size: "200000" },
      fixed_width_downsampled: { width: "200", height: "113", size: "90000", url: media("200w_d"), webp: webp("200w_d"), webp_size: "40000" },
    },
  };
}

test("a GIF goes as it was made when that's small enough", () => {
  const page = parseGiphy({ data: [giphyGif("a", 1_785_236)], pagination: { total_count: 1, count: 1, offset: 0 } });
  assert.deepEqual(page.gifs, [
    {
      id: "a",
      title: "This Is Fine GIF",
      preview: { url: webp("200w_d"), width: 200, height: 113 },
      send: { url: media("giphy"), width: 480, height: 270 },
    },
  ]);
  assert.equal(page.next, null);
});

test("a big GIF goes as GIPHY's smaller cut, and one with none is left out", () => {
  const big = giphyGif("big", 9_000_000);
  assert.equal(sendRendition(big.images)?.url, media("giphy-downsized-medium"));
  const tooBig = giphyGif("huge", 20_000_000);
  for (const r of Object.values(tooBig.images)) r.size = String(SEND_MAX_BYTES + 1);
  // GIPHY didn't say how big: not sent blind.
  const unsized = giphyGif("unsized", 1);
  for (const r of Object.values(unsized.images)) r.size = "";
  const page = parseGiphy({ data: [big, tooBig, unsized] });
  assert.deepEqual(
    page.gifs.map((g) => g.id),
    ["big"],
  );
});

test("a cut that is really the original file counts as the original's size", () => {
  // As GIPHY gave it for "this is fine": downsized_medium says 3.7 MB but is the 5.2 MB original.
  const gif = giphyGif("same", 5_210_216);
  gif.images.downsized_medium.url = media("giphy").replace("cid=1", "cid=2");
  assert.equal(sendRendition(gif.images)?.url, media("giphy-downsized"));
});

test("pages continue until GIPHY's total, and repeats are dropped", () => {
  const first = parseGiphy({
    data: [giphyGif("a", 100), giphyGif("b", 100), giphyGif("a", 100)],
    pagination: { total_count: 50, count: 24, offset: 0 },
  });
  assert.deepEqual(first.gifs.map((g) => g.id), ["a", "b"]);
  assert.equal(first.next, 24);
  const seen = new Set(first.gifs.map((g) => g.id));
  const last = parseGiphy({ data: [giphyGif("b", 100), giphyGif("c", 100)], pagination: { total_count: 50, count: 26, offset: 24 } }, seen);
  assert.deepEqual(last.gifs.map((g) => g.id), ["c"]);
  assert.equal(last.next, null);
  assert.equal(parseGiphy({ data: [], pagination: { total_count: 0, count: 0, offset: 0 } }).next, null);
});

test("only https renditions with sizes are used, and junk is ignored", () => {
  const gif = giphyGif("a", 100);
  gif.images.original.url = "http://media2.giphy.com/media/abc/giphy.gif";
  assert.equal(sendRendition(gif.images)?.url, media("giphy-downsized-medium"));
  assert.deepEqual(parseGiphy(null), { gifs: [], next: null });
  assert.deepEqual(parseGiphy({ data: [null, 3, { id: 7 }, { id: "x", images: "no" }] }), { gifs: [], next: null });
  const untitled = { ...giphyGif("u", 100), title: "  " };
  assert.equal(parseGiphy({ data: [untitled] }).gifs[0].title, "GIF");
});
