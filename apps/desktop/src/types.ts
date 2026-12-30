import type { Later } from "./lib/format";

// Mirrors the serde types on the Rust side (camelCase JSON).

export type AccountId = number;
export type AccountKind = "gmail" | "microsoft" | "imap";
export type SyncState = "idle" | "syncing" | "error";

export interface SyncStatus {
  status: SyncState;
  message?: string;
  /** Unix ms of the last finished sync. */
  lastSync?: number;
  /** It failed on a server certificate the user may trust. */
  certificate?: Untrusted;
}

/** A server certificate the system doesn't trust (an IMAP account's IMAP or SMTP server). */
export interface Untrusted {
  service: "imap" | "smtp";
  host: string;
  /** SHA-256, as colon-separated hex pairs; trusting the certificate records it. */
  fingerprint: string;
  /** Why the system refused it; it finishes "…isn't trusted: ". */
  reason: string;
}

/** How some commands fail: the message, and the certificate if that's what it was. */
export interface Failure {
  message: string;
  certificate?: Untrusted;
}

export interface AccountView {
  id: AccountId;
  kind: AccountKind;
  email: string;
  /** The user's own name, used in From. */
  name: string;
  /** Short label shown in the sidebar, e.g. "Work". */
  label: string;
  /** Hex color, e.g. "#0ea5e9". Applied with inline styles. */
  color: string;
  /** "Gmail", "Microsoft 365" or "IMAP". */
  provider: string;
  /** With a password, or in the browser at Google or Microsoft. */
  signIn: "password" | "google" | "microsoft";
  /** The built-in demo accounts, shown while no real account exists. */
  demo: boolean;
  sync: SyncStatus;
  /** The server has inbox mail older than what's synced. */
  hasOlder: boolean;
}

export type Category = "people" | "notifications" | "newsletters";

/** Settings → About, also used for the sidebar's update dot. */
export interface UpdatesView {
  version: string;
  build: number | null;
  commit: string | null;
  canUpdate: boolean;
  checking: boolean;
  installing: boolean;
  checkedAt: number | null;
  available: {
    build: number;
    behind: { count: number; estimated: boolean; commits: { sha: string; subject: string }[] };
  } | null;
  error: string | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}
/**
 * `done` is Spark's Done (archive); `aside` is Set Aside; `filed` lives in
 * another server folder (Sent, Spam, or one of the user's folders or labels).
 */
export type MessageState = "inbox" | "done" | "snoozed" | "aside" | "deleted" | "blocked" | "filed";

export interface Message {
  id: number;
  account: AccountId;
  category: Category;
  state: MessageState;
  unread: boolean;
  pinned: boolean;
  priority: boolean;
  /** From a sender not yet accepted through the Gatekeeper. */
  screening: boolean;
  /** When a snoozed message comes back, in Unix milliseconds. */
  snoozedUntil?: number;
  from: string;
  address: string;
  /** Reply-To header recipients; absent or empty falls back to From. */
  replyTo?: string[];
  /** Who it's to, e.g. "Ana Ruiz <ana@x.com>"; Sent and Drafts show them instead of the sender. */
  to?: string[];
  /** When the message arrived, in Unix milliseconds. */
  timestamp: number;
  subject: string;
  snippet: string;
  /** Demo messages only; real ones load through `getMessageContent`. */
  body?: string[];
  attachment?: string;
  /** Ids of the server folders that hold it (a Gmail message can be in several). */
  folders?: number[];
  /** The folder it was filed in, while `state` is `filed`. */
  folder?: number;
  /** Messages of one conversation share it; without one, a message is a conversation of its own. */
  conversation?: number;
  /** When it came back from Snooze or Set Aside: the Inbox sorts it there, at the top. */
  returnedAt?: number;
  /** While it's set aside, since when; absent for mail set aside before that was kept. */
  asideAt?: number;
  /** Its conversation is muted: new mail in it doesn't notify. */
  muted?: boolean;
  /** A reminder that came due on it (`at`): it's in the Inbox until Done. */
  reminder?: { id: number; at: number };
  /** The calendar invite it carries, by kind, for the Invitations and Responses cards. */
  inviteKind?: "invitation" | "reply" | "cancellation" | "proposal";
  /** The Auto-Label inbox automation gave it, or the user chose. */
  autoLabel?: AutoLabel;
  /** The user's own labels on it, by id, in the order the user made them. */
  labels?: number[];
  /** The draft inbox automation wrote in reply to it, by id. */
  autoDraft?: number;
  /**
   * How many times its content was filled in after it was stored: its body (older mail comes without one), or files
   * and an invite the server couldn't give then. A body read before, and what searches found, are out of date when
   * it moves. None is 0.
   */
  contentRev?: number;
  /**
   * Whether its List-Unsubscribe header gives a way to leave the list; absent when that isn't known (mail stored
   * before it was kept, or from Microsoft 365). See `canUnsubscribe`.
   */
  unsubscribe?: boolean;
  /** The one-time code it carries for signing in, as the user would type it ("482913"). See `lib/signInCode`. */
  signInCode?: string;
}

