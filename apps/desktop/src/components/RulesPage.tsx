import {
  ArrowDown,
  ArrowUp,
  CalendarCheck,
  CircleAlert,
  Copy,
  Ellipsis,
  FileChartColumn,
  GripVertical,
  ListFilter,
  Newspaper,
  Package,
  Pencil,
  Plus,
  Receipt,
  Reply,
  Star,
  Trash2,
  Undo2,
  Users,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { onAccountsChanged, onFoldersChanged, onMailboxChanged } from "../api";
import {
  deleteRule,
  listRuleRuns,
  listRules,
  onRulesChanged,
  reorderRules,
  setRuleEnabled,
  undoRuleRuns,
  type Rule,
  type RuleRun,
} from "../rules";
import { isDemoMode } from "../lib/accounts";
import { trackDrag } from "../lib/drag";
import { formatFullDate } from "../lib/format";
import { RULE_EXAMPLES, fromExample, type RuleExample } from "../lib/ruleExamples";
import { moved, ruleExtras, ruleSentence, type RuleForm, type RuleNames } from "../lib/rules";
import { useRuleWorld } from "../lib/ruleWorld";
import DescribeRule from "./DescribeRule";
import { ConfirmDialog } from "./Dialog";
import Dropdown, { MenuItem } from "./Dropdown";
import Hint from "./Hint";
import RuleBuilder, { type AppliedRule } from "./RuleBuilder";
import { SELECT } from "./RulePickers";
import { StatusLine, Switch, type Status } from "./Settings";
import UndoToast, { type ToastData } from "./UndoToast";

/** What the builder is open with. */
type Building = { rule?: Rule; initial?: RuleForm; describe?: string };

const TOAST_MS = 10_000;
/** Rows of the activity log shown at first, and added by Show More. */
const LOG_STEP = 25;
/** Mail comes in bursts: the log is read again once one is over. */
const LOG_DELAY = 500;

const EXAMPLE_ICONS: Record<RuleExample["key"], LucideIcon> = {
  receipts: Receipt,
  autoReplies: Reply,
  shipping: Package,
  reports: FileChartColumn,
  newsletters: Newspaper,
  calendar: CalendarCheck,
  vip: Star,
  notToMe: Users,
};

/**
 * Settings → Rules: the user's rules in the order they run, ways to start a
 * new one, and what they've done, with Undo.
 */
export default function RulesPage() {
  const world = useRuleWorld();
  const { accounts, names } = world;
  const [rules, setRules] = useState<Rule[] | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [building, setBuilding] = useState<Building | null>(null);
  const [deleting, setDeleting] = useState<Rule | null>(null);
  const [examples, setExamples] = useState(false);
  /** Goes up when a rule is saved, which empties "Describe a rule". */
  const [described, setDescribed] = useState(0);
  /** Goes up when something here changed what the log shows. */
  const [logged, setLogged] = useState(0);
  const [toast, setToast] = useState<ToastData | null>(null);
  /** For screen readers, where a rule went. */
  const [said, setSaid] = useState("");
  /** Bumped by each load and each change shown before the store answers; a load answered after either is stale. */
  const version = useRef(0);
  /** Changes are saved one at a time, so an order saved first can't arrive last. */
  const saving = useRef<Promise<unknown>>(Promise.resolve());

  const fail = (error: unknown) => setStatus({ kind: "error", text: String(error) });

  function load() {
    const mine = ++version.current;
    return listRules().then((list) => {
      if (mine === version.current) setRules(list);
    }, fail);
  }

  useEffect(() => {
    void load();
    const stops = [
      onRulesChanged(() => {
        void load();
        setLogged((n) => n + 1);
      }),
      // A folder or account a rule names may be gone, or back.
      onFoldersChanged(() => void load()),
      onAccountsChanged(() => void load()),
    ];
    return () => stops.forEach((stop) => stop());
  }, []);

  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(null), toast.duration);
    return () => window.clearTimeout(timer);
  }, [toast]);

  /** Shows `next` at once and saves it; if that fails, what's saved comes back. */
  function change(next: Rule[], save: () => Promise<unknown>) {
    version.current++;
    setRules(next);
    setStatus({ kind: "idle" });
    saving.current = saving.current.then(save).then(load, (error) => {
      fail(error);
      return load();
    });
  }

  function move(from: number, to: number) {
    if (!rules || from === to) return;
    const next = moved(rules, from, to);
    change(next, () => reorderRules(next.map((r) => r.id)));
    setSaid(`${rules[from].name} is number ${to + 1} of ${rules.length} now`);
  }

  const toggle = (rule: Rule) =>
    change(
      rules!.map((r) => (r.id === rule.id ? { ...r, enabled: !r.enabled } : r)),
      () => setRuleEnabled(rule.id, !rule.enabled),
    );

  function copyOf({ name, enabled, accounts, match, conditions, actions, stop, notify }: Rule): RuleForm {
    return structuredClone({ name: `${name} copy`, enabled, accounts, match, conditions, actions, stop, notify });
  }

  function applied({ text, undo }: AppliedRule) {
    setLogged((n) => n + 1);
    setToast({
      id: Date.now(),
      text,
      duration: TOAST_MS,
      undo: () => {
        setToast(null);
        void undo().then(() => setLogged((n) => n + 1), fail);
      },
    });
  }

  // Until the folders and labels are here, the sentences couldn't name them.
  const ready = rules !== null && ((world.folders !== null && world.labels !== null) || world.error !== null);
  const gallery = examples || rules?.length === 0;

  return (
    // As wide as the page and no wider: a long subject is cut short rather than pushing the page out of a narrow window.
    <div className="w-0 min-w-full">
      <p className="mb-4 px-1 text-[13px] leading-5 text-text-2">
        Rules sort new mail as it arrives: into a folder, with a label, marked as Priority and more. They work the same
        in every account, while spark-rs is open or running in the background, and catch up on what came in between.
      </p>
      {isDemoMode(accounts) && (
        <p className="mb-4 rounded-xl bg-base-200 px-3 py-2 text-[13px] leading-5 text-text-2">
          This is the demo mailbox. Add an account to sort your own mail.
        </p>
      )}

      <div className="mb-6">
        <DescribeRule key={described} onDescribe={(describe) => setBuilding({ describe })} />
        <div className="mt-3 flex flex-wrap gap-2">
          <button data-setting="New rule" className="btn btn-primary btn-sm h-8 gap-1.5 rounded-lg" onClick={() => setBuilding({})}>
            <Plus size={14} /> New rule
          </button>
          {rules !== null && rules.length > 0 && (
            <button
              data-setting={examples ? undefined : "Start from an example"}
              className="btn btn-sm h-8 rounded-lg"
              aria-expanded={examples}
              onClick={() => setExamples((on) => !on)}
            >
              {examples ? "Hide examples" : "Start from an example"}
            </button>
          )}
        </div>
      </div>

      {gallery && (
        <section className="mb-7" data-setting="Start from an example">
          <h3 className="mb-2 px-1 text-[13px] font-semibold text-text-2">Start from an example</h3>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            {RULE_EXAMPLES.map((example) => {
              const Icon = EXAMPLE_ICONS[example.key];
              return (
                <button
                  key={example.key}
                  onClick={() => setBuilding({ initial: fromExample(example, accounts.map((a) => a.email)) })}
                  className="flex items-start gap-3 rounded-2xl border border-hairline px-3.5 py-3 text-left hover:border-splitter hover:bg-row-hover"
                >
                  <Icon size={17} className="mt-0.5 shrink-0 text-primary" />
                  <span className="min-w-0">
                    <span className="block text-[13px] font-semibold leading-5">{example.title}</span>
                    <span className="block text-xs leading-4 text-text-2">{example.detail}</span>
                  </span>
                </button>
              );
            })}
          </div>
        </section>
      )}

      {(status.kind !== "idle" || world.error) && (
        <div className="mb-4 px-1">
          <StatusLine status={status.kind === "idle" ? { kind: "error", text: world.error! } : status} />
        </div>
      )}

      {ready && rules.length > 0 && (
        <section className="mb-7" data-setting="Your rules">
          <h3 className="mb-2 flex items-center gap-1 px-1 text-[13px] font-semibold text-text-2">
            Your rules
            <Hint
              text="Every rule that matches an email does its part. Turn on “Stop here” in a rule to keep those below it from running."
              example="One rule labels invoices, and the next marks the ones from Acme as Priority"
            />
          </h3>
          <RuleList
            rules={rules}
            names={names}
            onMove={move}
            onToggle={toggle}
            onEdit={(rule) => setBuilding({ rule })}
            onDuplicate={(rule) => setBuilding({ initial: copyOf(rule) })}
            onDelete={setDeleting}
          />
          <p className="mt-2 px-1 text-xs leading-[18px] text-text-2">
            They run from top to bottom. If two would move the same email, the higher one wins.
          </p>
          <span role="status" className="sr-only">
            {said}
          </span>
        </section>
      )}

      {ready && <Activity rules={rules} changed={logged} />}

      {building && (
        <RuleBuilder
          {...building}
          onSaved={() => {
            setStatus({ kind: "idle" });
            setDescribed((n) => n + 1);
            void load();
          }}
          onApplied={applied}
          onClose={() => setBuilding(null)}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={`Delete “${deleting.name}”?`}
          message="New mail won't be sorted by it anymore. Mail it has sorted stays where it is."
          confirmLabel="Delete"
          onConfirm={async () => {
            await deleteRule(deleting.id);
            await load();
            setLogged((n) => n + 1);
          }}
          onClose={() => setDeleting(null)}
        />
      )}
      {toast && <UndoToast toast={toast} left={16} onUndo={() => toast.undo?.()} />}
    </div>
  );
}

