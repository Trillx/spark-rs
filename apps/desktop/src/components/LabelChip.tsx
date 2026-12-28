import { Tag, X } from "lucide-react";
import type { AutoLabel, Label } from "../types";
import { useLabels } from "../lib/labels";
import { chipShrink, chipStyle, labelsOf, rowLabels } from "../lib/userLabels";
import { AutoLabelChip } from "./AutoLabelChip";

const CHIP = "h-4 rounded-[3px] px-1.5 text-[11px] font-semibold leading-4";

/** One of the user's labels as a small colored chip, for list rows. A long name is cut short. */
function LabelChip({ label }: { label: Label }) {
  return (
    <span className={`max-w-28 truncate ${chipShrink(label.name, 3)} ${CHIP}`} style={chipStyle(label.color)}>
      {label.name}
    </span>
  );
}

/**
 * A list row's labels: its Auto-Label, the first two of the user's (`ids`), and "+1" for the rest.
 * They take at most about half the line, so the subject always shows.
 */
export function RowLabels({ auto, ids }: { auto?: AutoLabel; ids?: number[] }) {
  const { shown, more } = rowLabels(labelsOf(ids, useLabels()));
  if (!auto && !shown.length) return null;
  return (
    <span className="flex min-w-0 max-w-[55%] shrink-0 items-center gap-1">
      {auto && <AutoLabelChip label={auto} />}
      {shown.map((l) => (
        <LabelChip key={l.id} label={l} />
      ))}
      {more.length > 0 && (
        <span
          data-tip={more.map((l) => l.name).join(", ")}
          aria-label={`and ${more.map((l) => l.name).join(", ")}`}
          className={`shrink-0 bg-chip !px-1 text-text-2 ${CHIP}`}
        >
          +{more.length}
        </span>
      )}
    </span>
  );
}

/** A label beside the open conversation's subject, with × to take it off. */
export function LabelPill({ label, onRemove }: { label: Label; onRemove: () => void }) {
  return (
    <span
      className="flex h-[22px] min-w-0 max-w-56 shrink-0 items-center gap-1 rounded-md pl-1.5 pr-1 text-xs font-semibold"
      style={chipStyle(label.color)}
    >
      <Tag size={12} className="shrink-0" />
      <span className="truncate">{label.name}</span>
      <button
        aria-label={`Remove label ${label.name}`}
        data-tip="Remove label"
        className="grid size-4 shrink-0 place-items-center rounded opacity-60 hover:bg-base-content/10 hover:opacity-100 focus-visible:opacity-100"
        onClick={onRemove}
      >
        <X size={11} />
      </button>
    </span>
  );
}
