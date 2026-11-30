import {
  ArrowUp,
  Briefcase,
  CalendarPlus,
  Expand,
  Heart,
  Pilcrow,
  RefreshCw,
  Scale,
  Shrink,
  Smile,
  SpellCheck,
  ThumbsDown,
  ThumbsUp,
  UserPlus,
  type LucideIcon,
} from "lucide-react";
import { useRef, useState, type RefObject } from "react";
import { QUICK_REPLIES, type QuickReply, type Rewrite } from "../ai";
import { tipAttrs } from "../lib/tooltip";
import AiMark from "./AiMark";
import { MenuItem, Popover } from "./Dropdown";

/** A change to text that's there: one of the menu's, or put in the user's own words. */
export type AiEdit = { type: "rewrite"; how: Rewrite } | { type: "refine"; instructions: string };

/**
 * What the composer's +AI asks for. Edits apply to `range` of the body:
 * the selected text, or all of it.
 */
export type AiRequest =
  | { type: "write"; instructions: string }
  | { type: "quickReply"; reply: QuickReply }
  | (AiEdit & { range: [number, number] });

const EDITS: { key: Rewrite; label: string; Icon: LucideIcon }[] = [
  { key: "rephrase", label: "Rephrase", Icon: RefreshCw },
  { key: "shorten", label: "Shorten", Icon: Shrink },
  { key: "expand", label: "Expand", Icon: Expand },
  { key: "proofread", label: "Proofread", Icon: SpellCheck },
  { key: "paragraphs", label: "Break into paragraphs", Icon: Pilcrow },
];

const TONES: { key: Rewrite; label: string; Icon: LucideIcon }[] = [
  { key: "friendly", label: "Friendly tone", Icon: Smile },
  { key: "formal", label: "Formal tone", Icon: Briefcase },
  { key: "neutral", label: "Neutral tone", Icon: Scale },
];

const CHIP_ICONS: Record<QuickReply, LucideIcon> = { interested: ThumbsUp, notInterested: ThumbsDown, thanks: Heart };

/** Spark's starters: they begin the request for you to finish. */
const STARTERS = [
  { label: "Invite to a meeting…", prompt: "Invite to a meeting ", Icon: CalendarPlus },
  { label: "Make an intro to…", prompt: "Make an intro to ", Icon: UserPlus },
];

/**
 * The composer's +AI button. With an empty body it writes the draft from a
 * request (or a quick reply); with text, it rewrites the selection or, with
 * none, all of it.
 */
export default function AiMenu({
  body,
  selected,
  quickReplies,
  disabled,
  onRun,
}: {
  /** The body's text. */
  body: string;
  /** What's selected in the body, as offsets in its text. */
  selected: () => [number, number] | null;
  /** Offer the quick-reply chips while the body is empty. */
  quickReplies: boolean;
  disabled: boolean;
  onRun: (request: AiRequest) => void;
}) {
  const [prompt, setPrompt] = useState("");
  const [selection, setSelection] = useState<[number, number] | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const blank = !body.trim();
  const range = selection ?? [0, body.length];

  /** Opening notes the selection, which clicking the menu doesn't clear. */
  function toggleMenu(toggle: () => void) {
    setSelection(selected());
    toggle();
  }

  function start(text: string) {
    setPrompt(text);
    window.setTimeout(() => {
      input.current?.focus();
      input.current?.setSelectionRange(text.length, text.length);
    });
  }

  return (
    <Popover
      label={blank ? "Write with AI" : "Edit with AI"}
      direction="up"
      className="w-80"
      trigger={({ toggle, open }) => (
        <button
          className={`flex h-8 items-center rounded-lg px-2 hover:bg-base-content/10 disabled:opacity-40 ${
            open ? "bg-base-content/10" : ""
          }`}
          {...tipAttrs(blank ? "Write with +AI" : "Edit with +AI")}
          aria-label="+AI"
          aria-haspopup="dialog"
          aria-expanded={open}
          disabled={disabled}
          onClick={() => toggleMenu(toggle)}
        >
          <AiMark className="text-sm" />
        </button>
      )}
    >
      {(close) => {
        const run = (request: AiRequest) => {
          close();
          setPrompt("");
          onRun(request);
        };
        return (
          <>
            <div className="mb-2 flex items-center gap-2">
              <span className="text-sm font-semibold">{blank ? "Write with" : "Edit with"}</span>
              <span className="rounded-md bg-base-300 px-1.5 py-1">
                <AiMark className="text-xs" />
              </span>
              {selection && <span className="ml-auto text-xs text-text-2">Selected text</span>}
            </div>
            <PromptForm
              inputRef={input}
              label={blank ? "What to write" : "How to change it"}
              placeholder={
                !blank ? EDIT_PLACEHOLDER : quickReplies ? "What should the reply say?" : "Describe the email you want"
              }
              submitLabel={blank ? "Write" : "Rewrite"}
              value={prompt}
              onChange={setPrompt}
              onSubmit={(instructions) =>
                run(blank ? { type: "write", instructions } : { type: "refine", instructions, range })
              }
            />
            <ul className="menu menu-sm mt-2 w-full gap-0.5 p-0">
              {blank ? (
                <>
                  {quickReplies &&
                    QUICK_REPLIES.map(({ key, label }) => {
                      const Icon = CHIP_ICONS[key];
                      return (
                        <MenuItem
                          key={key}
                          label={label}
                          icon={<Icon size={15} />}
                          onSelect={() => run({ type: "quickReply", reply: key })}
                        />
                      );
                    })}
                  {quickReplies && <li role="none" className="my-0.5 h-px bg-hairline" />}
                  {STARTERS.map(({ label, prompt, Icon }) => (
                    <MenuItem key={label} label={label} icon={<Icon size={15} />} onSelect={() => start(prompt)} />
                  ))}
                </>
              ) : (
                <EditItems onPick={(how) => run({ type: "rewrite", how, range })} />
              )}
            </ul>
          </>
        );
      }}
    </Popover>
  );
}

