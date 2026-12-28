import {
  AlarmClock,
  AppWindow,
  ArrowDownLeft,
  Ban,
  Bell,
  BellOff,
  CalendarClock,
  Check,
  Circle,
  Clock,
  Folder,
  FolderInput,
  FolderPlus,
  FolderSearch,
  Forward,
  Inbox,
  ListFilter,
  MailX,
  Pen,
  Pin,
  Reply,
  ReplyAll,
  Send,
  ShieldCheck,
  Tag,
  ThumbsUp,
  Trash2,
  Zap,
} from "lucide-react";
import type { Label } from "../types";
import type { Menu, MenuEntry } from "./contextMenu";
import type { LabelState } from "./userLabels";

// The right-click menu on emails: which entries it has for the email's state,
// and what they're called. What they do is App's, handed in as `EmailMenuRuns`.

/** What the menu is for. For several emails, a state holds when it does for all of them. */
export interface EmailMenuState {
  /** Rows it acts on: one conversation, or the selection's. */
  count: number;
  /** One email's card in the open conversation, which has others: Trash takes just that one. */
  card?: boolean;
  draft: boolean;
  /** Waiting in the Gatekeeper. */
  waiting: boolean;
  blocked: boolean;
  spam: boolean;
  deleted: boolean;
  done: boolean;
  aside: boolean;
  snoozed: boolean;
  /** Any of them: reading reads them all. */
  unread: boolean;
  pinned: boolean;
  priority: boolean;
  muted: boolean;
  /** It has a reminder. */
  reminded?: boolean;
  /** Sent by the user, who can't be blocked. */
  yours: boolean;
  /** Any came from a mailing list that can be left. */
  canUnsubscribe: boolean;
  /** The sender's domain, if it can be accepted or blocked as a whole. */
  domain?: string;
}

/** What the entries do. One that's left out isn't in the menu. */
export interface EmailMenuRuns {
  reply?: () => void;
  replyAll?: () => void;
  forward?: () => void;
  editDraft?: () => void;
  sendDraft?: () => void;
  accept: () => void;
  acceptAndOpen?: () => void;
  acceptAndDone?: () => void;
  acceptDomain?: () => void;
  block: () => void;
  blockDomain?: () => void;
  done: () => void;
  read: () => void;
  pin: () => void;
  priority: () => void;
  aside: () => void;
  /** The snooze presets, each with its time. */
  snooze: { key: string; label: string; detail: string; run: () => void }[];
  snoozeCustom: () => void;
  snoozeSomeday: () => void;
  unsnooze: () => void;
  remind?: () => void;
  mute?: () => void;
  /** Folders moved to lately. */
  recentFolders: { id: string; label: string; run: () => void }[];
  /** Left out for emails of several accounts, which can't share a folder. */
  newFolder?: () => void;
  /** The Move picker. */
  moreFolders: () => void;
  /** The Label submenu: the user's labels to put on or take off. */
  labels?: Menu;
  /** The rule builder, started from this email. */
  createRule?: () => void;
  notSpam: () => void;
  unsubscribe: () => void;
  popOut?: () => void;
  trash: () => void;
  deleteForever?: () => void;
}

/** An entry if there's something for it to do. */
const when = (run: (() => void) | undefined, entry: Omit<MenuEntry, "run">): MenuEntry[] =>
  run ? [{ ...entry, run }] : [];

