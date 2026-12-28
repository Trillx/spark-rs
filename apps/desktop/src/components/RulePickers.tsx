import { Check, ChevronDown, Folder, LoaderCircle, Plus, Tag, X } from "lucide-react";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { createFolder } from "../api";
import { createLabel, useLabels } from "../lib/labels";
import { folderPath, isUserFolder } from "../lib/sidebar";
import { LABEL_COLORS, nextColor } from "../lib/userLabels";
import type { AccountId, AccountView, FolderView, Label } from "../types";
import AccountMark from "./AccountMark";
import { INPUT } from "./Settings";

// What the rule builder picks things with: values typed as chips, and a menu
// with a search field for folders, labels and actions.

export const SELECT = "select select-sm h-8 rounded-lg border-hairline bg-base-100 text-[13px]";
const PICK_BUTTON =
  "flex h-8 min-w-0 max-w-full items-center gap-1.5 rounded-lg border border-hairline bg-base-100 px-2.5 text-left text-[13px] hover:bg-row-hover";

// ---- the menu ----

export interface PickItem {
  key: string;
  label: string;
  detail?: string;
  icon?: ReactNode;
  checked?: boolean;
  /** Why it can't be picked now. */
  disabled?: string;
}

export interface PickGroup {
  title?: ReactNode;
  items: PickItem[];
}

const PANEL_WIDTH = 288;
const PANEL_HEIGHT = 340;
const MARGIN = 8;

/**
 * A button that opens a menu to pick from, with a search field when it's
 * long. It's placed on the window rather than in the dialog's scrolling part,
 * which would cut it off.
 */