/** One of the user's own labels (Label in the store's labels.rs). */
export interface Label {
  id: number;
  name: string;
  /** "#rrggbb" */
  color: string;
  /** What mail it's for, in the user's words: AI goes by it. */
  description: string;
  /** AI puts it on new mail that fits the description. */
  ai: boolean;
}

/** Spark's Auto-Labels (AutoLabel in the store's automation.rs). */
export type AutoLabel =
  | "toRespond"
  | "fyi"
  | "comment"
  | "notification"
  | "meetingUpdate"
  | "actioned"
  | "marketing"
  | "news";

/** How far a read of the message list got, to ask `messageChanges` from. Only the app's backend reads it. */
export interface MessageMark {
  log: number;
  seq: number;
  elsewhere: number;
}

/**
 * What changed in the message list since a mark: the changed messages that are listed, and the ids of those no
 * longer listed. `full` when `messages` is every message instead: the first time, in the demo, and when the store
 * can't tell what changed (after a restart, or spark-cli wrote).
 */
export interface MessageChanges {
  full: boolean;
  messages: Message[];
  gone?: number[];
  /** What to ask from next time; absent in the demo. */
  mark?: MessageMark;
  /** Every reply on its way out or sent lately, read with the messages; absent when there are none. */
  sending?: SendingView[];
}

/** A reply its conversation shows before its copy in Sent is stored (see `lib/sending`). */
export interface SendingView {
  /** Its outbox id. */
  id: number;
  /** As its conversation shows it; it isn't stored, so its id is 0. */
  message: Message;
  /** The server took it. */
  sent?: boolean;
  /** Why it couldn't be sent yet, when its last try failed; it's tried again. */
  failed?: string;
  /** The id of its copy, once stored. */
  stored?: number;
}

/** Mail scheduled with Send Later, or that couldn't be sent yet; `id` is its outbox id. */
export interface ScheduledView {
  id: number;
  account: AccountId;
  to: string;
  subject: string;
  snippet: string;
  /** When it's sent, or tried again if it `failed`. */
  sendAt: number;
  /** Why its last try failed on the network: it's still queued, and tried again. */
  failed?: string;
  /** A try of it is under way. */
  sending?: boolean;
}

/** What came of a change asked of a queued send, once a try of it under way was over. */
export type QueuedChange =
  | { status: "takenBack"; draftId: number }
  | { status: "moved" }
  | { status: "sent" }
  /** The server refused it for good first: it's back in Drafts (as `draftId`, unless it couldn't be read). */
  | { status: "failed"; draftId?: number }
  /** It's no longer queued: taken back already. */
  | { status: "gone" };

/** A "Remind me" on a conversation: still to come, or `due` and back in the Inbox. */
export interface ReminderView {
  id: number;
  account: AccountId;
  to: string;
  subject: string;
  remindAt: number;
  /** Only if nobody answers first; with `onReceived`, if you don't. */
  ifNoReply: boolean;
  due: boolean;
  /** The email it's about, once it's found; it comes back as this. */
  message?: number;
  /** It's about an email you received, from `to`. */
  onReceived: boolean;
}

/** What a change to reminders did, for its undo; the app side's own. */
export type ReminderChange = { readonly undo: "reminders" };

/** The Gatekeeper's decision about a sender or a whole domain, for every account. */
export type SenderDecision = "accepted" | "blocked";

/** Who a decision is about: one address, or everyone at a domain. */
export type Screen = { sender: string } | { domain: string };

/** A decision to make, or (`null`) to forget, making the sender new again. */
export interface SenderChange {
  screen: Screen;
  decision: SenderDecision | null;
}

