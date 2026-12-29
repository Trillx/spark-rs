import {
  AlarmClock,
  ArrowDownLeft,
  BellOff,
  Check,
  Circle,
  CircleCheck,
  Clock,
  Copy,
  Ellipsis,
  Paperclip,
  Pin,
  Trash2,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { memo, useEffect, useReducer, type MouseEvent } from "react";
import type { Message } from "../types";
import { dragMessage } from "../lib/drag";
import { formatFullDate, formatLater, formatLaterShort, formatListDate } from "../lib/format";
import { reminderText, useReminder } from "../lib/reminders";
import { recipientNames } from "../lib/recipients";
import { ROW_PX, useRowHeight } from "../lib/rowHeight";
import { CODE_FRESH_MS, rowCode } from "../lib/signInCode";
import { hint } from "../lib/shortcuts";
import Avatar from "./Avatar";
import { RowLabels } from "./LabelChip";
import { tipAttrs, tipLabel, type Tip } from "../lib/tooltip";

export interface RowActions {
  open: (id: number) => void;
  /** Ctrl/⌘-click adds the row to the selection or takes it out; Shift-click selects up to it. */
  pick: (id: number, range: boolean) => void;
  done: (m: Message) => void;
  pin: (m: Message) => void;
  snooze: (m: Message) => void;
  aside: (m: Message) => void;
  trash: (m: Message) => void;
  priority: (m: Message) => void;
  read: (m: Message) => void;
  /** Opens the Command Center for this row. */
  more: (m: Message) => void;
  /** Right-click: the email's menu at the pointer, or the selection's if the row is in it. */
  menu: (m: Message, e: MouseEvent<HTMLElement>) => void;
  /** Copies the email's sign-in code (see `rowCode`). */
  copyCode: (m: Message) => void;
}

/**
 * Split-view row, 70px: unread dot, 26px avatar with the
 * account ring, sender / subject / snippet. A compact one is 50px
 * (lib/rowHeight.ts): the snippet follows the subject, in a list with the
 * room for it. A row stands for a conversation:
 * its newest email in the list, with who wrote in it and a count badge.
 * Hover shows a Done circle in the leading column and swaps the date for the
 * row actions. Rows picked for a batch action show a check there instead.
 * The list scrolls the cursor's row into view.
 * A Priority or pinned conversation with unread mail is lit until it's read,
 * with how many are new; it breathes a few times when one arrives.
 * Memoized: most of the list's renders change none of its rows.
 */
export default memo(MessageRow);

/** New emails whose rows have breathed: scrolling or switching lists renders a row anew, but it stays still. */
const breathed = new Set<number>();

function MessageRow({
  message: m,
  count = 1,
  names,
  freshCount = 0,
  freshId,
  selected,
  picked = false,
  actions,
  inPriorityCard = false,
  recipients = false,
}: {
  message: Message;
  /** Emails in its conversation; two or more show a badge. */
  count?: number;
  /** Who wrote in the conversation, in place of the sender. */
  names?: string;
  /** Unread emails in a Priority or pinned conversation (see `freshIn`), and the newest one's id. */
  freshCount?: number;
  freshId?: number;
  selected: boolean;
  /** In the selection for a batch action. */
  picked?: boolean;
  actions: RowActions;
  /** Rows on the peach Priority card hover in its own tint. */
  inPriorityCard?: boolean;
  /** Sent and Drafts rows name who it's to, and show the first recipient's avatar. */
  recipients?: boolean;
}) {
  const height = useRowHeight();
  const compact = height === "compact";
  const done = m.state === "done";
  const deleted = m.state === "deleted";
  const snoozed = m.state === "snoozed";
  /** Back from Snooze since it arrived: it shows when it came back, as it sorts. */
  const returned = m.state === "inbox" && m.returnedAt !== undefined && m.returnedAt > m.timestamp;
  const reminder = useReminder(m);
  /** In the Inbox for a reminder that came due. */
  const reminded = m.reminder !== undefined;
  /** Set aside, since when: Set Aside sorts it there. */
  const aside = !reminded && m.state === "aside" ? m.asideAt : undefined;
  const hover = inPriorityCard ? "hover:bg-priority-line/60" : "hover:bg-row-hover";
  const to = recipients ? recipientNames(m.to) : null;
  const weight = m.unread ? "font-semibold" : "font-medium";
  const fresh = freshId !== undefined && !recipients;
  const freshGlow = m.priority ? "text-priority" : "text-pin";
  const freshText = m.priority ? "text-priority-ink" : "text-pin-ink";
  const code = rowCode(m);
  useCodeExpiry(code ? m.timestamp : undefined);
  const copyCode = code && (
    <button
      data-tip="Copy sign-in code"
      aria-label={`Copy sign-in code ${code}`}
      onClick={(e) => {
        e.stopPropagation();
        actions.copyCode(m);
      }}
      className="flex h-5 shrink-0 items-center gap-1 rounded-md bg-primary/10 px-1.5 text-xs font-semibold tabular-nums text-primary hover:bg-primary/20"
    >
      <Copy size={11} strokeWidth={2.5} />
      {code}
    </button>
  );
  const snippet = m.snippet || "No content";
  const snippetInk = fresh ? "text-base-content/85" : "text-text-2";
  return (
    <div
      role="option"
      data-row={m.id}
      aria-selected={selected || picked}
      onClick={(e) => {
        if (e.ctrlKey || e.metaKey || e.shiftKey) actions.pick(m.id, e.shiftKey);
        else actions.open(m.id);
      }}
      onContextMenu={(e) => actions.menu(m, e)}
      // Onto a sidebar list: a folder, Inbox, Archive, Trash, Spam or Pins.
      onPointerDown={(e) => dragMessage(e, m)}
      style={{ height: ROW_PX[height] }}
      className={`group relative isolate grid cursor-default grid-cols-[28px_26px_minmax(0,1fr)] rounded-lg py-[5px] pr-2.5 ${
        selected || picked ? "bg-row-selected" : hover
      }`}
    >
      {fresh && (
        <span
          key={freshId}
          aria-hidden
          onAnimationEnd={() => breathed.add(freshId)}
          className={`fresh-glow ${freshGlow} ${breathed.has(freshId) ? "" : "fresh-breathe"}`}
        />
      )}
      <span className="flex h-5 items-center justify-center">
        {picked ? (
          <LeadingButton title="Deselect" picked onClick={() => actions.pick(m.id, false)} />
        ) : done ? (
          <LeadingButton title="Move to Inbox" filled onClick={() => actions.done(m)} />
        ) : (
          <>
            {m.unread && (
              <span
                className={`size-2 rounded-full group-hover:hidden ${
                  !fresh ? "bg-primary" : m.priority ? "bg-priority" : "bg-pin"
                }`}
              />
            )}
            <span className="hidden group-hover:contents">
              <LeadingButton title={hint("Done", "done")} onClick={() => actions.done(m)} />
            </span>
          </>
        )}
      </span>
      <span className={done ? "opacity-50" : ""}>
        <Avatar name={to?.first ?? m.from} account={m.account} />
      </span>
      <div className={`@container min-w-0 pl-2.5 ${done ? "text-text-2" : ""}`}>
        <div className="flex h-5 items-center gap-1">
          {to ? (
            <span className="flex min-w-0 items-center gap-1 text-sm leading-5" data-tip={m.to?.join(", ")}>
              <span className={`truncate ${weight}`}>
                {to.shown.length ? `To: ${to.shown.join(", ")}` : <i className="font-normal">No recipients</i>}
              </span>
              {to.more > 0 && <span className="shrink-0 text-[13px] text-text-2">+{to.more}</span>}
            </span>
          ) : (
            <span className={`truncate text-sm leading-5 ${weight}`}>
              {/* Spark's row for a conversation with an auto-draft waiting: "Draft, Dana". */}
              {m.autoDraft !== undefined && <em className="text-error">Draft</em>}
              {m.autoDraft !== undefined && ", "}
              {names ?? m.from}
            </span>
          )}
          <span
            data-tip={
              reminded
                ? `${reminder ? reminderText(reminder) : "Reminder"}. Done takes it out of the Inbox`
                : snoozed
                  ? `Snoozed until ${m.snoozedUntil === undefined ? "someday" : formatLater(m.snoozedUntil)}`
                  : returned
                    ? "Back in the Inbox"
                    : aside !== undefined
                      ? `Set aside ${formatFullDate(aside)}`
                      : undefined
            }
            className={`ml-auto flex shrink-0 items-center gap-1 pl-2 text-[11px] leading-5 group-hover:hidden ${
              snoozed || returned || reminded ? "text-priority-ink" : fresh ? freshText : "text-text-2"
            }`}
          >
            {fresh && (
              <span
                className={`mr-0.5 h-4 rounded-[3px] px-1.5 font-semibold leading-4 text-[#1f1400] ${
                  m.priority ? "bg-priority" : "bg-pin"
                }`}
              >
                {freshCount > 99 ? "99+" : freshCount} new
              </span>
            )}
            {reminded ? (
              <>
                <AlarmClock size={12} />
                {formatListDate(m.reminder!.at)}
              </>
            ) : snoozed ? (
              <>
                <Clock size={12} />
                {m.snoozedUntil === undefined ? "Someday" : formatLaterShort(m.snoozedUntil)}
              </>
            ) : returned ? (
              <>
                <Clock size={12} />
                {formatListDate(m.returnedAt!)}
              </>
            ) : aside !== undefined ? (
              <>
                <ArrowDownLeft size={12} />
                {formatListDate(aside)}
              </>
            ) : (
              formatListDate(m.timestamp)
            )}
          </span>
          <div className="ml-auto hidden shrink-0 items-center gap-0.5 pl-2 group-hover:flex">
            <HoverButton
              title={hint(deleted ? "Delete Forever" : "Move to Trash", "trash")}
              Icon={Trash2}
              onClick={() => actions.trash(m)}
            />
            <HoverButton
              title={hint(m.priority ? "Remove from Priority" : "Mark as Priority", "priority")}
              Icon={Zap}
              active={m.priority}
              activeClass="fill-current text-priority"
              onClick={() => actions.priority(m)}
            />
            <HoverButton
              title={hint(m.unread ? "Mark as Read" : "Mark as Unread", "read")}
              Icon={Circle}
              active={m.unread}
              activeClass="fill-current text-primary"
              onClick={() => actions.read(m)}
            />
            <HoverButton
              title={hint(m.pinned ? "Unpin" : "Pin", "pin")}
              Icon={Pin}
              active={m.pinned}
              activeClass="fill-current text-pin"
              onClick={() => actions.pin(m)}
            />
            <HoverButton
              title={m.state === "aside" ? "Move back to Inbox" : hint("Set Aside", "aside")}
              Icon={ArrowDownLeft}
              onClick={() => actions.aside(m)}
            />
            <HoverButton title={hint("Snooze", "snooze")} Icon={Clock} onClick={() => actions.snooze(m)} />
            <HoverButton title="More actions" Icon={Ellipsis} onClick={() => actions.more(m)} />
          </div>
        </div>
        <div className="flex items-center gap-1 text-[13px] font-medium leading-5">
          {m.priority ? (
            <Zap size={13} className="shrink-0 fill-current text-priority" aria-label="Priority" />
          ) : m.pinned ? (
            <Pin size={13} className="shrink-0 fill-current text-pin" aria-label="Pinned" />
          ) : null}
          <span className="truncate">{m.subject || <i className="font-normal">No subject</i>}</span>
          {count > 1 && (
            <span
              aria-label={`${count} emails`}
              className="h-4 min-w-5 shrink-0 rounded-[3px] bg-chip px-1 text-center text-[11px] font-semibold leading-4 text-text-2"
            >
              {count > 99 ? "99+" : count}
            </span>
          )}
          {/* On a compact row the code takes their place: the subject needs what's left. */}
          {(m.autoLabel || m.labels) && !(compact && code) && <RowLabels auto={m.autoLabel} ids={m.labels} />}
          {m.attachment && <Paperclip size={12} className="shrink-0 rotate-45 text-text-2" aria-label="Has attachment" />}
          {reminder && !reminder.due && (
            <span data-tip={`Reminder: ${reminderText(reminder)}`} className="shrink-0 text-priority">
              <AlarmClock size={12} aria-label="Has a reminder" />
            </span>
          )}
          {m.muted && <BellOff size={12} className="shrink-0 text-text-2" aria-label="Muted" />}
          {compact && (
            // Only what the rest of the line leaves over.
            <span className={`hidden min-w-0 flex-[1_1_0%] truncate pl-1 font-normal @min-[420px]:block ${snippetInk}`}>
              {snippet}
            </span>
          )}
          {compact && copyCode && <span className="ml-auto shrink-0">{copyCode}</span>}
        </div>
        {!compact && (
          <div className="flex items-center gap-1.5 text-[13px] leading-5">
            <span className={`min-w-0 flex-1 truncate ${code ? "text-text-2" : snippetInk}`}>{snippet}</span>
            {copyCode}
          </div>
        )}
      </div>
    </div>
  );
}

/**
 * Renders the row again once the sign-in code of an email that arrived at `arrived` stops being offered (see
 * `rowCode`): the row is memoized, and nothing else about it changes then.
 */
function useCodeExpiry(arrived: number | undefined) {
  const [, expire] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    if (arrived === undefined) return;
    const timer = window.setTimeout(expire, Math.max(0, arrived + CODE_FRESH_MS - Date.now()) + 1000);
    return () => window.clearTimeout(timer);
  }, [arrived]);
}