export function emailMenu(s: EmailMenuState, run: EmailMenuRuns): Menu {
  const one = s.count === 1;
  const flags: MenuEntry[] = [
    { id: "pin", label: s.pinned ? "Unpin" : "Pin", Icon: Pin, shortcut: "pin", run: run.pin },
    {
      id: "priority",
      label: s.priority ? "Remove from Priority" : "Mark as Priority",
      Icon: Zap,
      shortcut: "priority",
      run: run.priority,
    },
  ];

  // Drafts aren't answered, filed or snoozed: they're finished, sent or thrown away.
  if (s.draft) {
    return groups([
      [
        ...when(run.editDraft, { id: "edit-draft", label: "Edit Draft", Icon: Pen, shortcut: "open" }),
        ...when(run.sendDraft, { id: "send-draft", label: "Send Draft", Icon: Send }),
      ],
      flags,
      [{ id: "trash", label: one ? "Discard Draft" : "Discard Drafts", Icon: Trash2, shortcut: "trash", run: run.trash }],
    ]);
  }

  return groups([
    // A new sender's mail: deciding about them comes first.
    s.waiting || s.blocked
      ? [
          {
            id: "accept-sender",
            label: one ? "Accept Sender" : "Accept Senders",
            Icon: ThumbsUp,
            shortcut: "acceptSender",
            run: run.accept,
          },
          ...(s.waiting
            ? [
                ...when(run.acceptAndOpen, {
                  id: "accept-open",
                  label: "Accept and Open",
                  Icon: ThumbsUp,
                  shortcut: "acceptAndOpen",
                }),
                ...when(run.acceptAndDone, {
                  id: "accept-done",
                  label: "Accept and Done",
                  Icon: ThumbsUp,
                  shortcut: "done",
                }),
              ]
            : []),
          ...(s.domain
            ? when(run.acceptDomain, {
                id: "accept-domain",
                label: `Accept all from ${s.domain}`,
                Icon: ThumbsUp,
                shortcut: "acceptDomain",
              })
            : []),
        ]
      : [],
    [
      ...when(run.reply, { id: "reply", label: "Reply", Icon: Reply, shortcut: "reply" }),
      ...when(run.replyAll, { id: "reply-all", label: "Reply All", Icon: ReplyAll, shortcut: "replyAll" }),
      ...when(run.forward, { id: "forward", label: "Forward", Icon: Forward, shortcut: "forward" }),
    ],
    [
      // One email waiting in the Gatekeeper has Accept and Done instead, which is what E does there.
      ...(s.waiting && run.acceptAndDone
        ? []
        : [
            {
              id: "done",
              label: s.done ? "Move to Inbox" : "Done",
              Icon: s.done ? Inbox : Check,
              shortcut: "done",
              run: run.done,
            } satisfies MenuEntry,
          ]),
      { id: "read", label: s.unread ? "Mark as Read" : "Mark as Unread", Icon: Circle, shortcut: "read", run: run.read },
      ...flags,
      {
        id: "aside",
        label: s.aside ? "Move back to Inbox" : "Set Aside",
        Icon: ArrowDownLeft,
        shortcut: "aside",
        run: run.aside,
      },
    ],
    [
      { id: "snooze", label: "Snooze", Icon: Clock, shortcut: "snooze", children: snoozeMenu(s, run) },
      ...when(run.remind, {
        id: "remind",
        label: s.reminded ? "Change Reminder…" : "Remind Me…",
        Icon: AlarmClock,
        shortcut: "remind",
      }),
      ...when(run.mute, {
        id: "mute",
        label: s.muted ? "Unmute Conversation" : "Mute Conversation",
        Icon: s.muted ? Bell : BellOff,
      }),
      run.newFolder
        ? { id: "move", label: "Move to Folder", Icon: FolderInput, shortcut: "move", children: folderMenu(run) }
        : { id: "move", label: "Move to Folder…", Icon: FolderInput, shortcut: "move", run: run.moreFolders },
      ...(run.labels ? [{ id: "label", label: "Label", Icon: Tag, children: run.labels }] : []),
      ...when(run.createRule, { id: "create-rule", label: "Create Rule from This Email…", Icon: ListFilter }),
    ],
    [
      ...(s.blocked || s.yours
        ? []
        : [
            {
              id: "block-sender",
              label: one ? "Block Sender" : "Block Senders",
              Icon: Ban,
              shortcut: one ? "blockSender" : undefined,
              danger: true,
              run: run.block,
            } satisfies MenuEntry,
          ]),
      ...(s.waiting && s.domain
        ? when(run.blockDomain, {
            id: "block-domain",
            label: `Block all from ${s.domain}`,
            Icon: Ban,
            shortcut: "blockDomain",
            danger: true,
          })
        : []),
      ...(s.canUnsubscribe ? [{ id: "unsubscribe", label: "Unsubscribe", Icon: MailX, run: run.unsubscribe }] : []),
      ...(s.spam ? [{ id: "not-spam", label: "Not Spam", Icon: ShieldCheck, run: run.notSpam }] : []),
    ],
    when(run.popOut, { id: "pop-out", label: "Open in a New Window", Icon: AppWindow, shortcut: "openInNewWindow" }),
    [
      {
        id: "trash",
        label: s.card
          ? s.deleted
            ? "Delete This Email Forever"
            : "Move This Email to Trash"
          : s.deleted
            ? "Delete Forever"
            : "Move to Trash",
        Icon: Trash2,
        // The key takes the whole conversation.
        shortcut: s.card ? undefined : "trash",
        danger: s.deleted,
        run: run.trash,
      },
      ...(s.spam && !s.deleted
        ? when(run.deleteForever, { id: "delete-forever", label: "Delete Forever", Icon: Trash2, danger: true })
        : []),
    ],
  ]);
}

