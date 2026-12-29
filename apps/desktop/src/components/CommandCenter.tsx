import { Command as CommandIcon, type LucideIcon } from "lucide-react";
import { Fragment, useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { loadRecentCommands, rankCommands, recentCommands, rememberCommand } from "../lib/commandRank";
import { IS_MAC, isTypingTarget } from "../lib/shortcuts";

export interface Command {
  id: string;
  label: string;
  Icon: LucideIcon;
  /** Drawn in place of `Icon`: a folder's own icon. */
  mark?: ReactNode;
  /** Extra words that match, e.g. "archive" for Done. */
  keywords?: string;
  shortcut?: string;
  /** Right-side text when there is no shortcut, e.g. a snooze time. */
  detail?: string;
  run: () => void;
}

/** Goes on typing where that was when the Command Center opened; kept while one opens another (Snooze…). */
let typeOn: (() => void) | null = null;

/** How to go on typing in what has the focus now, if that's a text field or the composer. */
function typingPlace(): (() => void) | null {
  const el = document.activeElement;
  if (!(el instanceof HTMLElement) || !(isTypingTarget(el) || el.closest("[data-composer]"))) return null;
  const focus = (to: HTMLElement) => to.isConnected && to.focus({ preventScroll: true });
  const frame = el instanceof HTMLIFrameElement ? el.contentDocument : null;
  if (!frame) return () => focus(el);
  // An editor in a frame forgets its own focus and may lose the caret: they're put back too.
  const inner = frame.activeElement as HTMLElement | null;
  const selection = frame.getSelection();
  const range = selection?.rangeCount ? selection.getRangeAt(0).cloneRange() : null;
  return () => {
    focus(el);
    if (!inner?.isConnected) return;
    focus(inner);
    if (!range) return;
    selection!.removeAllRanges();
    selection!.addRange(range);
  };
}

/** The Command Center: a 500px dark-blue palette, filtered as you type. */
export default function CommandCenter({
  title,
  placeholder,
  commands,
  lead,
  remember = false,
  fallback,
  onRun,
  onClose,
}: {
  title: string;
  placeholder: string;
  commands: Command[];
  /** Listed first, under a heading, until something is typed: the email being written's own. */
  lead?: { title: string; commands: Command[] };
  /** Remembers what's run, and lists the latest under Recent. */
  remember?: boolean;
  /** A last command for what's typed, e.g. creating a folder of that name. */
  fallback?: (query: string) => Command | null;
  onRun: (command: Command) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const [recent] = useState(() => (remember ? loadRecentCommands() : []));

  // Read while rendering, before the field takes focus.
  useState(() => {
    if (!document.activeElement?.closest("[data-command-center]")) typeOn = typingPlace();
  });
  // Typing goes on where it was, unless what was run took the focus.
  useEffect(() => {
    const root = rootRef.current;
    return () =>
      queueMicrotask(() => {
        // Still there: React's strict mode only tries the cleanup.
        if (root?.isConnected) return;
        const el = document.activeElement;
        if (!el || el === document.body) typeOn?.();
      });
  }, []);

  const groups = useMemo((): { title?: string; commands: Command[] }[] => {
    const typed = query.trim();
    if (typed) {
      const found = rankCommands([...(lead?.commands ?? []), ...commands], typed, recent);
      const extra = fallback?.(typed);
      return [{ commands: extra ? [...found, extra] : found }];
    }
    const lately = recentCommands(commands, recent);
    if (!lead && !lately.length) return [{ commands }];
    return [
      ...(lead ? [lead] : []),
      ...(lately.length ? [{ title: "Recent", commands: lately }] : []),
      { title: "All commands", commands: commands.filter((c) => !lately.includes(c)) },
    ];
  }, [commands, lead, query, recent, fallback]);
  const results = groups.flatMap((g) => g.commands);
  const active = Math.min(index, Math.max(results.length - 1, 0));

  useEffect(() => {
    // The first one's heading comes into view with it.
    if (active === 0) listRef.current?.scrollTo({ top: 0 });
    else listRef.current?.querySelectorAll("[role='menuitem']")[active]?.scrollIntoView({ block: "nearest" });
  }, [active, query]);

  function run(command: Command) {
    if (remember) rememberCommand(command.id);
    onRun(command);
  }

  function onKeyDown(e: KeyboardEvent) {
    const mod = IS_MAC ? e.metaKey : e.ctrlKey;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      if (results.length) setIndex((active + step + results.length) % results.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (results[active]) run(results[active]);
    } else if (e.key === "Escape" || (mod && e.key.toLowerCase() === "k")) {
      e.preventDefault();
      onClose();
    }
  }

  let next = 0;
  return (
    <div ref={rootRef} data-command-center className="fixed inset-0 z-[2900] bg-black/20" onMouseDown={onClose}>
      <div
        role="dialog"
        aria-modal
        aria-label="Command Center"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={onKeyDown}
        className="absolute left-1/2 top-[14%] w-[500px] max-w-[calc(100vw-32px)] -translate-x-1/2 overflow-hidden rounded-lg bg-command text-white shadow-popup"
      >
        <div className="flex h-[30px] items-center gap-1.5 px-4 text-xs text-white/75">
          <CommandIcon size={12} />
          {title}
        </div>
        <input
          autoFocus
          spellCheck={false}
          placeholder={placeholder}
          className="h-[50px] w-full border-y border-white/15 bg-transparent px-4 text-base text-white outline-none selection:bg-[#3382d6] placeholder:text-white/70"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setIndex(0);
          }}
        />
        <ul ref={listRef} role="menu" className="max-h-[320px] overflow-y-auto p-1.5">
          {groups.map((g) => (
            <Fragment key={g.title ?? ""}>
              {g.title && (
                <li role="presentation" className="px-3 pb-1 pt-2 text-[11px] font-medium text-white/75">
                  {g.title}
                </li>
              )}
              {g.commands.map((c) => {
                const i = next++;
                return (
                  <li
                    key={c.id}
                    role="menuitem"
                    aria-selected={i === active}
                    onMouseMove={() => setIndex(i)}
                    onClick={() => run(c)}
                    className={`flex h-9 cursor-default items-center gap-3 rounded-md px-3 text-[13px] ${
                      i === active ? "bg-command-row" : ""
                    }`}
                  >
                    {c.mark ?? <c.Icon size={16} className="shrink-0 opacity-80" />}
                    <span className="flex-1 truncate">{c.label}</span>
                    {c.shortcut ? (
                      <kbd className="kbd kbd-xs border-white/20 bg-white/10 font-sans text-[11px] text-white">{c.shortcut}</kbd>
                    ) : (
                      c.detail && <span className="text-xs text-white/75">{c.detail}</span>
                    )}
                  </li>
                );
              })}
            </Fragment>
          ))}
          {results.length === 0 && <li className="px-3 py-2 text-[13px] text-white/75">No matching commands</li>}
        </ul>
      </div>
    </div>
  );
}
