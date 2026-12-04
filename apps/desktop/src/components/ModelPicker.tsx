import { Check, ChevronDown } from "lucide-react";
import { useDismissable } from "./Dropdown";
import { INPUT } from "./Settings";

/**
 * A field for any model id, with a menu of every model we know of. Not a
 * <datalist>: WebView2 lists only the entries matching what's typed, so a
 * field already holding a model offered just that one.
 */
export default function ModelPicker({
  id,
  value,
  options,
  loading,
  placeholder,
  onChange,
  onPick,
  onCommit,
  onOpen,
  className = "w-[220px]",
}: {
  id: string;
  value: string;
  options: string[];
  loading: boolean;
  placeholder: string;
  onChange: (model: string) => void;
  onPick: (model: string) => void;
  /** Typing finished: the field lost focus or got Enter. */
  onCommit?: () => void;
  onOpen: () => void;
  className?: string;
}) {
  const [open, setOpen, ref] = useDismissable();
  const toggle = () => {
    if (!open) onOpen();
    setOpen(!open);
  };
  // Keeps focus in the field, so opening the menu or picking from it doesn't also save what's typed.
  const keepFocus = (e: { preventDefault: () => void }) => e.preventDefault();

  return (
    <div ref={ref} className={`relative ${className}`}>
      <input
        id={id}
        role="combobox"
        aria-expanded={open}
        aria-controls={`${id}-list`}
        aria-autocomplete="none"
        spellCheck={false}
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onBlur={onCommit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            setOpen(false);
            if (onCommit) e.currentTarget.blur();
          } else if (e.key === "ArrowDown" && !open) {
            e.preventDefault();
            toggle();
          }
        }}
        className={`${INPUT} w-full pr-8`}
      />
      <button
        type="button"
        tabIndex={-1}
        aria-label="Show models"
        onMouseDown={keepFocus}
        onClick={toggle}
        className="absolute right-1 top-1 grid size-6 place-items-center rounded-md text-text-2 hover:text-base-content"
      >
        <ChevronDown size={15} />
      </button>
      {open && (
        <ul
          id={`${id}-list`}
          role="listbox"
          aria-label="Models"
          className="absolute right-0 top-full z-[2020] mt-1 max-h-64 w-max min-w-full max-w-80 overflow-y-auto rounded-box border border-hairline bg-popover p-1 text-[13px] text-base-content shadow-popup"
        >
          {options.length === 0 ? (
            <li className="px-2 py-1.5 text-text-2">{loading ? "Loading models…" : "No models listed. Type a model id."}</li>
          ) : (
            options.map((id) => (
              <li key={id} role="option" aria-selected={id === value}>
                <button
                  type="button"
                  onMouseDown={keepFocus}
                  onClick={() => {
                    onPick(id);
                    setOpen(false);
                  }}
                  className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-base-content/10"
                >
                  <Check size={14} className={`shrink-0 ${id === value ? "" : "invisible"}`} />
                  <span className="truncate">{id}</span>
                </button>
              </li>
            ))
          )}
        </ul>
      )}
    </div>
  );
}
