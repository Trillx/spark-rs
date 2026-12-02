import { LoaderCircle, Search } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { KEY_STORE } from "../ai";
import { downloadGif, hasGifKey, saveGifKey, searchGifs } from "../gifs";
import type { Gif } from "../lib/gifs";
import { useDismissable } from "./Dropdown";

/** How long typing pauses before GIPHY is asked. */
const SEARCH_DELAY_MS = 300;

interface Results {
  query: string;
  gifs: Gif[];
  next: number | null;
  loading: boolean;
  error: string | null;
}

const EMPTY: Results = { query: "", gifs: [], next: 0, loading: true, error: null };

/**
 * The composer's GIF button: GIPHY search on the user's own key, opening
 * above the toolbar. Trending GIFs show until something is typed; picking
 * one puts it in the body where the caret was.
 */
export default function GifPicker({
  trigger,
  onPick,
}: {
  trigger: (props: { open: boolean; toggle: () => void }) => ReactNode;
  /** Puts the GIF (a data URL) in the body. */
  onPick: (dataUrl: string) => Promise<void> | void;
}) {
  const [open, setOpen, ref] = useDismissable();
  /** Whether a key is saved; null while that's being checked. */
  const [hasKey, setHasKey] = useState<boolean | null>(null);

  useEffect(() => {
    if (!open) return;
    let live = true;
    hasGifKey().then(
      (has) => live && setHasKey(has),
      () => live && setHasKey(false),
    );
    return () => {
      live = false;
    };
  }, [open]);

  return (
    <div ref={ref} className="relative">
      {trigger({ open, toggle: () => setOpen((o) => !o) })}
      {open && (
        <div
          role="dialog"
          aria-label="GIFs"
          className="absolute bottom-full left-0 z-[2020] mb-1 flex w-[360px] flex-col rounded-xl border border-hairline bg-popover p-2 text-[13px] text-base-content shadow-popup"
        >
          {hasKey === null ? (
            <div className="grid h-24 place-items-center">
              <LoaderCircle size={18} className="animate-spin text-text-2" />
            </div>
          ) : hasKey ? (
            <SearchPanel
              onPick={async (url) => {
                await onPick(url);
                setOpen(false);
              }}
              onKeyRefused={() => setHasKey(false)}
            />
          ) : (
            <KeySetup onSaved={() => setHasKey(true)} />
          )}
        </div>
      )}
    </div>
  );
}

