import { Search, X, type LucideIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { rankCommands } from "../lib/commandRank";
import { PAGE_KEYWORDS, SETTINGS, findSetting, type SettingEntry } from "../lib/settingsSearch";
import { tipAttrs } from "../lib/tooltip";
import type { SettingsPage } from "./Settings";

interface Page {
  key: SettingsPage;
  label: string;
  Icon: LucideIcon;
}

export interface SettingResult {
  id: string;
  label: string;
  keywords: string;
  page: Page;
  /** Null for the page itself. */
  setting: SettingEntry | null;
}

const LIST_ID = "settings-results";
const optionId = (i: number) => `settings-result-${i}`;

/** What's typed in Settings' search, and the pages and settings it finds. */
export function useSettingsSearch(pages: Page[], onChoose: (result: SettingResult) => void) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const input = useRef<HTMLInputElement>(null);

  const all = useMemo<SettingResult[]>(
    () => [
      ...pages.map((page) => ({ id: page.key, label: page.label, keywords: PAGE_KEYWORDS[page.key], page, setting: null })),
      ...SETTINGS.map((setting) => {
        const page = pages.find((p) => p.key === setting.page)!;
        return {
          id: `${page.key}/${setting.group ?? ""}/${setting.label}`,
          label: setting.label,
          keywords: `${setting.group ?? ""} ${page.label} ${setting.keywords ?? ""}`,
          page,
          setting,
        };
      }),
    ],
    [pages],
  );
  const searching = query.trim() !== "";
  const results = useMemo(() => (searching ? rankCommands(all, query) : []), [all, query, searching]);

  function type(text: string) {
    setQuery(text);
    setIndex(0);
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Escape" && query) {
      e.preventDefault(); // keeps Settings open
      type("");
    } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && results.length) {
      e.preventDefault();
      setIndex((index + (e.key === "ArrowDown" ? 1 : -1) + results.length) % results.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (results[index]) onChoose(results[index]);
    }
  }

  return { query, type, searching, results, index, setIndex, input, onKeyDown, onChoose };
}

type SearchState = ReturnType<typeof useSettingsSearch>;

export function SettingsSearchField({ search }: { search: SearchState }) {
  const { query, type, searching, results, index, input, onKeyDown } = search;
  return (
    <div
      role="search"
      className="flex h-8 w-56 min-w-0 items-center gap-2 rounded-lg border border-hairline px-2.5 focus-within:border-primary"
    >
      <Search size={14} className="shrink-0 text-text-2" />
      <input
        ref={input}
        role="combobox"
        aria-label="Search settings"
        aria-expanded={searching}
        aria-controls={LIST_ID}
        aria-autocomplete="list"
        aria-activedescendant={results.length ? optionId(index) : undefined}
        placeholder="Search settings"
        spellCheck={false}
        autoComplete="off"
        className="min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-text-2"
        value={query}
        onChange={(e) => type(e.target.value)}
        onKeyDown={onKeyDown}
      />
      {query && (
        <button
          className="-mr-1 grid size-5 shrink-0 place-items-center rounded text-text-2 hover:bg-base-content/10"
          aria-label="Clear search"
          {...tipAttrs({ label: "Clear", keys: "Esc" })}
          onClick={() => {
            type("");
            input.current?.focus();
          }}
        >
          <X size={13} />
        </button>
      )}
    </div>
  );
}

export function SettingsResults({ search }: { search: SearchState }) {
  const { query, results, index, setIndex, onChoose } = search;
  const list = useRef<HTMLUListElement>(null);

  useEffect(() => {
    list.current?.children[index]?.scrollIntoView({ block: "nearest" });
  }, [index, query]);

  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
      <p role="status" className={results.length ? "sr-only" : "px-3 py-2 text-[13px] leading-5 text-text-2"}>
        {results.length
          ? `${results.length} ${results.length === 1 ? "result" : "results"}`
          : `No settings match “${query.trim()}”. Try another word for it.`}
      </p>
      <ul ref={list} id={LIST_ID} role="listbox" aria-label="Settings found" className="max-w-[584px]">
        {results.map((r, i) => {
          const where = [r.setting && r.page.label, r.setting?.group, r.setting?.when].filter(Boolean).join(" · ");
          return (
            <li
              key={r.id}
              id={optionId(i)}
              role="option"
              aria-selected={i === index}
              onMouseMove={() => i !== index && setIndex(i)}
              // The field keeps the focus until the setting has it.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => onChoose(r)}
              className={`flex min-h-12 cursor-default items-center gap-3 rounded-lg px-3 py-1.5 ${
                i === index ? "bg-row-selected" : ""
              }`}
            >
              <r.page.Icon size={17} className="shrink-0 text-text-2" />
              <span className="min-w-0">
                <span className="block text-[13px] font-medium leading-5">{r.label}</span>
                {where && <span className="block text-xs leading-4 text-text-2">{where}</span>}
              </span>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/** How long a page gets to load what a setting waits for, such as the preferences. */
const LOADING_MS = 800;

/**
 * Brings the setting a search found into view and lights it up. Its page may still be loading, so it's
 * looked for again as the page fills in, until that's done or the user does something.
 */
export function useShowSetting(panel: RefObject<HTMLElement | null>, setting: SettingEntry | null) {
  useEffect(() => {
    const root = panel.current;
    if (!root || !setting) return;
    let lit: HTMLElement | null = null;
    const show = () => {
      const el = findSetting(root, setting);
      if (!el) return;
      el.scrollIntoView({ block: el.offsetHeight > root.clientHeight ? "start" : "center" });
      if (el === lit) return;
      lit?.classList.remove("setting-found");
      lit = el;
      el.classList.add("setting-found");
      // Once: hiding the page for the next search and showing it again would replay it.
      el.addEventListener("animationend", (e) => e.target === el && el.classList.remove("setting-found"));
      // The row, not its switch: an Enter held down mustn't change anything. Tab goes on to the switch.
      el.tabIndex = -1;
      el.style.outline = "none";
      el.focus({ preventScroll: true });
    };
    show();
    const watch = new MutationObserver(show);
    watch.observe(root, { childList: true, subtree: true });
    const stop = () => {
      watch.disconnect();
      clearTimeout(timer);
      for (const type of ["wheel", "pointerdown", "keydown"]) root.removeEventListener(type, stop);
    };
    const timer = setTimeout(stop, LOADING_MS);
    for (const type of ["wheel", "pointerdown", "keydown"]) root.addEventListener(type, stop, { passive: true });
    return () => {
      stop();
      lit?.classList.remove("setting-found");
    };
  }, [panel, setting]);
}
