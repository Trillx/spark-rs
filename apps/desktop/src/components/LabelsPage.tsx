import { ArrowLeft, Check, ChevronRight, Pipette, Plus } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import { getInboxAutomation, onAutomationProblem } from "../automation";
import type { LabelDraft } from "../labels";
import { useAccounts } from "../lib/accounts";
import { changeLabel, createLabel, removeLabel, useLabels, useLabelsLoaded } from "../lib/labels";
import { LABEL_COLORS, chipStyle, deleteText, nameProblem, nextColor } from "../lib/userLabels";
import type { Label } from "../types";
import { ConfirmDialog } from "./Dialog";
import Hint from "./Hint";
import { AUTO_NAMES, Dot } from "./LabelPicker";
import { Group, INPUT, Row, StatusLine, Switch, type Status } from "./Settings";

/**
 * Settings → Labels: the user's own labels, in the order they were made, and the editor for one: its
 * name, color, what mail it's for, and whether AI puts it on new mail by that.
 */
export default function LabelsPage({ onOpenAi }: { onOpenAi: () => void }) {
  const labels = useLabels();
  const loaded = useLabelsLoaded();
  /** The label being edited, by id; "new" for one being made. */
  const [editing, setEditing] = useState<number | "new" | null>(null);
  const label = labels.find((l) => l.id === editing);
  const problem = useSortProblem();

  if (editing === "new" || label) {
    return (
      <LabelEditor key={editing} label={label ?? null} labels={labels} onOpenAi={onOpenAi} onDone={() => setEditing(null)} />
    );
  }

  return (
    <>
      <div className="mb-6 flex flex-wrap items-center gap-x-4 gap-y-3">
        <p className="min-w-60 flex-1 text-[13px] leading-5 text-text-2">
          Your own labels, like “PO” or “Family”. An email can have as many as you like, beside its Auto-Label. Press L
          on an email to add one, or drag the email onto a label in the sidebar.
        </p>
        <button data-setting="New label" className="btn btn-primary btn-sm gap-1.5" onClick={() => setEditing("new")}>
          <Plus size={14} />
          New label
        </button>
      </div>
      {problem && labels.some((l) => l.ai) && (
        <div className="mb-4 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-xl bg-error/10 px-3 py-2 text-[13px] leading-5 text-error">
          <span className="select-text">AI can't add labels to new mail now. {problem}</span>
          <button className="font-medium text-primary hover:underline" onClick={onOpenAi}>
            Open AI settings
          </button>
        </div>
      )}
      <Group
        title="My labels"
        note="Gmail keeps them as labels and Microsoft 365 as Outlook categories, so they show in your other mail apps too. With other mail servers, they stay in spark-rs."
      >
        {labels.map((l) => (
          <button
            key={l.id}
            className="flex min-h-[52px] w-full items-center gap-3 px-4 py-2.5 text-left first:rounded-t-2xl last:rounded-b-2xl hover:bg-base-content/5"
            onClick={() => setEditing(l.id)}
          >
            <Dot color={l.color} />
            <span className="min-w-0 flex-1">
              <span className="block truncate text-[13px] font-medium leading-5">{l.name}</span>
              {l.description && (
                <span className="block truncate text-xs leading-[18px] text-text-2">{l.description}</span>
              )}
            </span>
            {l.ai && <span className="shrink-0 text-xs text-text-2">Added by AI</span>}
            <ChevronRight size={16} className="shrink-0 text-text-3" />
          </button>
        ))}
        {loaded && labels.length === 0 && (
          <p className="px-4 py-4 text-[13px] text-text-2">No labels yet. Make one for mail you often look for.</p>
        )}
      </Group>
    </>
  );
}

/** Why AI can't look at new mail, if it can't: read again whenever that changes. */
function useSortProblem(): string | undefined {
  const [problem, setProblem] = useState<string>();
  useEffect(() => {
    // Counts reads, so one answered late doesn't replace a newer one.
    let reads = 0;
    const read = () => {
      const mine = ++reads;
      void getInboxAutomation().then(
        (v) => {
          if (mine === reads) setProblem(v.sortProblem);
        },
        () => {},
      );
    };
    read();
    const stop = onAutomationProblem(read);
    return () => {
      reads++;
      stop();
    };
  }, []);
  return problem;
}