/** What's decided about an address and its domain; its own decision wins. */
export interface SenderStatus {
  sender: SenderDecision | null;
  domain: SenderDecision | null;
  /** A free mail provider's (gmail.com…): it can't be decided as a whole. */
  publicDomain: boolean;
}

/** What `prioritizeSenders` changed: these senders and emails go back to `priority`. */
export interface PriorityUndo {
  senders: string[];
  messages: number[];
  priority: boolean;
}

/** Where new senders wait: New Senders above the Inbox, in the Inbox asking when opened, or nowhere. */
export type GatekeeperMode = "beforeInbox" | "insideInbox" | "off";

/** How Unsubscribe went: done by the list's one-click link, an email sent to the list, or a page to finish on. */
export type Unsubscribed = { kind: "done" } | { kind: "email"; to: string } | { kind: "page"; url: string };

/** What a server folder is for. User folders and labels have none. */
export type FolderRole = "sent" | "drafts" | "archive" | "trash" | "spam" | "flagged" | "blocked";

/** A server folder or label of one account. */
export interface FolderView {
  id: number;
  account: AccountId;
  name: string;
  parent?: number;
  role?: FolderRole;
  /** False for folders that only hold other folders. */
  selectable: boolean;
  /** Its messages have been synced at least once. */
  synced: boolean;
  /** It has messages older than the ones synced. */
  hasOlder: boolean;
  /**
   * The user's label (`Label.id`) this Gmail label is. It's listed under Labels, so it's left out wherever
   * folders are listed or chosen.
   */
  label?: number;
}

/** Which new mail shows a notification. `people` is Spark's smart notifications. */
export type NotifyFor = "people" | "all" | "priority" | "off";

/** What copying an email's sign-in code does to it: nothing, mark its conversation read, or mark it Done. */
export type AfterCodeCopy = "keep" | "read" | "done";

/** What the app icon's badge counts: unread conversations in the Inbox, all of them, or nothing. */
export type BadgeCount = "new" | "inbox" | "off";

/** Someone to suggest in a recipient field or an @mention. */
export interface Contact {
  /** "" when their mail gave no name. */
  name: string;
  address: string;
}

/** Settings → Notifications and Composer. */
export interface Prefs {
  notify: NotifyFor;
  notifyInFront: boolean;
  /** Windows' New Mail sound with each notification. */
  sound: boolean;
  /** A notification when snoozed mail comes back. */
  snoozeAlert: boolean;
  /** New mail with a sign-in code notifies, with a button that copies it, even from senders `notify` leaves out. */
  codeAlerts: boolean;
  /** What copying a sign-in code does to its email. */
  afterCodeCopy: AfterCodeCopy;
  badge: BadgeCount;
  /** Accounts the badge leaves out. */
  badgeExcluded: AccountId[];
  /** Closing the window leaves the app running in the notification area. */
  keepRunning: boolean;
  /** Start in the background when the user signs in to Windows. */
  openAtLogin: boolean;
  /** A notification at each event's alert time. */
  eventAlerts: boolean;
  /** The meeting pop-up before each meeting. */
  meetingPopup: boolean;
  /** How many minutes before a meeting the pop-up shows: 0 (as it starts), 1, 2, 3, 5, 10 or 15. */
  meetingPopupMinutes: number;
  /** Leave events with no one else and no call out of the pop-up. */
  meetingPopupGuestsOnly: boolean;
  /** A chime as a meeting appears in the pop-up. */
  meetingPopupSound: boolean;
  /** How long a new event lasts, in minutes: 15, 30, 45, 60, 90 or 120. */
  eventMinutes: number;
  /** A new event's alert, in minutes before it starts; null for none. */
  eventAlert: number | null;
  /** A new all-day event's alert, in minutes before the midnight it starts (720: noon the day before); null for none. */
  allDayAlert: number | null;
  /** Suggest people from the user's mail while they type in To, Cc and Bcc. */
  suggestRecipients: boolean;
  /** Spark's Auto-download attachments: an email's files are fetched as it's opened. */
  autoDownloadAttachments: boolean;
  /** How often an inbox that can't be told of new mail (Microsoft 365's, IMAP's while IDLE is down) is checked, in seconds: 10, 30, 60, 120 or 300. */
  checkMailSeconds: number;
  /** How long Undo can stop a message after Send, in seconds. */
  undoSendSeconds: number;
  /** Replies start with "Mark as Done after sending" on. */
  sendAndDone: boolean;
  /** Spark's Attachments with Replies: whether a reply takes the original's files. */
  replyAttachments: "never" | "ask" | "always";
  /** Addresses every new message from an account gets in Cc and Bcc, by account id. */
  autoCc: Record<string, string>;
  autoBcc: Record<string, string>;
}

