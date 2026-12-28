import { createContext, useContext } from "react";
import type { Message, ReminderView } from "../types";
import type { Conversations } from "./conversation";
import { formatLater, laterTime, presetOf, type Later } from "./format";

/** The reminder on each email's conversation, by email id: to come, or due. For rows and the thread header. */
export type ReminderIndex = ReadonlyMap<number, ReminderView>;

export const RemindersContext = createContext<ReminderIndex>(new Map());

export function useReminder(m: Message) {
  return useContext(RemindersContext).get(m.id);
}

/** `reminders` come soonest first; a conversation shows its first. */
export function indexReminders(reminders: ReminderView[], conversations: Conversations): ReminderIndex {
  const index = new Map<number, ReminderView>();
  for (const r of reminders) {
    if (r.message === undefined) continue;
    for (const { id } of conversations.get(r.message) ?? [{ id: r.message }]) if (!index.has(id)) index.set(id, r);
  }
  return index;
}

/** When a reminder comes and what stops it: "Tomorrow, 9:00 AM, unless you reply"; why it's here once it's due. */
export function reminderText(r: ReminderView) {
  if (r.due) {
    if (!r.ifNoReply) return "Reminder";
    return r.onReceived ? "You haven't replied" : "No reply yet";
  }
  const condition = r.ifNoReply ? (r.onReceived ? ", unless you reply" : ", if nobody replies") : "";
  return `${formatLater(r.remindAt)}${condition}`;
}

type DraftReminder = Later & { ifNoReply: boolean };

/**
 * A draft's reminder for an email that goes out at `sendAt`: one that would come before then moves after it, a
 * preset to the same one counted from there, a picked time to the next day it's that late.
 */
export function remindAfter(remind: DraftReminder, sendAt: number): DraftReminder {
  if (remind.at > sendAt) return remind;
  if (remind.key !== "custom") return { ...remind, at: laterTime(presetOf(remind.key), sendAt) };
  const at = new Date(remind.at);
  while (at.getTime() <= sendAt) at.setDate(at.getDate() + 1);
  return { ...remind, at: at.getTime() };
}