/** The leading column's Done circle: outline on hover, filled for Done mail; a check for picked rows. */
function LeadingButton({
  title,
  filled = false,
  picked = false,
  onClick,
}: {
  title: Tip;
  filled?: boolean;
  picked?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      {...tipAttrs(title)}
      aria-label={tipLabel(title)}
      onClick={(e) => {
        e.stopPropagation();
        onClick();
      }}
      className={`grid size-[18px] place-items-center rounded-full ${
        filled || picked ? "bg-primary text-primary-content" : "text-text-2 hover:text-primary"
      }`}
    >
      {filled || picked ? <Check size={12} strokeWidth={2.5} /> : <CircleCheck size={18} />}
    </button>
  );
}

function HoverButton({
  title,
  Icon,
  onClick,
  active = false,
  activeClass = "",
}: {
  title: Tip;
  Icon: LucideIcon;
  onClick: () => void;
  active?: boolean;
  activeClass?: string;
}) {
  return (
    <button
      {...tipAttrs(title)}
      aria-label={tipLabel(title)}
      aria-pressed={active || undefined}
      onClick={(e) => {
        e.stopPropagation();
        onClick();
      }}
      className="grid size-5 place-items-center rounded-full text-text-2 hover:bg-base-content/10 hover:text-base-content"
    >
      <Icon size={14} className={active ? activeClass : ""} />
    </button>
  );
}
