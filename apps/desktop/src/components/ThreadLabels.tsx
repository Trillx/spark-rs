import { Tag } from "lucide-react";
import type { Label, Message } from "../types";
import { useLabels } from "../lib/labels";
import { hint } from "../lib/shortcuts";
import { tipAttrs } from "../lib/tooltip";
import { labelsOf, rowLabels } from "../lib/userLabels";
import { Popover } from "./Dropdown";
import { LabelPill } from "./LabelChip";
import LabelPicker from "./LabelPicker";

/** What the open conversation asks App to do with the user's labels; `m` stands for its conversation. */
export interface ThreadLabelActions {
  set: (m: Message, label: Label, on: boolean) => void;
  /** Makes a label and puts it on. */
  create: (m: Message, name: string) => Promise<void>;
  manage: () => void;
}

/**
 * The user's labels on the open conversation, as pills beside its subject, and the button that adds
 * more. `compact`, while the header is one line: the first two, and how many more there are.
 */
export default function ThreadLabels({
  message: m,
  compact,
  actions,
}: {
  /** With its conversation's labels (`asThread`). */
  message: Message;
  compact: boolean;
  actions: ThreadLabelActions;
}) {
  const all = labelsOf(m.labels, useLabels());
  const { shown, more } = compact ? rowLabels(all) : { shown: all, more: [] };
  return (
    <>
      {shown.map((l) => (
        <LabelPill key={l.id} label={l} onRemove={() => actions.set(m, l, false)} />
      ))}
      {more.length > 0 && (
        <span data-tip={more.map((l) => l.name).join(", ")} className="shrink-0 text-xs font-medium text-text-2">
          +{more.length}
        </span>
      )}
      <Popover
        label="Labels"
        className="w-60 !p-1.5"
        wrapperClassName="shrink-0"
        trigger={({ toggle, open }) => (
          <button
            {...tipAttrs(hint(all.length ? "Add or remove labels" : "Add label", "label"))}
            aria-label={all.length ? "Add or remove labels" : "Add label"}
            aria-haspopup="dialog"
            aria-expanded={open}
            className={`flex h-[22px] items-center gap-0.5 rounded-md px-1 text-text-2 hover:bg-base-content/10 hover:text-base-content ${
              open ? "bg-base-content/10 text-base-content" : ""
            }`}
            onClick={toggle}
          >
            <Tag size={12} />
            <span className="text-xs leading-none">+</span>
          </button>
        )}
      >
        {(close) => (
          <LabelPicker
            messages={[m]}
            onToggle={(l, on) => actions.set(m, l, on)}
            onCreate={(name) => actions.create(m, name)}
            onManage={actions.manage}
            onClose={close}
          />
        )}
      </Popover>
    </>
  );
}
