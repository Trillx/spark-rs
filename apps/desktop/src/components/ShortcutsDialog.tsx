import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { findShortcuts, type ShortcutGroup } from "../lib/shortcuts";
import { tipAttrs } from "../lib/tooltip";

/** Every keyboard shortcut, by what it's for, with a field to find one. Esc or a click outside closes it. */
export default function ShortcutsDialog({ groups, onClose }: { groups: ShortcutGroup[]; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const found = findShortcuts(groups, query);

  useEffect(() => {
    // Capture phase, so Esc closes this and nothing behind it.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      onClose();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  return (
    <div className="fixed inset-0 z-[2950] grid place-items-center bg-black/30" onMouseDown={onClose}>
      <div
        role="dialog"
        aria-modal
        aria-label="Keyboard shortcuts"
        // Takes focus from a click on its text, so keys never reach the mail behind it.
        tabIndex={-1}
        className="flex max-h-[calc(100vh-80px)] w-[920px] max-w-[calc(100vw-32px)] flex-col overflow-hidden rounded-2xl bg-base-100 text-base-content shadow-popup outline-none"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <header className="flex shrink-0 items-center gap-3 border-b border-hairline py-3 pl-6 pr-3">
          <h2 className="text-base font-semibold">Keyboard shortcuts</h2>
          <input
            autoFocus
            aria-label="Find a shortcut"
            placeholder="Find a shortcut…"
            spellCheck={false}
            className="input input-sm ml-auto w-[220px] min-w-0"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <button
            className="btn btn-circle btn-ghost btn-sm text-text-2"
            {...tipAttrs({ label: "Close", keys: "Esc" })}
            aria-label="Close"
            onClick={onClose}
          >
            <X size={17} />
          </button>
        </header>
        <div className="min-h-0 overflow-y-auto px-6 pb-2 pt-5">
          <div className="gap-x-10 sm:columns-2 lg:columns-3">
            {found.map((g) => (
              <section key={g.title} className="mb-5 break-inside-avoid">
                <h3 className="mb-1 text-xs font-semibold text-text-2">{g.title}</h3>
                <dl>
                  {g.rows.map((r) => (
                    <div key={r.label} className="flex min-h-7 items-center justify-between gap-3 text-[13px]">
                      <dt>{r.label}</dt>
                      <dd className="flex shrink-0 gap-1">
                        {r.keys.map((k) => (
                          <kbd key={k} className="kbd kbd-xs whitespace-nowrap font-sans text-[11px]">
                            {k}
                          </kbd>
                        ))}
                      </dd>
                    </div>
                  ))}
                </dl>
              </section>
            ))}
          </div>
          {found.length === 0 && <p className="pb-3 text-[13px] text-text-2">No matching shortcuts</p>}
        </div>
      </div>
    </div>
  );
}
