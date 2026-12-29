import { Tag, X } from "lucide-react";
import type { AutoLabel, Label } from "../types";
import { useLabels } from "../lib/labels";
import { chipShrink, chipStyle, labelsOf, rowLabels } from "../lib/userLabels";
import { AutoLabelChip } from "./AutoLabelChip";

const CHIP = "h-4 rounded-[3px] px-1.5 text-[11px] font-semibold leading-4";

/** One of the user's labels as a small colored chip, for list rows. A long name is cut short. */
function LabelChip({ label, className = "" }: { label: Label; className?: string }) {
  return (
    <span className={`max-w-28 truncate ${chipShrink(label.name, 3)} ${CHIP} ${className}`} style={chipStyle(label.color)}>
      {label.name}
    </span>
  );
}

/**
 * A list row's labels: its Auto-Label, the first two of the user's (`ids`), and "+1" for the rest.
 * In a narrow list the subject needs the room: only the first label shows, and "+2" for the others.
 * How wide the row is comes from its `@container` (`MessageRow`).
 */
export function RowLabels({ auto, ids }: { auto?: AutoLabel; ids?: number[] }) {
  const all = labelsOf(ids, useLabels());
  const { shown, more } = rowLabels(all);
  if (!auto && !shown.length) return null;
  /** How many of the user's show in a narrow list. */
  const first = auto ? 0 : 1;
  const behind = all.slice(first);
  return (
    <span className="flex min-w-0 max-w-[45%] shrink-0 items-center gap-1 @min-[420px]:max-w-[55%]">
      {auto && <AutoLabelChip label={auto} />}
      {shown.map((l, i) => (
        <LabelChip key={l.id} label={l} className={i < first ? "" : "hidden @min-[420px]:block"} />
      ))}
      <MoreLabels labels={behind} className="@min-[420px]:hidden" />
      <MoreLabels labels={more} className="hidden @min-[420px]:block" />
    </span>
  );
}

/** "+2", which names the labels it stands for when pointed at. */
function MoreLabels({ labels, className }: { labels: Label[]; className: string }) {
  if (!labels.length) return null;
  const names = labels.map((l) => l.name).join(", ");
  return (
    <span data-tip={names} aria-label={`and ${names}`} className={`shrink-0 bg-chip !px-1 text-text-2 ${CHIP} ${className}`}>
      +{labels.length}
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