export function PickMenu({
  label,
  children,
  className = PICK_BUTTON,
  groups,
  onPick,
  empty,
  search,
  stay = false,
  create,
}: {
  /** Says what's picked, for screen readers. */
  label: string;
  /** The button's content. */
  children: ReactNode;
  className?: string;
  groups: PickGroup[];
  onPick: (key: string) => void;
  /** Shown when there's nothing to pick at all. */
  empty?: string;
  /** The search field's placeholder; left out, there's none. */
  search?: string;
  /** Stays open after a pick, to pick several. */
  stay?: boolean;
  /** A last line that makes a new one, in place of the list. `typed`: what was searched for. */
  create?: { label: string; form: (close: () => void, typed: string) => ReactNode };
}) {
  const [open, setOpen] = useState(false);
  const [creating, setCreating] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [place, setPlace] = useState<CSSProperties | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const id = useId();

  const q = query.trim().toLowerCase();
  const shown = groups
    .map((g) => ({ ...g, items: q ? g.items.filter((i) => i.label.toLowerCase().includes(q)) : g.items }))
    .filter((g) => g.items.length);
  const items = shown.flatMap((g) => g.items);

  function close(refocus = true) {
    setOpen(false);
    if (refocus) button.current?.focus();
  }

  function toggle() {
    if (open) return close();
    setCreating(false);
    setQuery("");
    setActive(Math.max(0, groups.flatMap((g) => g.items).findIndex((i) => !i.disabled)));
    setOpen(true);
  }

  // Under the button, or above it where there's more room.
  useLayoutEffect(() => {
    if (!open) return setPlace(null);
    function measure() {
      const r = button.current?.getBoundingClientRect();
      if (!r) return;
      const below = window.innerHeight - r.bottom - MARGIN - 4;
      const above = r.top - MARGIN - 4;
      const up = below < Math.min(PANEL_HEIGHT, 260) && above > below;
      setPlace({
        left: Math.max(MARGIN, Math.min(r.left, window.innerWidth - PANEL_WIDTH - MARGIN)),
        width: Math.min(PANEL_WIDTH, window.innerWidth - 2 * MARGIN),
        maxHeight: Math.min(PANEL_HEIGHT, up ? above : below),
        ...(up ? { bottom: window.innerHeight - r.top + 4 } : { top: r.bottom + 4 }),
      });
    }
    measure();
    window.addEventListener("resize", measure);
    window.addEventListener("scroll", measure, true);
    return () => {
      window.removeEventListener("resize", measure);
      window.removeEventListener("scroll", measure, true);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onPointer = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    // Capture phase, so Esc closes the menu and not the dialog behind it.
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      close();
    };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onPointer);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const placed = place !== null;
  // Without a search field the list itself takes the keys.
  useEffect(() => {
    if (open && placed && !creating && !search) list.current?.focus();
  }, [open, placed, creating]);

  useEffect(() => {
    if (open) list.current?.querySelector("[data-active]")?.scrollIntoView({ block: "nearest" });
  }, [open, active]);

  function pick(item: PickItem) {
    if (item.disabled) return;
    onPick(item.key);
    if (!stay) close();
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const by = e.key === "ArrowDown" ? 1 : -1;
      if (items.length) setActive((i) => (i + by + items.length) % items.length);
    } else if (e.key === "Enter" || (e.key === " " && !search)) {
      e.preventDefault();
      if (items[active]) pick(items[active]);
      else if (create) setCreating(true);
    } else if (e.key === "Tab") {
      // On to what's after the button, not past the whole dialog; the menu's New line can be reached first.
      if (!create || e.shiftKey) setOpen(false);
    }
  }

  return (
    <div ref={box} className="relative min-w-0 max-w-full">
      <button
        ref={button}
        type="button"
        aria-label={label}
        aria-haspopup={creating ? "dialog" : "listbox"}
        aria-expanded={open}
        className={className}
        onClick={toggle}
      >
        {children}
      </button>
      {open && place && (
        <div
          data-rule-menu
          style={place}
          className="fixed z-[2020] flex flex-col overflow-hidden rounded-xl border border-hairline bg-popover text-[13px] text-base-content shadow-popup"
        >
          {creating && create ? (
            <div className="overflow-y-auto p-3">{create.form(() => close(), query.trim())}</div>
          ) : (
            <>
              {search && (
                <input
                  autoFocus
                  role="combobox"
                  aria-expanded
                  aria-controls={id}
                  aria-activedescendant={items[active] ? `${id}-${active}` : undefined}
                  aria-label={search}
                  placeholder={search}
                  spellCheck={false}
                  value={query}
                  onChange={(e) => {
                    setQuery(e.target.value);
                    setActive(0);
                  }}
                  onKeyDown={onKeyDown}
                  className="h-9 shrink-0 border-b border-hairline bg-transparent px-3 outline-none placeholder:text-text-3"
                />
              )}
              <div
                ref={list}
                id={id}
                role="listbox"
                aria-label={label}
                aria-multiselectable={stay || undefined}
                aria-activedescendant={!search && items[active] ? `${id}-${active}` : undefined}
                tabIndex={search ? -1 : 0}
                onKeyDown={search ? undefined : onKeyDown}
                className="min-h-0 flex-1 overflow-y-auto p-1 outline-none"
              >
                {!items.length && (
                  <p className="px-2 py-2 text-xs leading-[18px] text-text-2">{q ? `Nothing called “${query.trim()}”.` : empty}</p>
                )}
                {shown.map((group, g) => {
                  const first = shown.slice(0, g).reduce((n, x) => n + x.items.length, 0);
                  return (
                    <div key={g} role="group">
                      {group.title && (
                        <div className="flex items-center gap-1.5 px-2 pb-1 pt-2 text-xs font-medium text-text-2">{group.title}</div>
                      )}
                      {group.items.map((item, i) => (
                        <Option
                          key={item.key}
                          id={`${id}-${first + i}`}
                          item={item}
                          active={first + i === active}
                          onHover={() => setActive(first + i)}
                          onPick={() => pick(item)}
                        />
                      ))}
                    </div>
                  );
                })}
              </div>
              {create && (
                <button
                  type="button"
                  className="flex h-9 shrink-0 items-center gap-2 border-t border-hairline px-3 text-left font-medium text-primary hover:bg-row-hover"
                  onClick={() => setCreating(true)}
                >
                  <Plus size={14} />
                  {create.label}
                </button>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}

function Option({
  id,
  item,
  active,
  onHover,
  onPick,
}: {
  id: string;
  item: PickItem;
  active: boolean;
  onHover: () => void;
  onPick: () => void;
}) {
  return (
    <div
      id={id}
      role="option"
      aria-selected={!!item.checked}
      aria-disabled={!!item.disabled}
      data-active={active || undefined}
      // Keeps the search field's focus.
      onMouseDown={(e) => e.preventDefault()}
      onMouseMove={active ? undefined : onHover}
      onClick={onPick}
      className={`flex cursor-default items-center gap-2 rounded-md px-2 py-1.5 leading-[18px] ${
        active ? "bg-base-content/5" : ""
      }`}
    >
      {item.icon && <span className={`grid w-4 shrink-0 place-items-center ${item.disabled ? "opacity-40" : ""}`}>{item.icon}</span>}
      <span className="min-w-0 flex-1">
        <span className={`block truncate ${item.disabled ? "opacity-40" : ""}`}>{item.label}</span>
        {(item.disabled ?? item.detail) && (
          <span className="block text-xs leading-4 text-text-2">{item.disabled ?? item.detail}</span>
        )}
      </span>
      {item.checked && <Check size={14} className="shrink-0 text-primary" />}
    </div>
  );
}

// ---- making a folder or a label on the way ----

/** The small form in a menu's place: a name, and whatever else it takes. */
function MakeForm({
  title,
  initial,
  placeholder,
  confirm,
  onMake,
  onCancel,
  children,
}: {
  title: string;
  initial: string;
  placeholder: string;
  confirm: string;
  onMake: (name: string) => Promise<void>;
  onCancel: () => void;
  children?: ReactNode;
}) {
  const [name, setName] = useState(initial);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!name.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      await onMake(name.trim());
    } catch (reason) {
      setError(String(reason));
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} className="space-y-2.5">
      <h4 className="font-semibold">{title}</h4>
      <input
        autoFocus
        aria-label="Name"
        placeholder={placeholder}
        spellCheck={false}
        value={name}
        onChange={(e) => setName(e.target.value)}
        className={`${INPUT} w-full`}
      />
      {children}
      {error && <p className="text-xs leading-[18px] text-error">{error}</p>}
      <div className="flex justify-end gap-2">
        <button type="button" className="btn btn-ghost btn-sm" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className="btn btn-primary btn-sm" disabled={busy || !name.trim()}>
          {busy && <LoaderCircle size={14} className="animate-spin" />}
          {confirm}
        </button>
      </div>
    </form>
  );
}

function NewFolderForm({
  accounts,
  folders,
  typed,
  onMade,
  onClose,
}: {
  accounts: AccountView[];
  folders: FolderView[];
  typed: string;
  onMade: (folder: FolderView) => void;
  onClose: () => void;
}) {
  const [account, setAccount] = useState<AccountId>(accounts[0].id);
  const [parent, setParent] = useState<number | undefined>();
  const inside = byPath(folders.filter((f) => f.account === account && isUserFolder(f)), folders);
  return (
    <MakeForm
      title="New folder"
      initial={typed}
      placeholder="Folder name"
      confirm="Create"
      onCancel={onClose}
      onMake={async (name) => {
        onMade(await createFolder(account, parent, name));
        onClose();
      }}
    >
      {accounts.length > 1 && (
        <select
          aria-label="Account"
          value={account}
          onChange={(e) => {
            setAccount(Number(e.target.value));
            setParent(undefined);
          }}
          className={`${SELECT} w-full`}
        >
          {accounts.map((a) => (
            <option key={a.id} value={a.id}>
              In {a.label}
            </option>
          ))}
        </select>
      )}
      {inside.length > 0 && (
        <select
          aria-label="Inside"
          value={parent ?? ""}
          onChange={(e) => setParent(e.target.value ? Number(e.target.value) : undefined)}
          className={`${SELECT} w-full`}
        >
          <option value="">Not inside another folder</option>
          {inside.map(({ folder, path }) => (
            <option key={folder.id} value={folder.id}>
              Inside {path}
            </option>
          ))}
        </select>
      )}
    </MakeForm>
  );
}

function NewLabelForm({ typed, onMade, onClose }: { typed: string; onMade: (label: Label) => void; onClose: () => void }) {
  const labels = useLabels();
  const [color, setColor] = useState(() => nextColor(labels));
  return (
    <MakeForm
      title="New label"
      initial={typed}
      placeholder="Label name"
      confirm="Create"
      onCancel={onClose}
      onMake={async (name) => {
        onMade(await createLabel({ name, color }));
        onClose();
      }}
    >
      <div role="radiogroup" aria-label="Color" className="flex gap-1.5">
        {LABEL_COLORS.map((c, i) => (
          <button
            key={c}
            type="button"
            role="radio"
            aria-checked={c === color}
            aria-label={`Color ${i + 1}`}
            className={`size-5 rounded-full ${c === color ? "ring-2 ring-primary ring-offset-2 ring-offset-popover" : ""}`}
            style={{ backgroundColor: c }}
            onClick={() => setColor(c)}
          />
        ))}
      </div>
    </MakeForm>
  );
}

// ---- folders and labels ----

const byPath = (own: FolderView[], all: FolderView[]) =>
  own.map((folder) => ({ folder, path: folderPath(folder, all) })).sort((a, b) => a.path.localeCompare(b.path));

/** The folder a rule moves mail to, from `accounts`' folders by their paths. */
export function FolderPick({
  value,
  accounts,
  all,
  folders,
  onPick,
  onMade,
}: {
  value: number | null;
  /** Whose folders to offer. */
  accounts: AccountView[];
  /** Every account, to name the picked folder's. */
  all: AccountView[];
  folders: FolderView[] | null;
  onPick: (folder: number) => void;
  onMade: (folder: FolderView) => void;
}) {
  const picked = folders?.find((f) => f.id === value);
  const account = all.find((a) => a.id === picked?.account);
  return (
    <PickMenu
      label={picked ? `Folder: ${folderPath(picked, folders!)}` : "Pick a folder"}
      search="Find a folder"
      empty={folders ? "No folders here yet." : "Loading your folders…"}
      groups={accounts.map((a) => ({
        title: (
          <>
            <AccountMark color={a.color} />
            {a.label}
          </>
        ),
        items: byPath((folders ?? []).filter((f) => f.account === a.id && isUserFolder(f)), folders ?? []).map(
          ({ folder, path }) => ({
            key: String(folder.id),
            label: path,
            icon: <Folder size={14} className="text-text-2" />,
            checked: folder.id === value,
            disabled: folder.selectable ? undefined : "It only holds other folders",
          }),
        ),
      }))}
      onPick={(key) => onPick(Number(key))}
      create={
        accounts.length
          ? {
              label: "New Folder…",
              form: (close, typed) => (
                <NewFolderForm
                  accounts={accounts}
                  folders={folders ?? []}
                  typed={typed}
                  onClose={close}
                  onMade={(made) => {
                    onMade(made);
                    onPick(made.id);
                  }}
                />
              ),
            }
          : undefined
      }
    >
      <Folder size={14} className="shrink-0 text-text-2" />
      <span className={`truncate ${picked ? "" : "text-text-2"}`}>
        {picked ? folderPath(picked, folders!) : value !== null && folders ? "Deleted folder" : "Pick a folder"}
      </span>
      {picked && account && all.length > 1 && <span className="shrink-0 text-xs text-text-2">{account.label}</span>}
      <ChevronDown size={14} className="shrink-0 text-text-3" />
    </PickMenu>
  );
}

const labelItem = (l: Label, key: string, checked: boolean): PickItem => ({
  key,
  label: l.name,
  icon: <Tag size={14} style={{ color: l.color }} />,
  checked,
});

/** The label a rule adds, from the user's own. */
export function LabelPick({
  value,
  labels,
  onPick,
  onMade,
}: {
  value: number | null;
  labels: Label[] | null;
  onPick: (label: number) => void;
  onMade: (label: Label) => void;
}) {
  const picked = labels?.find((l) => l.id === value);
  return (
    <PickMenu
      label={picked ? `Label: ${picked.name}` : "Pick a label"}
      search="Find a label"
      empty={labels ? "You haven't made any labels yet." : "Loading your labels…"}
      groups={[{ items: (labels ?? []).map((l) => labelItem(l, String(l.id), l.id === value)) }]}
      onPick={(key) => onPick(Number(key))}
      create={{
        label: "New Label…",
        form: (close, typed) => (
          <NewLabelForm
            typed={typed}
            onClose={close}
            onMade={(made) => {
              onMade(made);
              onPick(made.id);
            }}
          />
        ),
      }}
    >
      <Tag size={14} className="shrink-0 text-text-2" style={picked && { color: picked.color }} />
      <span className={`truncate ${picked ? "" : "text-text-2"}`}>
        {picked?.name ?? (value !== null && labels ? "Deleted label" : "Pick a label")}
      </span>
      <ChevronDown size={14} className="shrink-0 text-text-3" />
    </PickMenu>
  );
}

/** Values picked for a condition, as chips, with a menu to pick more. */
export function PickedValues({
  label,
  values,
  groups,
  nameOf,
  onChange,
}: {
  label: string;
  values: string[];
  groups: PickGroup[];
  nameOf: (value: string) => string;
  onChange: (values: string[]) => void;
}) {
  return (
    <div className="flex min-h-8 min-w-0 flex-wrap items-center gap-1">
      {values.map((v, i) => (
        <Chip key={v} or={i > 0} text={nameOf(v)} onRemove={() => onChange(values.filter((x) => x !== v))} />
      ))}
      <PickMenu
        label={label}
        stay
        search={groups.flatMap((g) => g.items).length > 8 ? "Find one" : undefined}
        groups={groups}
        onPick={(key) => onChange(values.includes(key) ? values.filter((v) => v !== key) : [...values, key])}
        className={values.length ? "flex h-6 items-center gap-1 rounded-md px-1.5 text-xs text-primary hover:bg-base-content/5" : PICK_BUTTON}
      >
        {values.length ? (
          <>
            <Plus size={12} /> or…
          </>
        ) : (
          <>
            <span className="text-text-2">{label}</span>
            <ChevronDown size={14} className="text-text-3" />
          </>
        )}
      </PickMenu>
    </div>
  );
}

// ---- typed values ----

function Chip({ or, text, onRemove }: { or: boolean; text: string; onRemove: () => void }) {
  return (
    <span className="flex min-w-0 max-w-full items-center gap-1">
      {or && <span className="text-xs text-text-3">or</span>}
      <span className="flex h-6 min-w-0 items-center gap-1 rounded-md bg-primary/10 pl-2 pr-1 text-[13px]">
        <span className="truncate">{text}</span>
        <button
          type="button"
          aria-label={`Remove ${text}`}
          className="grid size-4 shrink-0 place-items-center rounded text-text-2 hover:bg-base-content/10 hover:text-base-content"
          onClick={onRemove}
        >
          <X size={11} />
        </button>
      </span>
    </span>
  );
}

/**
 * Words to look for, as chips: Enter adds the one being typed. That one is in
 * `values` already, last, so the preview and Save go by it without an Enter.
 */
export function TypedValues({
  label,
  placeholder,
  values,
  commas,
  autoFocus,
  onChange,
}: {
  label: string;
  placeholder: string;
  values: string[];
  /** A comma ends a value, for addresses and names. In a subject it can be part of one. */
  commas: boolean;
  autoFocus?: boolean;
  onChange: (values: string[]) => void;
}) {
  /** The last of `values` is still being typed. */
  const [typing, setTyping] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const chips = typing ? values.slice(0, -1) : values;
  const text = typing ? (values[values.length - 1] ?? "") : "";

  function type(next: string) {
    const parts = next.split(commas ? /[,;\n]/ : /\n/);
    const last = parts.pop() ?? "";
    const done = parts.map((p) => p.trim()).filter((p) => p && !has(chips, p));
    setTyping(last !== "");
    onChange(last === "" ? [...chips, ...done] : [...chips, ...done, last]);
  }

  /** What's typed becomes a chip, or goes if there's one like it. */
  function settle() {
    if (!typing) return;
    const value = text.trim();
    setTyping(false);
    onChange(value && !has(chips, value) ? [...chips, value] : chips);
  }

  return (
    <div
      className="flex min-h-8 min-w-0 cursor-text flex-wrap items-center gap-1 rounded-lg border border-hairline bg-base-100 px-1 py-[3px] focus-within:outline-2 focus-within:outline-primary"
      onMouseDown={(e) => {
        if (e.target !== e.currentTarget) return;
        e.preventDefault();
        input.current?.focus();
      }}
    >
      {chips.map((v, i) => (
        <Chip
          key={`${v}-${i}`}
          or={i > 0}
          text={v}
          onRemove={() => {
            onChange(values.filter((_, j) => j !== i));
            input.current?.focus();
          }}
        />
      ))}
      <input
        ref={input}
        autoFocus={autoFocus}
        aria-label={label}
        placeholder={chips.length ? "or…" : placeholder}
        spellCheck={false}
        value={text}
        onChange={(e) => type(e.target.value)}
        // An input drops the line breaks of what's pasted: a pasted list becomes chips.
        onPaste={(e) => {
          const pasted = e.clipboardData.getData("text");
          if (!/\n/.test(pasted.trim())) return;
          e.preventDefault();
          type(`${text}${pasted.replace(/\r/g, "")}\n`);
        }}
        onBlur={settle}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            settle();
          } else if (e.key === "Backspace" && !text && chips.length) {
            onChange(chips.slice(0, -1));
          }
        }}
        className="h-6 min-w-[72px] flex-1 bg-transparent px-1.5 text-[13px] outline-none placeholder:text-text-3"
      />
    </div>
  );
}

const has = (list: string[], value: string) => list.some((v) => v.trim().toLowerCase() === value.toLowerCase());