/** What agents may do in an account; each level includes the ones before. */
export type AgentAccess = "none" | "read" | "triage" | "send";

/** Settings → Agents. */
export interface AgentsView {
  accounts: { id: AccountId; email: string; label: string; color: string; access: AgentAccess }[];
  /** spark-cli beside the app, which agents run; null if it's missing. */
  cli: string | null;
  /** This computer's name. */
  computer: string;
}

/** Settings → Your server. */
export interface ServerView {
  /** Null without a server. */
  address: string | null;
  /** "failing" is tried again; "removed" needs a new code. */
  is: "off" | "connecting" | "connected" | "failing" | "removed";
  problem: string | null;
  /** When it last answered (Unix ms), if it did since the app started. */
  last: number | null;
}

/** What the assistant may do with a tool of another app. */
export type ToolRule = "allow" | "ask" | "off";

/** Another app connected for the assistant, in Settings → Connections. */
export interface ConnectionSummary {
  id: number;
  name: string;
  /** Its host. */
  address: string;
  /** It wants the user to sign in (again). */
  signedOut: boolean;
  /** Why its tools couldn't be read. */
  problem: string | null;
  tools: number;
  /** How many of them aren't off. */
  on: number;
}

export interface ConnectionTool {
  name: string;
  title: string;
  does: string;
  /** It only looks something up. */
  looks: boolean;
  /** Its own rule; null when it's as the others of its kind. */
  rule: ToolRule | null;
}

export interface ConnectionView extends ConnectionSummary {
  lookups: ToolRule;
  changes: ToolRule;
  /** Signed in to with a key the user pasted. */
  pasted: boolean;
  list: ConnectionTool[];
}

export interface ConnectionChange {
  name?: string;
  lookups?: ToolRule;
  changes?: ToolRule;
  tool?: { name: string; rule: ToolRule | null };
}

/** What connecting or signing in began: `signIn` is the app's own page for it, if there's one to go to. */
export interface ConnectionBegun {
  id: number;
  signIn?: string;
}

/** Something an agent did, from spark-rs's record of them (Settings → Agents → Agent activity). */
export interface AgentActivity {
  id: number;
  /** Unix ms. */
  at: number;
  agent: string;
  /** What it did, e.g. "archived “Quote”"; for a failure, what it tried. */
  summary: string;
  /** Why it failed or wasn't allowed. */
  detail: string | null;
  result: "success" | "error" | "blocked";
  canUndo: boolean;
  undone: boolean;
}

/** An agent's email waits in the outbox until `sendAt` (Unix ms). */
export interface AgentSendingEvent {
  id: number;
  agent: string;
  to: string;
  subject: string;
  sendAt: number;
}

/** `folder` files the message in that folder of its own account, setting `state` to `filed`. */
export type MessagePatch = Partial<
  Pick<Message, "state" | "unread" | "pinned" | "priority" | "snoozedUntil" | "folder" | "returnedAt" | "asideAt">
>;

export interface MessageContent {
  /** Plain-text paragraphs, always present (derived from the HTML if needed). */
  text: string[];
  /** The email's own HTML. Untrusted: only ever rendered in the sandboxed frame. */
  html: string | null;
  /** Display strings, e.g. "Ana Ruiz <ana@x.com>". */
  to: string[];
  cc: string[];
  replyTo?: string[];
  attachments: Attachment[];
  /** The calendar invite it carries; the thread shows it in place of the body. */
  invite?: InviteCard;
}

/** What an invite email's calendar part is for (its METHOD). `event` is one to look at (PUBLISH). */
export type InviteKind = "invitation" | "reply" | "cancellation" | "proposal" | "event";
export type InviteAnswer = "accepted" | "tentative" | "declined";

export interface InvitePerson {
  /** Their name, else the address. */
  name: string;
  address: string;
  /** Absent until they answer. */
  answer?: InviteAnswer;
}

