import { Info } from "lucide-react";
import { useId } from "react";
import type { HintText } from "../lib/settingsHints";
import { tipAttrs } from "../lib/tooltip";

/**
 * A small info icon that explains what's next to it, with an example: on
 * hover, on focus, and on a click or a tap. A screen reader gets the same text
 * as the button's description.
 */
export default function Hint({
  text,
  example,
  title,
  about,
}: HintText & {
  /** A heading in the tip, where nothing next to the icon says what it's about. */
  title?: string;
  /** What it explains, for screen readers: "About Undo Send". */
  about?: string;
}) {
  const id = useId();
  const subject = about ?? title;
  return (
    <>
      <button
        type="button"
        aria-label={subject ? `About ${subject}` : "What this does"}
        aria-describedby={id}
        {...tipAttrs({ ...(title ? { label: title, detail: text } : { label: text }), example, click: true })}
        className="inline-grid size-5 shrink-0 place-items-center rounded-full align-top text-text-3 hover:text-base-content"
      >
        <Info size={13} />
      </button>
      <span id={id} hidden>
        {text} Example: {example}
      </span>
    </>
  );
}