function snoozeMenu(s: EmailMenuState, run: EmailMenuRuns): Menu {
  return groups([
    s.snoozed ? [{ id: "unsnooze", label: "Discard Snooze", run: run.unsnooze }] : [],
    run.snooze.map(({ key, label, detail, run }) => ({ id: key, label, detail, run })),
    [
      { id: "someday", label: "Someday", run: run.snoozeSomeday },
      { id: "custom", label: "Pick a time…", run: run.snoozeCustom },
    ],
  ]);
}

function folderMenu(run: EmailMenuRuns): Menu {
  return groups([
    run.recentFolders.map(({ id, label, run }) => ({ id, label, Icon: Folder, run })),
    [
      ...when(run.newFolder, { id: "new-folder", label: "New Folder…", Icon: FolderPlus }),
      { id: "more-folders", label: "More folders…", Icon: FolderSearch, run: run.moreFolders },
    ],
  ]);
}

/** How many labels the Label submenu lists; the picker has them all. */
export const MENU_LABELS = 12;

/**
 * The Label submenu: the first of the user's labels to put on or take off (those that are on, whatever their
 * place), and the picker, which finds the rest and makes new ones.
 */
export function labelMenu(
  labels: readonly Label[],
  states: ReadonlyMap<number, LabelState>,
  toggle: (label: Label, on: boolean) => void,
  openPicker: () => void,
): Menu {
  const state = (l: Label) => states.get(l.id) ?? "off";
  const shown = new Set(
    [...labels.filter((l) => state(l) !== "off"), ...labels.filter((l) => state(l) === "off")].slice(0, MENU_LABELS),
  );
  return groups([
    labels
      .filter((l) => shown.has(l))
      .map((l) => ({
        id: `label-${l.id}`,
        label: l.name,
        color: l.color,
        checked: state(l) === "mixed" ? "mixed" : state(l) === "on",
        run: () => toggle(l, state(l) !== "on"),
      })),
    [{ id: "pick-label", label: labels.length > shown.size ? "New or more labels…" : "New Label…", Icon: Tag, shortcut: "label", run: openPicker }],
  ]);
}

/** Send Later's queue: what its rows' buttons do. */
export function scheduledMenu(run: { edit: () => void; sendNow: () => void; reschedule: () => void; cancel: () => void }): Menu {
  return [
    [
      { id: "edit", label: "Edit", Icon: Pen, run: run.edit },
      { id: "send-now", label: "Send Now", Icon: Send, run: run.sendNow },
      { id: "reschedule", label: "Change the Time…", Icon: CalendarClock, run: run.reschedule },
    ],
    [{ id: "cancel", label: "Don't Send (Keep in Drafts)", Icon: Trash2, run: run.cancel }],
  ];
}

/** Reminders: `open` once the email is found, `done` once it brought the email back. */
export function reminderMenu(run: { open?: () => void; done?: () => void; change: () => void; remove: () => void }): Menu {
  return groups([
    [
      ...when(run.open, { id: "open", label: "Open Email", Icon: Inbox }),
      ...when(run.done, { id: "done", label: "Done", Icon: Check }),
    ],
    [{ id: "change", label: "Change the Time…", Icon: CalendarClock, run: run.change }],
    [{ id: "remove", label: "Remove the Reminder", Icon: Trash2, run: run.remove }],
  ]);
}

/** Without the groups that came out empty, so no line has nothing on one side. */
function groups(menu: Menu): Menu {
  return menu.filter((group) => group.length > 0);
}