function LabelEditor({
  label,
  labels,
  onOpenAi,
  onDone,
}: {
  /** Null for a new one. */
  label: Label | null;
  labels: Label[];
  onOpenAi: () => void;
  onDone: () => void;
}) {
  const accounts = useAccounts();
  const [draft, setDraft] = useState<LabelDraft>(() =>
    label
      ? { name: label.name, color: label.color, description: label.description, ai: label.ai }
      : { name: "", color: nextColor(labels), description: "", ai: false },
  );
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [deleting, setDeleting] = useState(false);
  const described = draft.description.trim() !== "";
  const problem = draft.name.trim() ? nameProblem(draft.name, labels, AUTO_NAMES, label?.id ?? null) : null;
  const busy = status.kind === "busy";
  const change = (part: Partial<LabelDraft>) => setDraft((d) => ({ ...d, ...part }));

  async function save(e: FormEvent) {
    e.preventDefault();
    if (busy || problem || !draft.name.trim()) return;
    setStatus({ kind: "busy", what: "Saving…" });
    const next = {
      ...draft,
      name: draft.name.trim(),
      description: draft.description.trim(),
      // AI goes by the description: without one there's nothing to go by.
      ai: draft.ai && described,
    };
    try {
      if (label) await changeLabel(label, next);
      else await createLabel(next);
      onDone();
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return (
    <>
      {/* The form holds no fields: the name and the save button name it. Around the page, any plain
          button in it, like the switch, would save too. */}
      <form id="label-form" onSubmit={(e) => void save(e)} />
      <div>
        <button type="button" className="btn btn-ghost btn-sm -ml-2 mb-2 gap-1 text-text-2" onClick={onDone}>
          <ArrowLeft size={14} />
          Labels
        </button>
        <h3 className="mb-3 px-1 text-[15px] font-semibold">{label ? "Edit label" : "New label"}</h3>
        <Group>
          <Row label="Name" htmlFor="label-name" description={problem && <span className="text-error">{problem}</span>}>
            <input
              id="label-name"
              form="label-form"
              autoFocus={!label}
              spellCheck={false}
              className={INPUT}
              placeholder="For example: PO"
              value={draft.name}
              onChange={(e) => change({ name: e.target.value })}
            />
          </Row>
          <div className="flex min-h-[52px] flex-wrap items-center gap-x-4 gap-y-2 px-4 py-2.5">
            <span className="flex min-w-0 flex-1 items-center gap-2 text-[13px] font-medium">
              Color
              <span
                className="min-w-0 max-w-40 truncate rounded-[3px] px-1.5 text-[11px] font-semibold leading-4"
                style={chipStyle(draft.color)}
              >
                {draft.name.trim() || "Label"}
              </span>
            </span>
            <ColorChoice color={draft.color} onChange={(color) => change({ color })} />
          </div>
          <div className="px-4 py-3">
            <label htmlFor="label-description" className="flex items-center gap-1.5 text-[13px] font-medium leading-5">
              What mail is it for?
              <Hint
                text="AI reads this to decide which new emails get the label. Say it as you would to a colleague."
                example="For example: Orders and invoices from customers, but not newsletters from suppliers."
              />
            </label>
            <textarea
              id="label-description"
              rows={2}
              className="textarea textarea-sm mt-2 w-full rounded-lg border-hairline bg-base-100 text-[13px] leading-5 focus:outline-primary"
              placeholder="For example: Purchase orders from customers, and questions about them"
              value={draft.description}
              onChange={(e) => change({ description: e.target.value })}
            />
          </div>
          <div className="flex min-h-[52px] items-center gap-4 px-4 py-2.5">
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-1.5 text-[13px] font-medium leading-5">
                <label htmlFor="label-ai">Let AI add it to new mail</label>
                <Hint
                  text="AI adds the label to emails that arrive from now on, when they fit what you wrote. If you take it off an email, it stays off."
                  example="For example: an email with “PO 4417 attached” gets the label PO by itself."
                />
              </div>
              <p className="text-xs leading-[18px] text-text-2">
                {described ? "New emails go to your AI provider to be checked. " : "Say what mail it's for first. "}
                Needs AI set up in{" "}
                <button type="button" className="font-medium text-primary hover:underline" onClick={onOpenAi}>
                  Settings → AI
                </button>
                .
              </p>
            </div>
            <Switch id="label-ai" on={draft.ai && described} disabled={!described} onToggle={() => change({ ai: !draft.ai })} />
          </div>
        </Group>
        <div className="flex items-center gap-2">
          <button
            type="submit"
            form="label-form"
            className="btn btn-primary btn-sm"
            disabled={busy || !draft.name.trim() || problem !== null}
          >
            {label ? "Save" : "Create label"}
          </button>
          {label && (
            <button type="button" className="btn btn-ghost btn-sm text-error" disabled={busy} onClick={() => setDeleting(true)}>
              Delete…
            </button>
          )}
          <StatusLine status={status} />
        </div>
      </div>
      {deleting && label && (
        <ConfirmDialog
          title="Delete this label?"
          message={deleteText(label.name, accounts)}
          confirmLabel="Delete"
          onConfirm={() => removeLabel(label.id)}
          onClose={() => setDeleting(false)}
        />
      )}
    </>
  );
}

/** The palette, and any other color through the system's color picker. */
function ColorChoice({ color, onChange }: { color: string; onChange: (color: string) => void }) {
  const custom = !LABEL_COLORS.includes(color);
  return (
    <div role="radiogroup" aria-label="Color" className="flex flex-wrap items-center gap-1.5">
      {LABEL_COLORS.map((c) => (
        <button
          key={c}
          type="button"
          role="radio"
          aria-checked={c === color}
          aria-label={`Color ${c}`}
          className="grid size-5 place-items-center rounded-full border border-hairline"
          style={{ backgroundColor: c }}
          onClick={() => onChange(c)}
        >
          {c === color && <Check size={12} className="text-white" />}
        </button>
      ))}
      <label
        data-tip="Another color"
        className={`relative grid size-5 cursor-pointer place-items-center rounded-full border ${
          custom ? "border-base-content/40" : "border-hairline text-text-2 hover:text-base-content"
        }`}
        style={custom ? { backgroundColor: color } : undefined}
      >
        {!custom && <Pipette size={11} />}
        <input
          type="color"
          aria-label="Another color"
          className="absolute inset-0 size-full cursor-pointer opacity-0"
          value={color}
          onChange={(e) => onChange(e.target.value)}
        />
      </label>
    </div>
  );
}
