import {
  BellOff,
  Check,
  CircleAlert,
  FolderInput,
  Info,
  LoaderCircle,
  MailOpen,
  Pin,
  Plus,
  Tag,
  Trash2,
  X,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { createFolder, messageChanges } from "../api";
import {
  applyRule,
  previewRule,
  saveRule,
  suggestRule,
  undoRuleRuns,
  type Rule,
  type RuleCondition,
  type RuleField,
  type RulePreview,
  type RuleSuggestion,
} from "../rules";
import { AUTO_LABELS, AUTO_LABEL_ORDER } from "../lib/autoLabels";
import { formatListDate, plural } from "../lib/format";
import {
  CATEGORY_NAMES,
  CATEGORY_ORDER,
  FIELD_NAMES,
  FIELD_ORDER,
  OP_NAMES,
  accountsNotMoved,
  accountsOf,
  finished,
  isTyped,
  matchCount,
  newRule,
  opsFor,
  ruleIssues,
  sortsAlike,
  suggestName,
  valueText,
  whyNotAdd,
  withField,
  type ActionForm,
  type ActionKind,
  type IssuePlace,
  type RuleForm,
  type RuleIssue,
} from "../lib/rules";
import { useRuleWorld, type LoadedWorld } from "../lib/ruleWorld";
import { createLabel } from "../lib/labels";
import type { AccountId, Message, MessageMark } from "../types";
import AccountMark from "./AccountMark";
import DescribeRule from "./DescribeRule";
import { ConfirmDialog } from "./Dialog";
import Hint from "./Hint";
import { FolderPick, LabelPick, PickMenu, PickedValues, SELECT, TypedValues, type PickGroup } from "./RulePickers";
import { INPUT, Switch } from "./Settings";

/** How long after the last change the matches are looked up again. */
const PREVIEW_DELAY = 350;
/** How many of the matches are listed. */
const PREVIEW_ROWS = 4;

/** What each field looks at, for its tip. */
const FIELD_TIPS: Record<RuleField, { text: string; example: string }> = {
  from: { text: "Looks at the sender's name and address. A company's domain catches everyone there.", example: "acme.example" },
  to: { text: "Looks at everyone the email is to or copied to.", example: "sales@acme.com, for mail to a shared address" },
  subject: { text: "Looks for these words in the subject. Capitals don't matter.", example: "PO Report" },
  body: { text: "Looks for these words in the email itself.", example: "tracking number" },
  attachment: { text: "Whether the email has files attached.", example: "“is there” with Subject contains invoice" },
  fileName: { text: "Looks at the names of attached files.", example: ".pdf, for every PDF" },
  category: { text: "What kind of mail spark-rs takes it for.", example: "Newsletters" },
  label: {
    text: "Looks at your labels and Auto-Labels. AI adds those a moment after an email arrives, so the rule runs then.",
    example: "Marketing, to mark offers Done",
  },
};

const PLACEHOLDERS: Partial<Record<RuleField, string>> = {
  from: "Name, address or domain",
  to: "Name or address",
  subject: "Words in the subject",
  body: "Words in the email",
  fileName: "Part of a name, like .pdf",
};

const ACTIONS: Record<ActionKind, { name: string; detail: string; Icon: LucideIcon; tint: string }> = {
  move: { name: "Move to Folder", detail: "It leaves the Inbox and waits in the folder", Icon: FolderInput, tint: "text-primary" },
  done: { name: "Mark as Done", detail: "It leaves the Inbox but stays searchable", Icon: Check, tint: "text-success" },
  label: { name: "Add Label", detail: "One of your labels goes on it", Icon: Tag, tint: "text-text-2" },
  priority: { name: "Mark as Priority", detail: "It goes to the top of the Inbox", Icon: Zap, tint: "text-priority" },
  pin: { name: "Pin", detail: "It stays in Pinned until you unpin it", Icon: Pin, tint: "text-pin" },
  read: { name: "Mark as Read", detail: "It doesn't count as unread", Icon: MailOpen, tint: "text-text-2" },
  mute: { name: "Mute", detail: "New replies in the conversation don't notify", Icon: BellOff, tint: "text-text-2" },
};
const ACTION_ORDER = Object.keys(ACTIONS) as ActionKind[];

/** Emails a saved rule was applied to, and the way back. */
export interface AppliedRule {
  /** "Applied “Invoices” to 28 emails", for a toast. */
  text: string;
  undo: () => Promise<void>;
}

interface Props {
  /** The rule to change; left out, a new one is made. */
  rule?: Rule;
  /** What a new rule starts with: an example, a copy, or `ruleFromMessage`. */
  initial?: RuleForm;
  /** The user's words, for AI to fill the builder in with as it opens. */
  describe?: string;
  onSaved?: (rule: Rule) => void;
  /** The rule was applied to mail that's here. Left out, the builder says so itself, with Undo. */
  onApplied?: (applied: AppliedRule) => void;
  onClose: () => void;
}

/** The saved rule's matches among the mail that's here, to ask about; then what applying it did. */
type AfterSave = { rule: Rule; preview: RulePreview; applied?: AppliedRule; undone?: boolean };

/**
 * Making or changing a rule: which mail, what to do with it, and what it
 * would match right now. It opens over Settings or over an email. Esc closes
 * it, asking first when something would be lost; a click outside doesn't.
 */
export default function RuleBuilder({ rule, initial, describe, onSaved, onApplied, onClose }: Props) {
  const world = useRuleWorld();
  const { accounts, folders, labels, names } = world;
  const [start] = useState<RuleForm>(() => structuredClone(rule ?? initial ?? newRule()));
  const [form, setForm] = useState<RuleForm>(start);
  /** One per condition, so a row keeps its field's state when one above it goes. */
  const [keys, setKeys] = useState(() => start.conditions.map(() => nextKey()));
  /** Save was tried, so what's missing is pointed out. */
  const [asked, setAsked] = useState(0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [after, setAfter] = useState<AfterSave | null>(null);
  const [suggesting, setSuggesting] = useState(false);
  const [suggestError, setSuggestError] = useState<string | null>(null);
  /** AI's answer, and the rule as it was before, to go back to. */
  const [suggested, setSuggested] = useState<{ answer: RuleSuggestion; before: RuleForm } | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const suggestRun = useRef(0);
  /** As it is when an answer arrives: it can be edited while AI writes. */
  const formNow = useRef(form);
  formNow.current = form;

  const issues = ruleIssues(form, { accounts, folders, labels });
  const shown = issues.filter((i) => asked > 0 || i.kind !== "missing");
  const issuesAt = (at: IssuePlace) => shown.filter((i) => i.at === at);
  const suggestedName = suggestName(form.conditions, names);
  const changed = JSON.stringify(form) !== JSON.stringify(start);
  const { preview, emails, checking, previewError, read } = usePreview(form, world, after === null);

  const change = (next: Partial<RuleForm>) => setForm((f) => ({ ...f, ...next }));

  // ---- closing ----

  function leave() {
    if (after || !changed) onClose();
    else setLeaving(true);
  }
  const leaveNow = useRef(leave);
  leaveNow.current = leave;

  useEffect(() => {
    root.current?.focus();
    // Capture phase, so Esc closes this and not Settings behind it. What's open over it (a menu, the
    // question whether to leave) closes first, by its own listener.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || root.current?.querySelector("[data-rule-menu], [role='dialog']")) return;
      e.preventDefault();
      e.stopPropagation();
      leaveNow.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  // ---- in the user's words ----

  async function suggest(text: string) {
    const mine = ++suggestRun.current;
    setSuggesting(true);
    setSuggestError(null);
    try {
      const answer = await suggestRule(text);
      if (mine !== suggestRun.current) return;
      setSuggested({ answer, before: formNow.current });
      setForm(withPlaces(answer));
      setKeys(answer.rule.conditions.map(() => nextKey()));
      setAsked(0);
      setError(null);
    } catch (reason) {
      if (mine === suggestRun.current) setSuggestError(String(reason));
    } finally {
      if (mine === suggestRun.current) setSuggesting(false);
    }
  }

  useEffect(() => {
    if (describe) void suggest(describe);
    // An answer that comes after it's closed is nobody's.
    return () => void suggestRun.current++;
  }, []);

  function putBack() {
    if (!suggested) return;
    setForm(suggested.before);
    setKeys(suggested.before.conditions.map(() => nextKey()));
    setSuggested(null);
  }

  // ---- saving ----

  useEffect(() => {
    if (asked) root.current?.querySelector("[data-issue]")?.scrollIntoView({ block: "center" });
  }, [asked]);

  async function save() {
    if (saving) return;
    if (issues.some((i) => i.kind !== "note")) {
      setAsked((n) => n + 1);
      return;
    }
    setSaving(true);
    setError(null);
    let saved: Rule;
    try {
      saved = await saveRule(rule?.id ?? null, finished(form, names));
    } catch (reason) {
      setError(String(reason));
      setSaving(false);
      return;
    }
    onSaved?.(saved);
    // A new name, or another place to stop, does nothing to mail that's here.
    const sorts = saved.enabled && saved.actions.length > 0 && !(rule && sortsAlike(rule, saved));
    // Asked again, as mail may have come or gone since the preview.
    const now = sorts ? await previewRule(saved).catch(() => null) : null;
    if (!now?.messages.length) return onClose();
    setSaving(false);
    setAfter({ rule: saved, preview: now });
  }

  // ---- conditions ----

  function setCondition(i: number, next: RuleCondition) {
    change({ conditions: form.conditions.map((c, j) => (j === i ? next : c)) });
  }

  function addCondition() {
    // Usually who it's from and what it's about.
    const used = new Set(form.conditions.map((c) => c.field));
    const field = (["from", "subject"] as const).find((f) => !used.has(f)) ?? "subject";
    change({ conditions: [...form.conditions, { field, op: "contains", values: [] }] });
    setKeys([...keys, nextKey()]);
    setAsked(0); // An empty new line isn't a mistake yet.
  }

  function removeCondition(i: number) {
    change({ conditions: form.conditions.filter((_, j) => j !== i) });
    setKeys(keys.filter((_, j) => j !== i));
  }

  // ---- actions ----

  const notMoved = accountsNotMoved(form, { accounts, folders, labels });

  function addAction(kind: ActionKind, account?: AccountId) {
    const action: ActionForm =
      kind === "move" ? { kind, folder: null, account } : kind === "label" ? { kind, label: null } : { kind };
    change({ actions: [...form.actions, action] });
    setAsked(0);
  }

  const setAction = (i: number, next: ActionForm) => change({ actions: form.actions.map((a, j) => (j === i ? next : a)) });

  /** The accounts a move can pick a folder in: the rule's, but for those another move is for. */
  function accountsFor(index: number) {
    const taken = new Set(
      form.actions.flatMap((a, i) => {
        if (a.kind !== "move" || i === index) return [];
        return [a.folder === null ? a.account : folders?.find((f) => f.id === a.folder)?.account];
      }),
    );
    const own = form.actions[index];
    const free = accountsOf(form, accounts).filter((a) => !taken.has(a.id));
    const first = own.kind === "move" ? own.account : undefined;
    return [...free.filter((a) => a.id === first), ...free.filter((a) => a.id !== first)];
  }

  function toggleAccount(id: AccountId) {
    // Without those that were removed since.
    const kept = form.accounts.filter((x) => x !== id && accounts.some((a) => a.id === x));
    change({ accounts: form.accounts.includes(id) ? kept : [...kept, id] });
  }

  const several = accountsOf(form, accounts).length > 1;
  const title = after ? "Rule saved" : rule ? "Edit rule" : "New rule";

  return createPortal(
    <div className="fixed inset-0 z-[2900] grid place-items-center bg-black/30">
      <div
        ref={root}
        role="dialog"
        aria-modal
        aria-label={title}
        tabIndex={-1}
        // It has the focus only so that keys land in it.
        style={{ outline: "none" }}
        className="flex max-h-[calc(100vh-32px)] w-[680px] max-w-[calc(100vw-24px)] flex-col overflow-hidden rounded-2xl bg-base-100 text-base-content shadow-popup"
      >
        <header className="flex h-14 shrink-0 items-center border-b border-hairline pl-6 pr-4">
          <h2 className="text-base font-semibold">{title}</h2>
          <button
            type="button"
            aria-label="Close"
            className="btn btn-circle btn-ghost btn-sm ml-auto text-text-2"
            onClick={leave}
          >
            <X size={18} />
          </button>
        </header>

        {after ? (
          <ApplyStep after={after} read={read} onAfter={setAfter} onApplied={onApplied} onClose={onClose} />
        ) : (
          <>
            <div className="min-h-0 flex-1 space-y-6 overflow-y-auto px-4 py-5 sm:px-6">
              {rule?.problem && !changed && (
                <p className="flex items-start gap-2 rounded-xl bg-error/10 px-3 py-2 text-[13px] leading-5 text-error">
                  <CircleAlert size={15} className="mt-0.5 shrink-0" />
                  <span className="select-text">{rule.problem}</span>
                </p>
              )}

              {!rule && (
                <div>
                  <DescribeRule initial={describe} busy={suggesting} onDescribe={(text) => void suggest(text)} />
                  {suggestError && <Problem text={suggestError} detail="You can still fill in the rule below yourself." />}
                  {suggested && !suggesting && (
                    <Suggested
                      answer={suggested.answer}
                      form={form}
                      world={world}
                      onFill={(actions) => change({ actions })}
                      onPutBack={putBack}
                    />
                  )}
                </div>
              )}

              <Section title="Name" htmlFor="rule-name">
                <input
                  id="rule-name"
                  className={`${INPUT} w-full`}
                  placeholder={suggestedName}
                  spellCheck={false}
                  maxLength={100}
                  value={form.name}
                  onChange={(e) => change({ name: e.target.value })}
                />
                {!form.name.trim() && (
                  <p className="mt-1 px-1 text-xs leading-[18px] text-text-2">
                    It's called “{suggestedName}” unless you type a name.
                  </p>
                )}
              </Section>

              {(accounts.length > 1 || form.accounts.some((id) => !accounts.some((a) => a.id === id))) && (
                <Section
                  title="Which accounts"
                  hint={<Hint text="Only mail that comes to these accounts is sorted." example="Work, to leave your personal mail alone" />}
                >
                  <div className="flex flex-wrap gap-1.5">
                    <Toggle on={!form.accounts.length} onToggle={() => change({ accounts: [] })}>
                      All accounts
                    </Toggle>
                    {accounts.map((a) => (
                      <Toggle key={a.id} on={form.accounts.includes(a.id)} onToggle={() => toggleAccount(a.id)}>
                        <AccountMark color={a.color} />
                        <span className="truncate">{a.label}</span>
                      </Toggle>
                    ))}
                  </div>
                  <Issues list={issuesAt("accounts")} />
                </Section>
              )}

              <Section
                title="If"
                hint={
                  <Hint
                    text="All: every line has to fit the email. Any: one is enough."
                    example="From acme.example and Subject PO Report, both, is All"
                  />
                }
                action={
                  <select
                    aria-label="How many of the conditions have to match"
                    className={SELECT}
                    value={form.match}
                    onChange={(e) => change({ match: e.target.value as RuleForm["match"] })}
                  >
                    <option value="all">All of these match</option>
                    <option value="any">Any of these matches</option>
                  </select>
                }
              >
                <div className="rounded-2xl border border-hairline p-3">
                  {form.conditions.map((c, i) => (
                    <div key={keys[i]}>
                      {i > 0 && (
                        <div className="flex items-center gap-2 py-2 text-xs text-text-3">
                          {form.match === "all" ? "and" : "or"}
                          <span className="h-px flex-1 bg-hairline" />
                        </div>
                      )}
                      <ConditionRow
                        condition={c}
                        world={world}
                        // Only a new rule's: an email's or an example's first value is there already.
                        autoFocus={!rule && !initial && !describe && i === 0}
                        onChange={(next) => setCondition(i, next)}
                        onRemove={() => removeCondition(i)}
                      />
                      <Issues list={issuesAt(`condition:${i}`)} />
                    </div>
                  ))}
                  <Issues list={issuesAt("conditions")} />
                  <button
                    type="button"
                    className={`btn btn-ghost btn-sm h-7 gap-1.5 px-2 text-primary ${form.conditions.length ? "mt-2" : ""}`}
                    onClick={addCondition}
                  >
                    <Plus size={14} />
                    Add a condition
                  </button>
                </div>
                <PreviewBox
                  ready={finished(form, names).conditions.length > 0}
                  preview={preview}
                  emails={emails}
                  checking={checking}
                  error={previewError}
                />
              </Section>

              <Section title="Then">
                <div className="rounded-2xl border border-hairline p-3">
                  <ul className="space-y-2">
                    {form.actions.map((a, i) => {
                      const { name, Icon, tint } = ACTIONS[a.kind];
                      const picked = a.kind === "move" ? folders?.find((f) => f.id === a.folder) : undefined;
                      return (
                        <li key={i}>
                          <div className="flex min-h-8 items-center gap-2">
                            <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1.5">
                              <span className="flex items-center gap-2 text-[13px]">
                                <Icon size={15} className={tint} />
                                {name}
                              </span>
                              {a.kind === "move" && (
                                <FolderPick
                                  value={a.folder}
                                  accounts={accountsFor(i)}
                                  all={accounts}
                                  folders={folders}
                                  onPick={(folder) => setAction(i, { kind: "move", folder })}
                                  onMade={world.folderMade}
                                />
                              )}
                              {a.kind === "label" && (
                                <LabelPick
                                  value={a.label}
                                  labels={labels}
                                  onPick={(label) => setAction(i, { kind: "label", label })}
                                  onMade={world.labelMade}
                                />
                              )}
                            </span>
                            <RemoveButton
                              label={`Remove ${name}`}
                              onClick={() => change({ actions: form.actions.filter((_, j) => j !== i) })}
                            />
                          </div>
                          {picked && several && (
                            <p className="pl-[23px] text-xs leading-[18px] text-text-2">
                              Only {names.account(picked.account)}'s mail goes here: a folder holds one account's mail.
                            </p>
                          )}
                          <Issues list={issuesAt(`action:${i}`)} />
                        </li>
                      );
                    })}
                  </ul>
                  {notMoved.length > 0 && (
                    <div className="mt-2 rounded-xl bg-base-200 px-3 py-2 text-xs leading-[18px] text-text-2">
                      {listed(notMoved.map((a) => a.label))} mail stays in the Inbox.
                      <span className="mt-1 flex flex-wrap gap-x-4 gap-y-1">
                        {notMoved.map((a) => (
                          <button
                            key={a.id}
                            type="button"
                            className="font-medium text-primary hover:underline"
                            onClick={() => addAction("move", a.id)}
                          >
                            Pick a folder in {a.label} too
                          </button>
                        ))}
                      </span>
                    </div>
                  )}
                  <Issues list={issuesAt("actions")} />
                  <div className={form.actions.length ? "mt-2" : ""}>
                    <PickMenu
                      label="Add an action"
                      className="btn btn-ghost btn-sm h-7 gap-1.5 px-2 text-primary"
                      groups={[
                        {
                          items: ACTION_ORDER.map((kind) => {
                            const { name, detail, Icon, tint } = ACTIONS[kind];
                            return {
                              key: kind,
                              label: name,
                              detail,
                              icon: <Icon size={15} className={tint} />,
                              disabled: whyNotAdd(kind, form, { accounts, folders, labels }),
                            };
                          }),
                        },
                      ]}
                      onPick={(kind) => addAction(kind as ActionKind, kind === "move" ? notMoved[0]?.id : undefined)}
                    >
                      <Plus size={14} />
                      Add an action
                    </PickMenu>
                  </div>
                </div>
              </Section>

              <Section title="Options">
                <div className="divide-y divide-hairline rounded-2xl border border-hairline">
                  <Option
                    id="rule-stop"
                    label="Stop here"
                    description="Rules below this one leave the emails it matches alone."
                    hint={
                      <Hint
                        text="Usually every rule that matches an email does its part. This makes an exception for mail the rules below would sort too."
                        example="Your manager's mail stays in the Inbox, though a rule below files everything from work"
                      />
                    }
                    on={form.stop}
                    onToggle={() => change({ stop: !form.stop })}
                  />
                  <Option
                    id="rule-notify"
                    label="Notify me anyway"
                    description="Mail a rule takes out of the Inbox is quiet otherwise. Turn this on if you still want to know at once."
                    hint={
                      <Hint
                        text="Shows a notification for every email this rule matches, even in a folder."
                        example="Orders go to their folder, and you hear about each one"
                      />
                    }
                    on={form.notify}
                    onToggle={() => change({ notify: !form.notify })}
                  >
                    <Issues list={issuesAt("notify")} />
                  </Option>
                </div>
              </Section>
            </div>

            <footer className="shrink-0 border-t border-hairline px-4 py-3 sm:px-6">
              {(error || world.error) && <Problem text={error ?? world.error!} />}
              {asked > 0 && issues.some((i) => i.kind !== "note") && (
                <Problem text="There's something left to fix above before it can be saved." />
              )}
              <div className="flex items-center justify-end gap-2">
                <button type="button" className="btn btn-ghost btn-sm" onClick={onClose}>
                  Cancel
                </button>
                <button type="button" className="btn btn-primary btn-sm" disabled={saving} onClick={() => void save()}>
                  {saving && <LoaderCircle size={14} className="animate-spin" />}
                  {rule ? "Save" : "Save Rule"}
                </button>
              </div>
            </footer>
          </>
        )}

        {leaving && (
          <ConfirmDialog
            title={rule ? "Leave without saving?" : "Discard this rule?"}
            message={rule ? "Your changes to this rule will be lost." : "It isn't saved yet."}
            confirmLabel={rule ? "Discard Changes" : "Discard"}
            cancelLabel="Keep Editing"
            onConfirm={onClose}
            onClose={() => setLeaving(false)}
          />
        )}
      </div>
    </div>,
    document.body,
  );
}

let lastKey = 0;
const nextKey = () => ++lastKey;

/** "Work" and "Work and Home" with their 's: "Work's", "Work's and Home's". */
function listed(names: string[]) {
  const own = names.map((n) => `${n}'s`);
  return own.length > 1 ? `${own.slice(0, -1).join(", ")} and ${own[own.length - 1]}` : own[0];
}

// ---- the preview ----

/** What the rule would match now, looked up again shortly after each change, and the newest few of those emails. */
function usePreview(form: RuleForm, { names }: LoadedWorld, on: boolean) {
  const [preview, setPreview] = useState<RulePreview | null>(null);
  const [emails, setEmails] = useState<Message[]>([]);
  const [checking, setChecking] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  /** Goes up with each change: an answer for an earlier one is dropped. */
  const run = useRef(0);
  const mail = useRef<{ known: Map<number, Message>; mark: MessageMark | null }>({ known: new Map(), mark: null });

  const draft = finished(form, names);
  // Only what decides the matches, so that typing a name or adding an action asks nothing.
  const key = JSON.stringify([draft.accounts, draft.match, draft.conditions]);

  /** The emails with these ids. The backend tells what changed since the last read, so only the first is of everything. */
  async function read(ids: number[]) {
    const { known, mark } = mail.current;
    if (ids.some((id) => !known.has(id))) {
      const changes = await messageChanges(mark);
      if (changes.full) known.clear();
      for (const m of changes.messages) known.set(m.id, m);
      mail.current.mark = changes.mark ?? null;
    }
    return ids.flatMap((id) => known.get(id) ?? []);
  }

  useEffect(() => {
    const mine = ++run.current;
    if (!on || !draft.conditions.length) {
      setPreview(null);
      setEmails([]);
      setChecking(false);
      setPreviewError(null);
      return;
    }
    setChecking(true);
    const timer = window.setTimeout(async () => {
      try {
        const found = await previewRule(draft);
        if (mine !== run.current) return;
        // The count doesn't need the emails themselves: it shows even if they can't be read.
        const newest = await read(found.messages.slice(0, PREVIEW_ROWS)).catch(() => []);
        if (mine !== run.current) return;
        setPreview(found);
        setEmails(newest);
        setPreviewError(null);
      } catch (reason) {
        if (mine !== run.current) return;
        setPreview(null);
        setEmails([]);
        setPreviewError(String(reason));
      }
      setChecking(false);
    }, PREVIEW_DELAY);
    return () => window.clearTimeout(timer);
  }, [key, on]);

  // Closed: whatever is still on its way is dropped.
  useEffect(() => () => void run.current++, []);

  return { preview, emails, checking, previewError, read };
}

function PreviewBox({
  ready,
  preview,
  emails,
  checking,
  error,
}: {
  ready: boolean;
  preview: RulePreview | null;
  emails: Message[];
  checking: boolean;
  error: string | null;
}) {
  return (
    <div className="mt-3 rounded-2xl bg-base-200 px-4 py-3 text-[13px]" aria-live="polite">
      <div className="flex items-center gap-2 leading-5">
        <span className={preview ? "font-medium" : "text-text-2"}>
          {!ready
            ? "Fill in a condition to see which emails it matches."
            : error
              ? "Couldn't check your Inbox."
              : preview
                ? matchCount(preview.messages.length)
                : "Checking your Inbox…"}
        </span>
        {checking && <LoaderCircle size={13} className="animate-spin text-text-3" />}
      </div>
      {error && <p className="select-text text-xs leading-[18px] text-error">{error}</p>}
      {preview && (
        <div className={checking ? "opacity-60" : ""}>
          <EmailRows emails={emails} more={preview.messages.length - emails.length} />
          {preview.unknown > 0 && (
            <p className="mt-1.5 flex items-start gap-1.5 text-xs leading-[18px] text-text-2">
              <Info size={13} className="mt-[3px] shrink-0" />
              {preview.unknown === 1
                ? "1 more might: its text isn't downloaded yet, so there's no telling."
                : `${preview.unknown.toLocaleString()} more might: their text isn't downloaded yet, so there's no telling.`}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

function EmailRows({ emails, more }: { emails: Message[]; more: number }) {
  if (!emails.length) return null;
  return (
    <ul className="mt-1.5 space-y-0.5 text-xs leading-5">
      {emails.map((m) => (
        <li key={m.id} className="flex gap-3">
          <span className="w-28 shrink-0 truncate font-medium">{m.from || m.address}</span>
          <span className="min-w-0 flex-1 truncate text-text-2">{m.subject || "No subject"}</span>
          <span className="shrink-0 text-text-2">{formatListDate(m.timestamp)}</span>
        </li>
      ))}
      {more > 0 && <li className="text-text-2">and {more.toLocaleString()} more</li>}
    </ul>
  );
}

// ---- after saving ----

/** "Rule saved": whether to sort the mail that's here already too. Then, unless a toast does, what that did. */
function ApplyStep({
  after,
  read,
  onAfter,
  onApplied,
  onClose,
}: {
  after: AfterSave;
  /** The emails with these ids, as the preview reads them. */
  read: (ids: number[]) => Promise<Message[]>;
  onAfter: (after: AfterSave) => void;
  onApplied?: (applied: AppliedRule) => void;
  onClose: () => void;
}) {
  const { rule, preview, applied, undone } = after;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const count = preview.messages.length;

  async function run(work: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (reason) {
      setError(String(reason));
    }
    setBusy(false);
  }

  const apply = () =>
    run(async () => {
      const runs = await applyRule(rule.id, preview.messages);
      const done: AppliedRule = {
        text: runs.length
          ? `Applied “${rule.name}” to ${plural(runs.length, "email")}`
          : "Those emails were sorted like that already",
        undo: () => undoRuleRuns(runs),
      };
      if (onApplied && runs.length) {
        onApplied(done);
        onClose();
      } else onAfter({ ...after, applied: done, undone: !runs.length });
    });

  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-5 text-[13px] leading-5 sm:px-6">
        {applied ? (
          <p role="status" className="flex items-center gap-2">
            <Check size={15} className="shrink-0 text-success" />
            {applied.text}.
          </p>
        ) : (
          <>
            <p>
              “{rule.name}” sorts new mail from now on. {matchCount(count)} it too. Should it sort{" "}
              {count === 1 ? "that one" : "those"} as well? You can undo it.
            </p>
            <ApplyEmails ids={preview.messages} read={read} />
          </>
        )}
        {error && <Problem text={error} />}
      </div>
      <footer className="flex shrink-0 flex-wrap justify-end gap-2 border-t border-hairline px-4 py-3 sm:px-6">
        {applied ? (
          <>
            {!undone && (
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                disabled={busy}
                onClick={() =>
                  void run(async () => {
                    await applied.undo();
                    onAfter({ ...after, applied: { ...applied, text: "Everything is back as it was" }, undone: true });
                  })
                }
              >
                Undo
              </button>
            )}
            <button type="button" className="btn btn-primary btn-sm" autoFocus onClick={onClose}>
              Close
            </button>
          </>
        ) : (
          <>
            <button type="button" className="btn btn-ghost btn-sm" disabled={busy} onClick={onClose}>
              Only New Mail
            </button>
            <button type="button" className="btn btn-primary btn-sm" autoFocus disabled={busy} onClick={() => void apply()}>
              {busy && <LoaderCircle size={14} className="animate-spin" />}
              {count === 1 ? "Apply to This Email" : `Apply to These ${count.toLocaleString()} Emails`}
            </button>
          </>
        )}
      </footer>
    </>
  );
}

/** The newest of the emails about to be sorted. */
function ApplyEmails({ ids, read }: { ids: number[]; read: (ids: number[]) => Promise<Message[]> }) {
  const [emails, setEmails] = useState<Message[]>([]);
  useEffect(() => {
    let live = true;
    // Without them, the question and its count still stand.
    read(ids.slice(0, 6)).then((list) => live && setEmails(list), () => {});
    return () => {
      live = false;
    };
  }, []);
  return (
    <div className="mt-3 empty:hidden">
      <EmailRows emails={emails} more={emails.length ? ids.length - emails.length : 0} />
    </div>
  );
}

// ---- AI's answer ----

/** AI's rule for the builder, with a place for the folder or label it still needs. */
function withPlaces({ rule, newFolder, newLabel }: RuleSuggestion): RuleForm {
  return {
    ...rule,
    actions: [
      ...rule.actions,
      ...(newFolder ? [{ kind: "move", folder: null, account: newFolder.account } as const] : []),
      ...(newLabel ? [{ kind: "label", label: null } as const] : []),
    ],
  };
}

/** What AI made of the user's words: what it left out, and the folder or label to create first. */
function Suggested({
  answer,
  form,
  world,
  onFill,
  onPutBack,
}: {
  answer: RuleSuggestion;
  form: RuleForm;
  world: LoadedWorld;
  onFill: (actions: ActionForm[]) => void;
  onPutBack: () => void;
}) {
  const { note, newFolder, newLabel } = answer;
  // While its place waits: a folder or label picked by hand needs no new one.
  const folderAt = newFolder
    ? form.actions.findIndex((a) => a.kind === "move" && a.folder === null && (a.account ?? newFolder.account) === newFolder.account)
    : -1;
  const labelAt = newLabel ? form.actions.findIndex((a) => a.kind === "label" && a.label === null) : -1;
  // The form may change while the folder is being created.
  const now = useRef(form.actions);
  now.current = form.actions;

  return (
    <div className="mt-2 space-y-2 rounded-xl bg-base-200 px-3 py-2.5 text-[13px] leading-5">
      <p>
        The rule below is filled in from your words. Check it, then save it.{" "}
        <button type="button" className="font-medium text-primary hover:underline" onClick={onPutBack}>
          Undo
        </button>
      </p>
      {note && (
        <p className="flex items-start gap-2 text-text-2">
          <Info size={14} className="mt-[3px] shrink-0" />
          <span className="select-text">{note}</span>
        </p>
      )}
      {newFolder && folderAt >= 0 && (
        <Needed
          text={`It needs a folder called “${newFolder.name}”${world.accounts.length > 1 ? ` in ${world.names.account(newFolder.account) ?? "your account"}` : ""}.`}
          button="Create Folder"
          onCreate={async () => {
            const made = await createFolder(newFolder.account, undefined, newFolder.name);
            world.folderMade(made);
            onFill(filled(now.current, { kind: "move", folder: made.id }, newFolder.account));
          }}
        />
      )}
      {newLabel && labelAt >= 0 && (
        <Needed
          text={`It needs a label called “${newLabel}”.`}
          button="Create Label"
          onCreate={async () => {
            const made = await createLabel({ name: newLabel });
            world.labelMade(made);
            onFill(filled(now.current, { kind: "label", label: made.id }));
          }}
        />
      )}
    </div>
  );
}

/** `actions` with `action` in the first place that waits for one of its kind. */
function filled(actions: ActionForm[], action: ActionForm, account?: AccountId): ActionForm[] {
  const at = actions.findIndex(
    (a) =>
      (a.kind === "label" && action.kind === "label" && a.label === null) ||
      (a.kind === "move" && action.kind === "move" && a.folder === null && (a.account ?? account) === account),
  );
  return at < 0 ? actions : actions.map((a, i) => (i === at ? action : a));
}

function Needed({ text, button, onCreate }: { text: string; button: string; onCreate: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  return (
    <div>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span>{text}</span>
        <button
          type="button"
          className="btn btn-sm h-7 rounded-lg"
          disabled={busy}
          onClick={async () => {
            setBusy(true);
            setError(null);
            // Once it's made, this line goes.
            await onCreate().catch((reason) => setError(String(reason)));
            setBusy(false);
          }}
        >
          {busy ? <LoaderCircle size={14} className="animate-spin" /> : <Plus size={14} />}
          {button}
        </button>
      </div>
      {error && <Problem text={error} />}
    </div>
  );
}

// ---- rows ----

function ConditionRow({
  condition: c,
  world,
  autoFocus,
  onChange,
  onRemove,
}: {
  condition: RuleCondition;
  world: LoadedWorld;
  autoFocus: boolean;
  onChange: (next: RuleCondition) => void;
  onRemove: () => void;
}) {
  const tip = FIELD_TIPS[c.field];
  const setValues = (values: string[]) => onChange({ ...c, values });
  const groups: PickGroup[] =
    c.field === "category"
      ? [{ items: CATEGORY_ORDER.map((k) => ({ key: k, label: CATEGORY_NAMES[k], checked: c.values.includes(k) })) }]
      : [
          {
            title: "Your labels",
            items: (world.labels ?? []).map((l) => ({
              key: `label:${l.id}`,
              label: l.name,
              icon: <Tag size={14} style={{ color: l.color }} />,
              checked: c.values.includes(`label:${l.id}`),
            })),
          },
          {
            title: "Auto-Labels",
            items: AUTO_LABEL_ORDER.map((l) => ({
              key: `auto:${l}`,
              label: AUTO_LABELS[l].name,
              icon: <Tag size={14} style={{ color: AUTO_LABELS[l].color }} />,
              checked: c.values.includes(`auto:${l}`),
            })),
          },
        ];

  return (
    <div className="flex items-start gap-2">
      <div className="flex min-w-0 flex-1 flex-wrap items-start gap-2">
        <span className="flex items-center gap-1">
          <select
            aria-label="What to look at"
            className={`${SELECT} w-[118px]`}
            value={c.field}
            onChange={(e) => onChange(withField(c, e.target.value as RuleField))}
          >
            {FIELD_ORDER.map((f) => (
              <option key={f} value={f}>
                {FIELD_NAMES[f]}
              </option>
            ))}
          </select>
          <Hint {...tip} />
          <select
            aria-label="How it matches"
            className={`${SELECT} w-[148px]`}
            value={c.op}
            onChange={(e) => onChange({ ...c, op: e.target.value as RuleCondition["op"] })}
          >
            {opsFor(c.field).map((op) => (
              <option key={op} value={op}>
                {c.field === "attachment" ? (op === "is" ? "is there" : "isn't there") : OP_NAMES[op]}
              </option>
            ))}
          </select>
        </span>
        {isTyped(c.field) && (
          <div className="min-w-0 flex-[1_1_200px]">
            <TypedValues
              label={`${FIELD_NAMES[c.field]} ${OP_NAMES[c.op]}`}
              placeholder={PLACEHOLDERS[c.field] ?? ""}
              values={c.values}
              commas={c.field !== "subject" && c.field !== "body"}
              autoFocus={autoFocus}
              onChange={setValues}
            />
          </div>
        )}
        {(c.field === "category" || c.field === "label") && (
          <div className="min-w-0 flex-[1_1_200px]">
            <PickedValues
              label={c.field === "category" ? "Pick a category" : "Pick a label"}
              values={c.values}
              groups={groups}
              nameOf={(v) => valueText(c.field, v, world.names)}
              onChange={setValues}
            />
          </div>
        )}
      </div>
      <RemoveButton label="Remove this condition" onClick={onRemove} />
    </div>
  );
}

function RemoveButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-label={label}
      data-tip="Remove"
      className="grid size-8 shrink-0 place-items-center rounded-md text-text-2 hover:bg-base-content/10 hover:text-error"
      onClick={onClick}
    >
      <Trash2 size={15} />
    </button>
  );
}

function Toggle({ on, onToggle, children }: { on: boolean; onToggle: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      className={`flex h-8 min-w-0 max-w-full items-center gap-2 rounded-lg border px-3 text-[13px] ${
        on ? "border-primary bg-primary/10 font-medium" : "border-hairline hover:bg-row-hover"
      }`}
      onClick={onToggle}
    >
      {children}
    </button>
  );
}

function Section({
  title,
  htmlFor,
  hint,
  action,
  children,
}: {
  title: string;
  htmlFor?: string;
  hint?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section>
      <div className="mb-1.5 flex min-h-5 items-center gap-1 px-1 text-[13px] font-semibold text-text-2">
        {htmlFor ? <label htmlFor={htmlFor}>{title}</label> : <h3>{title}</h3>}
        {action && <span className="ml-1 font-normal text-base-content">{action}</span>}
        {hint}
      </div>
      {children}
    </section>
  );
}

function Option({
  id,
  label,
  description,
  hint,
  on,
  onToggle,
  children,
}: {
  id: string;
  label: string;
  description: string;
  hint: ReactNode;
  on: boolean;
  onToggle: () => void;
  children?: ReactNode;
}) {
  return (
    <div className="flex items-center gap-4 px-4 py-2.5">
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1 text-[13px] font-medium leading-5">
          <label htmlFor={id}>{label}</label>
          {hint}
        </div>
        <div className="text-xs leading-[18px] text-text-2">{description}</div>
        {children}
      </div>
      <Switch id={id} on={on} onToggle={onToggle} />
    </div>
  );
}

/** What's wrong with the row above, or still missing. */
function Issues({ list }: { list: RuleIssue[] }) {
  return list.map((issue) =>
    issue.kind === "note" ? (
      <p key={issue.text} className="mt-1 flex items-start gap-1.5 text-xs leading-[18px]">
        <Info size={13} className="mt-[3px] shrink-0 text-text-2" />
        {issue.text}
      </p>
    ) : (
      <Problem key={issue.text} text={issue.text} issue />
    ),
  );
}

function Problem({ text, detail, issue }: { text: string; detail?: string; issue?: boolean }) {
  return (
    <p
      role="status"
      data-issue={issue || undefined}
      className="my-1 flex items-start gap-1.5 text-xs leading-[18px] text-error"
    >
      <CircleAlert size={13} className="mt-[3px] shrink-0" />
      <span className="select-text">
        {text}
        {detail && <span className="text-text-2"> {detail}</span>}
      </span>
    </p>
  );
}