export interface InviteCard {
  kind: InviteKind;
  summary: string;
  /** Unix ms. All-day and floating times are the times as written, read as UTC. */
  start: number;
  end?: number;
  allDay: boolean;
  /** No time zone: shown as written, wherever the reader is. */
  floating: boolean;
  /** A recurring event; answering answers the series. */
  repeats: boolean;
  location?: string;
  description?: string;
  /** A video call to join. */
  callLink?: string;
  organizer?: InvitePerson;
  /** Everyone else invited, the user included. */
  attendees: InvitePerson[];
  canceled: boolean;
  /** The user's answer: sent from here, else what the invitation records. */
  answer?: InviteAnswer;
  /** Someone else's invitation, still on. */
  canAnswer: boolean;
}

/** Whether an account's calendar can show: `signIn` means its sign-in lacks calendar permission; `unsupported` is Gmail and IMAP for now. */
export type CalendarStatus = "ready" | "signIn" | "unsupported" | "error";

export interface CalendarAccountState {
  account: AccountId;
  status: CalendarStatus;
  /** Why, for `error`. */
  message?: string;
}

/** One calendar of an account. */
export interface CalendarInfo {
  id: number;
  account: AccountId;
  name: string;
  /** Hex color, e.g. "#0ea5e9". Applied with inline styles. */
  color: string;
  isDefault: boolean;
  /** The user's own, where they can make and change events; not someone else's shared with them. */
  own: boolean;
}

export interface CalendarList {
  calendars: CalendarInfo[];
  /** Every account, in order, with whether its calendar can show. */
  accounts: CalendarAccountState[];
}

/** The user's answer to an event; `organizer` for their own events, `none` before they answer. */
export type EventResponse = "organizer" | "accepted" | "tentative" | "declined" | "none";

export interface CalendarEvent {
  id: number;
  calendar: number;
  account: AccountId;
  title: string;
  /** Unix ms; [start, end). All-day events give their days as written, read as UTC midnights. */
  start: number;
  end: number;
  allDay: boolean;
  location?: string;
  /** A video call to join (Teams, Meet, Zoom, …). */
  callLink?: string;
  /** The description, as plain text. */
  notes?: string;
  /** The event in Outlook on the web, or in Google Calendar. */
  webLink?: string;
  organizer?: InvitePerson;
  /** Everyone else invited, rooms left out. */
  attendees: InvitePerson[];
  response: EventResponse;
  canceled: boolean;
  /** An occurrence of a recurring event. */
  repeats: boolean;
  showAs: "free" | "tentative" | "busy" | "oof" | "workingElsewhere" | "unknown";
  private: boolean;
  /**
   * The calendar reminds the user this many minutes before the start (0: as it starts); absent for no reminder.
   * All-day events count back from the midnight their day starts.
   */
  reminder?: number;
  /** The repeating event an occurrence is of, for a change to all of them. */
  series?: string;
  /** A Teams or Meet call the calendar made for it (`callLink` is its link). */
  onlineMeeting: boolean;
}

/** An event as the editor saves it: all of what it says. Mirrors `EventDraft` on the Rust side. */
export interface EventDraft {
  /** The calendar a new event goes in. */
  calendar: number;
  title: string;
  /** As `CalendarEvent`'s. */
  start: number;
  end: number;
  allDay: boolean;
  location: string;
  notes: string;
  /** Everyone invited, besides the user. */
  attendees: { name: string; address: string }[];
  /** As `CalendarEvent.reminder`; null for none. */
  reminder: number | null;
  showAs: CalendarEvent["showAs"];
  /** With the calendar's own video call: Teams in Microsoft 365, Meet in Google. */
  teams: boolean;
  /** Private: people who share the calendar see only "Busy". The editor keeps it as it is. */
  private: boolean;
  /** How it repeats; null if it doesn't. */
  repeat: Repeat | null;
}

/** How an event repeats, as Microsoft 365 keeps it. Mirrors `Repeat` on the Rust side (recurrence.rs). */
export interface Repeat {
  every: "day" | "week" | "month" | "year";
  /** Every this many days, weeks, months or years: 1 to 999. */
  interval: number;
  /** Weekly, its days (0 Sunday … 6); monthly or yearly "on the second Tuesday", that one day. */
  weekdays: number[];
  /** Monthly or yearly "on the …" week: 1 to 4, or 5 for the last; absent: on a day of the month. */
  nth?: number;
  /** Monthly or yearly on a date: its day of the month. */
  day?: number;
  /** Yearly: its month, 1 to 12. */
  month?: number;
  ends: { kind: "never" } | { kind: "after"; times: number } | { kind: "on"; date: string };
}