// ---- the list ----

/** The rules in order: dragged by their handle, or moved with the menu. */
function RuleList({
  rules,
  names,
  onMove,
  onToggle,
  onEdit,
  onDuplicate,
  onDelete,
}: {
  rules: Rule[];
  names: RuleNames;
  onMove: (from: number, to: number) => void;
  onToggle: (rule: Rule) => void;
  onEdit: (rule: Rule) => void;
  onDuplicate: (rule: Rule) => void;
  onDelete: (rule: Rule) => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  /** The rule being dragged, and the gap it would go in: 0 above the first. */
  const [drag, setDrag] = useState<{ from: number; gap: number } | null>(null);

  function gapAt(y: number) {
    const rows = [...(list.current?.children ?? [])];
    const at = rows.findIndex((row) => {
      const r = row.getBoundingClientRect();
      return y < r.top + r.height / 2;
    });
    return at < 0 ? rows.length : at;
  }

  /** Moves it by one, and keeps the focus on its menu, to move it again. */
  function step(i: number, by: number) {
    const id = rules[i].id;
    onMove(i, i + by);
    window.setTimeout(() => list.current?.querySelector<HTMLElement>(`[data-more="${id}"]`)?.focus());
  }

  return (
    <div ref={list} className="divide-y divide-hairline rounded-2xl border border-hairline">
      {rules.map((rule, i) => {
        const extras = ruleExtras(rule, names);
        // Next to itself, it would stay where it is.
        const lands = drag && drag.gap !== drag.from && drag.gap !== drag.from + 1 ? drag.gap : null;
        return (
          <div
            key={rule.id}
            className={`relative flex items-center gap-1 py-2 pl-1 pr-2 first:rounded-t-2xl last:rounded-b-2xl hover:bg-base-content/5 ${
              drag?.from === i ? "opacity-40" : ""
            }`}
          >
            {(lands === i || (lands === rules.length && i === rules.length - 1)) && (
              <span
                aria-hidden
                className={`absolute inset-x-2 h-0.5 rounded-full bg-primary ${lands === i ? "-top-px" : "-bottom-px"}`}
              />
            )}
            <span
              data-tip="Drag to change the order"
              className="grid h-9 w-6 shrink-0 cursor-grab touch-none place-items-center text-text-3 hover:text-text-2"
              onPointerDown={(e) => {
                let gap = i;
                trackDrag(e, {
                  ghost: rule.name,
                  start: () => setDrag({ from: i, gap: i }),
                  move: (_x, y) => {
                    gap = gapAt(y);
                    setDrag({ from: i, gap });
                  },
                  end: (dropped) => {
                    setDrag(null);
                    if (dropped) onMove(i, gap > i ? gap - 1 : gap);
                  },
                });
              }}
            >
              <GripVertical size={15} />
            </span>
            <button className="min-w-0 flex-1 text-left" aria-label={`Edit ${rule.name}`} onClick={() => onEdit(rule)}>
              <span className={`block ${rule.enabled ? "" : "opacity-75"}`}>
                <span className="block truncate text-[13px] font-medium leading-5">{rule.name}</span>
                <span className="block break-words text-xs leading-[18px] text-text-2">{ruleSentence(rule, names)}</span>
                {extras.length > 0 && (
                  <span className="block text-xs leading-[18px] text-text-2">{extras.join(" · ")}</span>
                )}
              </span>
              {rule.problem && (
                <span className="mt-1 flex items-start gap-1.5 text-xs font-medium leading-[18px] text-error">
                  <CircleAlert size={13} className="mt-[3px] shrink-0" />
                  {rule.problem}
                </span>
              )}
            </button>
            <span className="flex shrink-0 items-center gap-1 pl-2">
              <span data-tip={rule.enabled ? "Turn off" : "Turn on"} className="flex">
                <label htmlFor={`rule-${rule.id}`} className="sr-only">
                  {rule.name}
                </label>
                <Switch id={`rule-${rule.id}`} on={rule.enabled} onToggle={() => onToggle(rule)} />
              </span>
              <Dropdown
                align="end"
                width="w-44"
                trigger={({ toggle, open }) => (
                  <button
                    data-more={rule.id}
                    aria-label={`More for ${rule.name}`}
                    aria-haspopup="menu"
                    aria-expanded={open}
                    className="ml-1 grid size-7 place-items-center rounded-md text-text-2 hover:bg-base-content/10"
                    onClick={toggle}
                  >
                    <Ellipsis size={15} />
                  </button>
                )}
              >
                <MenuItem label="Edit" icon={<Pencil size={14} />} onSelect={() => onEdit(rule)} />
                <MenuItem label="Duplicate" icon={<Copy size={14} />} onSelect={() => onDuplicate(rule)} />
                {i > 0 && <MenuItem label="Move Up" icon={<ArrowUp size={14} />} onSelect={() => step(i, -1)} />}
                {i < rules.length - 1 && (
                  <MenuItem label="Move Down" icon={<ArrowDown size={14} />} onSelect={() => step(i, 1)} />
                )}
                <MenuItem label="Delete" danger icon={<Trash2 size={14} />} onSelect={() => onDelete(rule)} />
              </Dropdown>
            </span>
          </div>
        );
      })}
    </div>
  );
}

// ---- the log ----

/** What the rules did, newest first: every rule's or one's, with Undo for each email. */
function Activity({ rules, changed }: { rules: Rule[]; changed: number }) {
  const [runs, setRuns] = useState<RuleRun[] | null>(null);
  const [chosen, setChosen] = useState<number | null>(null);
  const [limit, setLimit] = useState(LOG_STEP);
  const [error, setError] = useState<string | null>(null);
  const [undoing, setUndoing] = useState<ReadonlySet<number>>(new Set());
  const version = useRef(0);
  // The rule it was narrowed to was deleted: back to all of them.
  const rule = rules.some((r) => r.id === chosen) ? chosen : null;

  function load() {
    const mine = ++version.current;
    return listRuleRuns(rule, limit).then(
      (list) => {
        if (mine !== version.current) return;
        setRuns(list);
        setError(null);
      },
      (reason) => {
        if (mine === version.current) setError(String(reason));
      },
    );
  }
  const loadNow = useRef(load);
  loadNow.current = load;

  useEffect(() => void load(), [rule, limit, changed]);

  useEffect(() => {
    let timer = 0;
    const stop = onMailboxChanged(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void loadNow.current(), LOG_DELAY);
    });
    return () => {
      window.clearTimeout(timer);
      stop();
    };
  }, []);

  async function undo(run: RuleRun) {
    setUndoing((s) => new Set(s).add(run.id));
    let failed: string | null = null;
    try {
      await undoRuleRuns([run.id]);
    } catch (reason) {
      failed = `Couldn't undo it: ${String(reason)}`;
    }
    await loadNow.current();
    if (failed) setError(failed);
    setUndoing((s) => new Set([...s].filter((id) => id !== run.id)));
  }

  return (
    <section className="mb-7" data-setting="Activity">
      <div className="mb-2 flex min-h-8 items-center gap-1 px-1">
        <h3 className="text-[13px] font-semibold text-text-2">Activity</h3>
        <Hint
          text="Every email a rule sorted. Undo puts that email back as it was; the rule stays on."
          example="An email went to the wrong folder: undo it here, then edit the rule"
        />
        {rules.length > 1 && (
          <select
            aria-label="Whose activity"
            className={`${SELECT} ml-auto max-w-56`}
            value={rule ?? ""}
            onChange={(e) => {
              setChosen(e.target.value ? Number(e.target.value) : null);
              setLimit(LOG_STEP);
            }}
          >
            <option value="">All rules</option>
            {rules.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name}
              </option>
            ))}
          </select>
        )}
      </div>
      {error && (
        <div className="mb-2 px-1">
          <StatusLine status={{ kind: "error", text: error }} />
        </div>
      )}
      {runs?.length === 0 && (
        <p className="flex items-center gap-2 rounded-2xl border border-hairline px-4 py-3 text-[13px] text-text-2">
          <ListFilter size={15} className="shrink-0" />
          {rule === null ? "Nothing yet. What your rules do shows up here." : "This rule hasn't sorted anything yet."}
        </p>
      )}
      {runs !== null && runs.length > 0 && (
        <ul className="divide-y divide-hairline rounded-2xl border border-hairline">
          {runs.map((run) => (
            <li key={run.id} className="flex items-center gap-3 px-4 py-2.5">
              <div className={`min-w-0 flex-1 ${run.undone ? "opacity-75" : ""}`}>
                <div className="flex gap-2 text-[13px] leading-5">
                  <span className="max-w-[45%] shrink-0 truncate font-medium">{run.from}</span>
                  <span className="min-w-0 flex-1 truncate">{run.subject || "No subject"}</span>
                </div>
                <div className={`text-xs leading-[18px] ${run.undone ? "line-through" : ""}`}>{run.did.join(", ")}</div>
                <div className="text-xs leading-[18px] text-text-2">
                  {run.ruleName}
                  {run.ruleId === undefined || run.ruleId === null ? " (deleted)" : ""} · {formatFullDate(run.at)}
                </div>
              </div>
              {run.undone ? (
                <span className="shrink-0 text-xs text-text-2">Undone</span>
              ) : (
                <button
                  className="btn btn-ghost btn-sm h-7 shrink-0 gap-1.5 px-2 text-primary"
                  aria-label={`Undo for ${run.subject || run.from}`}
                  disabled={undoing.has(run.id)}
                  onClick={() => void undo(run)}
                >
                  <Undo2 size={14} />
                  Undo
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {runs !== null && runs.length >= limit && (
        <button className="btn btn-ghost btn-sm mt-2 text-primary" onClick={() => setLimit((n) => n + LOG_STEP)}>
          Show more
        </button>
      )}
    </section>
  );
}
