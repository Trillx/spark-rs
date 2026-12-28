import { Check, Minus, Plus, Search, Settings2 } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { Label, Message } from "../types";
import { AUTO_LABELS } from "../lib/autoLabels";
import { useLabels } from "../lib/labels";
import { plural } from "../lib/format";
import { findLabels, labelStates, nameProblem, nextColor, nextState } from "../lib/userLabels";

export const AUTO_NAMES = Object.values(AUTO_LABELS).map((l) => l.name);

export interface LabelPickerProps {
  /**
   * The emails it's for. For conversations, each as its row shows it (`asThread`): what's checked
   * goes by their `labels`, so it follows as they change.
   */
  messages: Message[];
  /** A label checked or unchecked: put it on all of them, or take it off, at once. */
  onToggle: (label: Label, on: boolean) => void;
  /** "Create “PO”": make the label, and put it on them. Reject to keep the name typed. */
  onCreate: (name: string) => Promise<void> | void;
  /** "Manage labels…": opens Settings → Labels. */
  onManage: () => void;
  /** Esc in the search field, or something chosen that leaves the picker (Manage labels…). */
  onClose: () => void;
}

/**
 * A searchable checklist of the user's labels for one or several emails: checked for what all of them
 * have, a dash for what some have. Fills the popover, menu or dialog it's put in. The arrow keys move,
 * Enter checks, and a name that's new can be made on the spot.
 */
export default function LabelPicker({ messages, onToggle, onCreate, onManage, onClose }: LabelPickerProps) {
  const labels = useLabels();
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const [busy, setBusy] = useState(false);
  const list = useRef<HTMLUListElement>(null);

  const states = labelStates(messages, labels);
  const found = findLabels(query, labels);
  const name = query.trim();
  const problem = name ? nameProblem(name, labels, AUTO_NAMES) : null;
  const canCreate = name !== "" && problem === null;
  // The name of an Auto-Label finds nothing here, and can't be made: say why.
  const why = name !== "" && problem !== null && found.length === 0 ? problem : null;

  async function create() {
    if (busy) return;
    setBusy(true);
    try {
      await onCreate(name);
      setQuery("");
      setIndex(0);
    } catch {
      // Whoever makes it says what went wrong; the name stays, to try again.
    }
    setBusy(false);
  }

  const toggle = (l: Label) => onToggle(l, nextState(states.get(l.id)));
  const items: { key: string; run: () => void; content: ReactNode; checked?: boolean | "mixed" }[] = [
    ...found.map((l) => {
      const state = states.get(l.id);
      return {
        key: String(l.id),
        run: () => toggle(l),
        checked: state === "mixed" ? ("mixed" as const) : state === "on",
        content: (
          <>
            <span
              className={`grid size-4 shrink-0 place-items-center rounded border ${
                state === "off" ? "border-base-content/30" : "border-primary bg-primary text-primary-content"
              }`}
            >
              {state === "on" && <Check size={11} strokeWidth={3} />}
              {state === "mixed" && <Minus size={11} strokeWidth={3} />}
            </span>
            <Dot color={l.color} />
            <span className="min-w-0 flex-1 truncate">{l.name}</span>
          </>
        ),
      };
    }),
    ...(canCreate
      ? [
          {
            key: "create",
            run: () => void create(),
            content: (
              <>
                <Plus size={16} className="shrink-0 text-text-2" />
                <Dot color={nextColor(labels)} />
                <span className="min-w-0 flex-1 truncate">Create “{name}”</span>
              </>
            ),
          },
        ]
      : []),
    {
      key: "manage",
      run: () => {
        onClose();
        onManage();
      },
      content: (
        <>
          <Settings2 size={16} className="shrink-0 text-text-2" />
          <span className="min-w-0 flex-1 truncate">Manage labels…</span>
        </>
      ),
    },
  ];
  const active = Math.min(index, items.length - 1);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      setIndex((active + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length);
    } else if (e.key === "Enter") {
      items[active].run();
    } else if (e.key === "Escape") {
      onClose();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  }

  const row = (i: number) => {
    const { key, run, content, checked } = items[i];
    return (
      <li key={key} role="none">
        <button
          type="button"
          role={checked === undefined ? "menuitem" : "menuitemcheckbox"}
          aria-checked={checked}
          tabIndex={-1}
          data-index={i}
          // Focus stays in the search field, so typing and the arrow keys go on working.
          onMouseDown={(e) => e.preventDefault()}
          onMouseMove={() => setIndex(i)}
          onClick={run}
          className={`flex h-8 w-full items-center gap-2 rounded-md px-2 text-left text-[13px] ${
            i === active ? "bg-base-content/10" : ""
          }`}
        >
          {content}
        </button>
      </li>
    );
  };

  return (
    <div onKeyDown={onKeyDown} className="flex min-h-0 flex-col text-[13px]">
      <label className="flex h-8 shrink-0 items-center gap-2 px-2">
        <Search size={14} className="shrink-0 text-text-3" />
        <input
          autoFocus
          spellCheck={false}
          aria-label="Find or create a label"
          placeholder={labels.length ? "Find or create a label" : "Name your first label"}
          className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-text-3"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setIndex(0);
          }}
        />
      </label>
      <ul
        ref={list}
        role="menu"
        aria-label={messages.length > 1 ? `Labels for ${plural(messages.length, "conversation")}` : "Labels"}
        className="mt-1 max-h-64 min-h-0 overflow-y-auto border-t border-hairline pt-1"
      >
        {items.slice(0, -1).map((_, i) => row(i))}
        {why && <li className="px-2 py-1.5 text-xs leading-[18px] text-text-2">{why}</li>}
        {items.length === 1 && !why && (
          <li className="px-2 py-1.5 text-xs leading-[18px] text-text-2">
            Type a name, like “PO” or “Family”, to make a label.
          </li>
        )}
      </ul>
      <ul role="menu" aria-label="More" className="mt-1 shrink-0 border-t border-hairline pt-1">
        {row(items.length - 1)}
      </ul>
    </div>
  );
}

/** A label's color. */
export function Dot({ color }: { color: string }) {
  return (
    <span
      className="size-2.5 shrink-0 rounded-full ring-1 ring-inset ring-base-content/15"
      style={{ backgroundColor: color }}
    />
  );
}

/** The picker in the middle of the window, for the shortcut, the Command Center and a selection. */
export function LabelPickerDialog({ title, ...picker }: LabelPickerProps & { title: string }) {
  return (
    <div className="fixed inset-0 z-[2900] bg-black/20" onMouseDown={picker.onClose}>
      <div
        role="dialog"
        aria-modal
        aria-label={title}
        onMouseDown={(e) => e.stopPropagation()}
        className="absolute left-1/2 top-[14%] w-80 max-w-[calc(100vw-32px)] -translate-x-1/2 rounded-xl border border-hairline bg-popover p-2 text-base-content shadow-popup"
      >
        <h2 className="truncate px-2 pb-1 pt-0.5 text-xs text-text-2">{title}</h2>
        <LabelPicker {...picker} />
      </div>
    </div>
  );
}
