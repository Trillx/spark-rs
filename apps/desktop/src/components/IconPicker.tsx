import { Check, X } from "lucide-react";
import { useEffect, useRef, useState, type CompositionEvent, type KeyboardEvent, type ReactNode } from "react";
import { EMOJI_CHOICES, emojiValue, firstEmoji, iconValue, searchIcons, type ListLook } from "../lib/listIcons";
import { usePopupAt, type PopupPoint } from "../lib/popupAt";
import { FOLDER_COLORS } from "../lib/sidebar";
import ListIcon, { EMOJI_FONT } from "./ListIcon";

/** Icons and emoji per row. */
const COLUMNS = 8;

/**
 * "Icon…" in a sidebar list's menu: an icon or an emoji, and its color. Each choice shows in the sidebar
 * at once, and it stays open so an icon can be picked and then colored.
 */
export default function IconPicker({
  at,
  name,
  look,
  icon,
  color,
  onIcon,
  onColor,
  onClose,
}: {
  at: PopupPoint;
  /** The list's. */
  name: string;
  look: ListLook;
  /** The chosen icon and color as saved, if any. */
  icon: string | undefined;
  color: string | undefined;
  onIcon: (icon: string | undefined) => void;
  onColor: (color: string | undefined) => void;
  onClose: () => void;
}) {
  const [ref, position, dismiss] = usePopupAt<HTMLDivElement>(at, onClose);
  const search = useRef<HTMLInputElement>(null);
  const emojiField = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [typed, setTyped] = useState("");
  const icons = searchIcons(query);
  useEffect(() => search.current?.focus(), []);

  /** An emoji is taken as soon as it's there, and the field is ready for another. */
  function takeEmoji(text: string) {
    const found = firstEmoji(text);
    setTyped(found ? "" : text);
    if (found) onIcon(emojiValue(found));
  }

  function onSearchKey(e: KeyboardEvent) {
    if (e.key === "Enter" && query.trim()) {
      e.preventDefault();
      if (icons[0]) onIcon(iconValue(icons[0].id));
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      ref.current?.querySelector<HTMLElement>("[data-choices] button[tabindex='0']")?.focus();
    }
  }

  return (
    <div
      ref={ref}
      role="dialog"
      aria-label={`Icon for ${name}`}
      className="fixed z-[2020] max-h-[calc(100vh-16px)] w-[308px] overflow-y-auto rounded-2xl border border-hairline bg-popover p-3 text-[13px] text-base-content shadow-popup"
      style={position}
    >
      <div className="flex items-center gap-2">
        <span className="grid size-6 shrink-0 place-items-center">
          <ListIcon look={look} />
        </span>
        <h2 className="min-w-0 flex-1 truncate font-medium">{name}</h2>
        <button
          aria-label="Close"
          className="grid size-6 place-items-center rounded-full text-text-2 hover:bg-base-content/10 hover:text-base-content"
          onClick={dismiss}
        >
          <X size={14} />
        </button>
      </div>

      <input
        ref={search}
        type="text"
        className="input input-sm mt-2 w-full"
        placeholder="Search icons"
        aria-label="Search icons"
        spellCheck={false}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={onSearchKey}
      />
      {/* A set height, so searching doesn't move what's below. Half a row shows there's more to scroll to. */}
      <div className="mt-2 h-[144px] overflow-y-auto">
        {icons.length > 0 ? (
          <Choices
            label="Icons"
            chosen={icons.findIndex((c) => iconValue(c.id) === icon)}
            onLeaveTop={() => search.current?.focus()}
          >
            {icons.map(({ id, name, Icon }) => ({
              key: id,
              name,
              content: <Icon size={18} style={look.color ? { color: look.color } : undefined} />,
              pick: () => onIcon(iconValue(id)),
            }))}
          </Choices>
        ) : (
          <p className="py-2 text-text-2">No icons found</p>
        )}
      </div>

      <label className="mt-3 flex items-center gap-2">
        <span className="shrink-0 text-xs text-text-2">Emoji</span>
        <input
          ref={emojiField}
          type="text"
          className="input input-sm min-w-0 flex-1"
          placeholder="Type or paste any emoji"
          spellCheck={false}
          autoComplete="off"
          value={typed}
          // While an input method is composing, the text isn't final.
          onChange={(e) => ((e.nativeEvent as InputEvent).isComposing ? setTyped(e.target.value) : takeEmoji(e.target.value))}
          onCompositionEnd={(e: CompositionEvent<HTMLInputElement>) => takeEmoji(e.currentTarget.value)}
        />
      </label>
      {typed.trim() && <p className="mt-1 text-xs text-error">That isn't an emoji.</p>}
      <div className="mt-1.5">
        <Choices
          label="Suggested emoji"
          chosen={EMOJI_CHOICES.findIndex((c) => emojiValue(c.emoji) === icon)}
          onLeaveTop={() => emojiField.current?.focus()}
        >
          {EMOJI_CHOICES.map((c) => ({
            key: c.emoji,
            name: c.name,
            content: (
              <span className="text-[17px] leading-none" style={{ fontFamily: EMOJI_FONT }}>
                {c.emoji}
              </span>
            ),
            pick: () => onIcon(emojiValue(c.emoji)),
          }))}
        </Choices>
      </div>

      <h3 className="mt-3 text-xs text-text-2">Color</h3>
      <div role="group" aria-label="Color" className="mt-1.5 flex justify-between">
        {[undefined, ...FOLDER_COLORS].map((c) => (
          <button
            key={c ?? "none"}
            aria-pressed={color === c}
            aria-label={c ? `Color ${c}` : "No color"}
            data-tip={c ? undefined : "No color"}
            className="grid size-6 place-items-center rounded-full border border-hairline"
            style={{ backgroundColor: c }}
            onClick={() => onColor(c)}
          >
            {color === c && <Check size={13} className={c ? "text-white" : ""} />}
          </button>
        ))}
      </div>
      {look.emoji && <p className="mt-1.5 text-xs text-text-2">Emoji keep their own colors.</p>}

      <button className="btn btn-ghost btn-sm mt-3 w-full" disabled={!icon} onClick={() => onIcon(undefined)}>
        Remove icon
      </button>
    </div>
  );
}

interface Choice {
  key: string;
  name: string;
  content: ReactNode;
  pick: () => void;
}

/** A grid of choices: Tab goes to one of them, the arrow keys to the rest. */
function Choices({
  label,
  chosen,
  onLeaveTop,
  children,
}: {
  label: string;
  /** Index of the current one, or -1. */
  chosen: number;
  /** Up from the first row. */
  onLeaveTop: () => void;
  children: Choice[];
}) {
  const [focused, setFocused] = useState<number | null>(null);
  const stop = Math.min(focused ?? Math.max(chosen, 0), children.length - 1);

  function onKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    const buttons = [...e.currentTarget.querySelectorAll<HTMLElement>("button")];
    const from = buttons.indexOf(document.activeElement as HTMLElement);
    const steps: Record<string, number> = {
      ArrowRight: from + 1,
      ArrowLeft: from - 1,
      ArrowDown: from + COLUMNS,
      ArrowUp: from - COLUMNS,
      Home: 0,
      End: buttons.length - 1,
    };
    const to = steps[e.key];
    if (from < 0 || to === undefined) return;
    e.preventDefault();
    if (e.key === "ArrowUp" && to < 0) onLeaveTop();
    // Down from above a short last row goes to its end.
    else if (e.key === "ArrowDown" && to >= buttons.length) buttons.at(-1)?.focus();
    else buttons[to]?.focus();
  }

  return (
    <div data-choices role="group" aria-label={label} className="grid grid-cols-8" onKeyDown={onKeyDown}>
      {children.map((c, i) => (
        <button
          key={c.key}
          tabIndex={i === stop ? 0 : -1}
          aria-label={c.name}
          aria-pressed={i === chosen}
          data-tip={c.name}
          className={`grid h-8 place-items-center rounded-lg outline-none hover:bg-base-content/10 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary ${
            i === chosen ? "bg-primary/20" : ""
          }`}
          onFocus={() => setFocused(i)}
          onClick={c.pick}
        >
          {c.content}
        </button>
      ))}
    </div>
  );
}
