import { LoaderCircle, WandSparkles } from "lucide-react";
import { useId, useState } from "react";
import Hint from "./Hint";

/** "Describe a rule…": the user's own words, for AI to make a rule from, which they check before it's saved. */
export default function DescribeRule({
  initial = "",
  busy = false,
  onDescribe,
}: {
  initial?: string;
  busy?: boolean;
  onDescribe: (text: string) => void;
}) {
  const [text, setText] = useState(initial);
  /** The page has one behind the builder's. */
  const id = useId();
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (text.trim() && !busy) onDescribe(text.trim());
      }}
    >
      <div className="mb-1.5 flex items-center gap-1 px-1 text-[13px] font-semibold text-text-2">
        <label htmlFor={id}>Describe a rule</label>
        <Hint
          text="Say what you want in your own words. Your AI provider writes the rule, and you check it before it's saved."
          example="Put the weekly reports from Dana in Reports and mark them as read"
        />
      </div>
      <div className="flex items-center gap-2 rounded-xl border border-hairline bg-base-100 py-1 pl-3 pr-1 focus-within:outline-2 focus-within:outline-primary">
        <WandSparkles size={15} className="shrink-0 text-ai-time" />
        <input
          id={id}
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder="Move invoices from acme.com to Finance and mark them as Priority"
          className="h-7 min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-text-3"
        />
        <button type="submit" className="btn btn-sm h-7 rounded-lg" disabled={busy || !text.trim()}>
          {busy && <LoaderCircle size={14} className="animate-spin" />}
          {busy ? "Writing…" : "Write It"}
        </button>
      </div>
    </form>
  );
}