function SearchPanel({ onPick, onKeyRefused }: { onPick: (dataUrl: string) => Promise<void>; onKeyRefused: () => void }) {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<Results>(EMPTY);
  /** The GIF being fetched to go in. */
  const [adding, setAdding] = useState<string | null>(null);
  const [addError, setAddError] = useState<string | null>(null);
  /** Answers to an older search are dropped. */
  const latest = useRef(0);
  const resultsNow = useRef(results);
  resultsNow.current = results;

  function load(q: string, more: boolean) {
    const current = resultsNow.current;
    const offset = more ? current.next : 0;
    if (offset === null) return;
    const ask = ++latest.current;
    const kept = more ? current.gifs : [];
    setResults({ query: q, gifs: kept, next: offset, loading: true, error: null });
    searchGifs(q, offset, new Set(kept.map((g) => g.id))).then(
      (page) => {
        if (ask !== latest.current) return;
        setResults({ query: q, gifs: [...kept, ...page.gifs], next: page.next, loading: false, error: null });
      },
      (error) => {
        if (ask !== latest.current) return;
        const text = String(error).replace(/^Error: /, "");
        setResults({ query: q, gifs: kept, next: offset, loading: false, error: text });
      },
    );
  }

  useEffect(() => {
    const timer = setTimeout(() => load(query, false), query.trim() ? SEARCH_DELAY_MS : 0);
    return () => clearTimeout(timer);
  }, [query]);

  async function pick(gif: Gif) {
    if (adding) return;
    setAdding(gif.id);
    setAddError(null);
    try {
      await onPick(await downloadGif(gif.send.url));
    } catch (error) {
      setAddError(String(error).replace(/^Error: /, ""));
    } finally {
      setAdding(null);
    }
  }

  const refused = results.error?.includes("API key");
  const columns: Gif[][] = [[], []];
  // Shortest column first, so the two stay level.
  const heights = [0, 0];
  for (const gif of results.gifs) {
    const c = heights[0] <= heights[1] ? 0 : 1;
    columns[c].push(gif);
    heights[c] += gif.preview.height / gif.preview.width;
  }

  return (
    <>
      <label className="mb-2 flex h-8 items-center gap-2 rounded-lg border border-hairline bg-base-100 px-2.5 focus-within:outline focus-within:outline-2 focus-within:outline-primary">
        <Search size={14} className="shrink-0 text-text-2" />
        <input
          autoFocus
          aria-label="Search GIPHY"
          placeholder="Search GIPHY"
          spellCheck={false}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          className="min-w-0 flex-1 bg-transparent text-[13px] outline-none"
        />
      </label>
      <div
        className="h-72 overflow-y-auto"
        onScroll={(e) => {
          const el = e.currentTarget;
          const r = resultsNow.current;
          if (!r.loading && !r.error && r.next !== null && el.scrollTop + el.clientHeight > el.scrollHeight - 160) {
            load(r.query, true);
          }
        }}
      >
        {results.gifs.length > 0 && (
          <div className="flex gap-1.5">
            {columns.map((column, i) => (
              <div key={i} className="flex min-w-0 flex-1 flex-col gap-1.5">
                {column.map((gif) => (
                  <button
                    key={gif.id}
                    title={gif.title}
                    aria-label={gif.title}
                    disabled={!!adding}
                    onClick={() => void pick(gif)}
                    style={{ aspectRatio: `${gif.preview.width} / ${gif.preview.height}` }}
                    className="relative block w-full overflow-hidden rounded-md bg-base-content/10 hover:ring-2 hover:ring-primary disabled:cursor-default"
                  >
                    <img src={gif.preview.url} alt="" loading="lazy" className="size-full object-cover" />
                    {adding === gif.id && (
                      <span className="absolute inset-0 grid place-items-center bg-black/40">
                        <LoaderCircle size={20} className="animate-spin text-white" />
                      </span>
                    )}
                  </button>
                ))}
              </div>
            ))}
          </div>
        )}
        {results.loading && (
          <div className="grid h-16 place-items-center">
            <LoaderCircle size={18} className="animate-spin text-text-2" />
          </div>
        )}
        {!results.loading && !results.error && results.gifs.length === 0 && (
          <p className="px-2 py-8 text-center text-text-2">
            {results.query.trim() ? `No GIFs for “${results.query.trim()}”.` : "No GIFs to show."}
          </p>
        )}
        {results.error && (
          <div className="px-2 py-6 text-center">
            <p className="text-error">{results.error}</p>
            {refused ? (
              <button className="btn btn-ghost btn-sm mt-2 rounded-lg" onClick={onKeyRefused}>
                Change the API key
              </button>
            ) : (
              <button className="btn btn-ghost btn-sm mt-2 rounded-lg" onClick={() => load(results.query, results.gifs.length > 0)}>
                Try Again
              </button>
            )}
          </div>
        )}
      </div>
      <div className="flex items-center justify-between gap-2 px-1 pt-2 text-[11px] text-text-2">
        <span className="min-w-0 truncate text-error">{addError}</span>
        <span className="shrink-0 font-semibold tracking-wide">Powered by GIPHY</span>
      </div>
    </>
  );
}

/** No key yet (or GIPHY turned it down): where to put one. */
function KeySetup({ onSaved }: { onSaved: () => void }) {
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  return (
    <form
      className="flex flex-col gap-2 p-1"
      onSubmit={(e) => {
        e.preventDefault();
        if (!key.trim() || saving) return;
        setSaving(true);
        saveGifKey(key).then(
          (saved) => {
            setSaving(false);
            if (saved) onSaved();
          },
          (err) => {
            setSaving(false);
            setError(String(err));
          },
        );
      }}
    >
      <p className="font-semibold">Search GIFs with GIPHY</p>
      <p className="text-xs leading-[18px] text-text-2">
        GIF search runs on your own GIPHY API key, free from developers.giphy.com. It's stored in {KEY_STORE}, and
        your searches go straight to GIPHY.
      </p>
      <div className="flex items-center gap-1.5">
        <input
          autoFocus
          type="password"
          autoComplete="off"
          spellCheck={false}
          aria-label="GIPHY API key"
          placeholder="GIPHY API key"
          value={key}
          onChange={(e) => setKey(e.target.value)}
          className="input input-sm h-8 min-w-0 flex-1 rounded-lg border-hairline bg-base-100 text-[13px] focus:outline-primary"
        />
        <button type="submit" className="btn btn-primary btn-sm h-8 rounded-lg" disabled={!key.trim() || saving}>
          Save
        </button>
      </div>
      {error && <p className="text-xs text-error">{error}</p>}
    </form>
  );
}