/** Which occurrences of a repeating event a change is for: that one, all of them, or it and those after. */
export type EventScope = "one" | "all" | "future";

/** A meeting in the pop-up (src-tauri/src/meetings.rs). */
export interface PopupMeeting {
  /** The event's; negative for the sample from Settings. */
  id: number;
  title: string;
  /** Unix ms. */
  start: number;
  end: number;
  callLink?: string;
  /** Who's in it besides the user, the organizer first. */
  people: InvitePerson[];
  /** Joined from the pop-up: the card stays, with Open meeting instead of Join. */
  joined: boolean;
}

/** The images an email's HTML embeds (`cid:` URLs): data URLs by Content-ID, lowercase without angle brackets. */
export type InlineImages = Record<string, string>;

export interface Attachment {
  name: string;
  /** e.g. "application/pdf"; empty when unknown. */
  mime: string;
  /** Bytes; 0 when unknown. */
  size: number;
}

/** A file picked or dropped to attach. */
export interface LocalFile {
  path: string;
  name: string;
  size: number;
}

/** A file on an outgoing message. Mirrors `OutgoingAttachment` on the Rust side. */
export type OutgoingAttachment =
  | { kind: "file"; path: string; name: string; size: number }
  /** Attachment `index` of a stored message, fetched from the server when sending (forwards). */
  | { kind: "message"; message: number; index: number; name: string; size: number };

export interface OutgoingDraft {
  account: AccountId;
  /** Comma- or semicolon-separated "Name <addr>" or bare addresses. */
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  /** Plain text: as typed, or the text of `bodyHtml`. */
  body: string;
  /** The body from the rich editor, as HTML; absent for plain text. */
  bodyHtml?: string;
  /** The message being replied to, so the reply is threaded. */
  replyTo?: number;
  /** Unix ms: the end of the undo window for a normal send, or the Send Later time. */
  sendAt: number;
  /** The chosen schedule while editing; saving keeps sendAt at zero. */
  sendLater?: Later;
  attachments: OutgoingAttachment[];
  /** The saved draft this was opened from or saved as; sending deletes it. */
  draftId?: number;
  /** Threading for a reply whose original isn't stored (a draft from the server). */
  inReplyTo?: string;
  references?: string;
  /** The signature below the body, as HTML; absent sends without one. */
  signature?: string;
  /** The saved signature it started as; sending makes it the address's most recent. */
  signatureId?: number;
  /** A forward's original, below the signature. Plain text. */
  quote?: string;
  /** "Remind me", set once it's sent. */
  remind?: { at: number; ifNoReply: boolean };
}

/** A saved signature. Mirrors `Signature` on the Rust side. */
export interface Signature {
  id: number;
  /** Cleaned HTML. */
  html: string;
  /** As plain text, line by line; empty for one that's only an image. */
  text: string;
}

/** A saved template. Mirrors `Template` on the Rust side. */
export interface Template {
  id: number;
  name: string;
  /** Can be empty. */
  subject: string;
  /** Cleaned HTML, placeholders kept. */
  html: string;
  /** The body as plain text. */
  text: string;
  /** When it was last applied (Unix ms). */
  usedAt?: number;
}

/** Which signature an address starts new mail with. */
export type DefaultSignature = { type: "mostRecent" } | { type: "none" } | { type: "custom"; id: number };

export interface SignaturesView {
  /** Oldest first. */
  signatures: Signature[];
  /** Each sending address's default, in account order. */
  defaults: { mailbox: string; signature: DefaultSignature }[];
}

/** Payload of the `sync-status` event. */
export interface SyncStatusEvent extends SyncStatus {
  account: AccountId;
}

/** Payload of the `send-status` event; `id` is the outbox id `sendMessage` returned. */
export interface SendStatusEvent {
  id: number;
  /** The account it was sent from. */
  account: AccountId;
  /** The exact failed email recovered in Drafts, also for agent sends. */
  draftId?: number;
  /**
   * "retrying": it failed on the network and is queued again, which the Scheduled list shows; "trying": such a send
   * is tried again.
   */
  status: "sent" | "failed" | "retrying" | "trying";
  message?: string;
  /** It failed on the SMTP server's certificate, which the user may trust. */
  certificate?: Untrusted;
  /** It kept failing on the network, but is still queued and tried; it's not in Drafts. */
  queued?: boolean;
}