const EDIT_PLACEHOLDER = "How should AI change it?";

/** The request box: what to write, or how to change the text. */
function PromptForm({
  inputRef,
  label,
  placeholder,
  submitLabel,
  value,
  onChange,
  onSubmit,
}: {
  inputRef?: RefObject<HTMLInputElement | null>;
  label: string;
  placeholder: string;
  submitLabel: string;
  value: string;
  onChange: (value: string) => void;
  /** The request, trimmed; never empty. */
  onSubmit: (instructions: string) => void;
}) {
  return (
    <form
      className="flex items-center gap-1 rounded-xl border border-hairline bg-base-100 py-1 pl-2.5 pr-1 focus-within:border-primary"
      onSubmit={(e) => {
        e.preventDefault();
        const instructions = value.trim();
        if (instructions) onSubmit(instructions);
      }}
    >
      <input
        ref={inputRef}
        autoFocus
        aria-label={label}
        className="min-w-0 flex-1 bg-transparent py-1 outline-none placeholder:text-text-3"
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        // Keeps Ctrl+Enter from sending the email.
        onKeyDown={(e) => e.stopPropagation()}
      />
      <button
        type="submit"
        aria-label={submitLabel}
        disabled={!value.trim()}
        className="grid size-7 shrink-0 place-items-center rounded-lg bg-primary text-primary-content disabled:opacity-40"
      >
        <ArrowUp size={15} />
      </button>
    </form>
  );
}

/** The rewrites and tones, as menu items. */
function EditItems({ onPick }: { onPick: (how: Rewrite) => void }) {
  return (
    <>
      {EDITS.map(({ key, label, Icon }) => (
        <MenuItem key={key} label={label} icon={<Icon size={15} />} onSelect={() => onPick(key)} />
      ))}
      <li role="none" className="my-0.5 h-px bg-hairline" />
      {TONES.map(({ key, label, Icon }) => (
        <MenuItem key={key} label={label} icon={<Icon size={15} />} onSelect={() => onPick(key)} />
      ))}
    </>
  );
}

/**
 * +AI over text selected in the body, from the formatting bar: the same
 * edits as the +AI menu, applied to the selection.
 */
export function AiEditPanel({ onRun }: { onRun: (edit: AiEdit) => void }) {
  const [prompt, setPrompt] = useState("");
  return (
    <div role="dialog" aria-label="Edit with AI" className="w-72 rounded-xl border border-hairline bg-popover p-2 shadow-popup">
      <PromptForm
        label="How to change it"
        placeholder={EDIT_PLACEHOLDER}
        submitLabel="Rewrite"
        value={prompt}
        onChange={setPrompt}
        onSubmit={(instructions) => onRun({ type: "refine", instructions })}
      />
      <ul className="menu menu-sm mt-2 w-full gap-0.5 p-0">
        <EditItems onPick={(how) => onRun({ type: "rewrite", how })} />
      </ul>
    </div>
  );
}
