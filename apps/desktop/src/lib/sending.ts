import type { AccountView, Message, OutgoingDraft, SendingView } from "../types";

// A reply shows in its conversation the moment it's sent: gray while it can still be undone and
// until the server takes it, then as any other email. The copy the server files in Sent comes back
// with a sync seconds later and takes its place, in the same card, so nothing moves or reloads.
//
// What's on its way out is the outbox's to say (`SendingView`, read together with the messages, so
// an email is never both there and stored). This window's own sends don't wait for it: they're
// here from the click on, and matched with their row once queued. Only type imports, so `npm test`
// can run it outside the app (see sending.test.ts).

/** An email on its way out, or sent while the app runs. */
export interface Sending {
  /** Its card's id: negative, unlike any stored message's, and its own for as long as the app runs. */
  card: number;
  /** Its outbox id, once it's queued. */
  id?: number;
  /** As its conversation shows it. */
  message: Message;
  /** Sent in this window, which brings its card into view. */
  own: boolean;
  /** The server took it. */
  sent: boolean;
  /** Why its last try failed; it's still queued, and tried again. */
  failed?: string;
  /** The id of its copy in Sent, once stored: that shows in its card. */
  stored?: number;
}

/** A message as a conversation shows it: stored, or on its way out. */
export interface ShownMessage extends Message {
  /** The card it's in, if that isn't its own (`cardOf`): one it was in while it was being sent. */
  card?: number;
  /** On its way out, or sent and not stored yet: there's no email here to act on. */
  sending?: Pick<Sending, "own" | "sent" | "failed">;
}

/** What tells a message's card from the others in its conversation. */
export const cardOf = (m: ShownMessage) => m.card ?? m.id;

/** Reply and forward prefixes in the languages mail clients write them in, and "[list]" tags. */
const PREFIX = /^\s*(?:\[[^\]]*\]|(?:re|fwd?|aw|wg|sv|vs|antw|tr|rv|ref|odp|enc|res)\s*(?:\[\d*\]|\(\d*\))?\s*[:：])/i;

/** What a subject is about, as the store has it (`topic` in conversations.rs). */
function topic(subject: string) {
  let rest = subject;
  for (let next = rest.replace(PREFIX, ""); next !== rest; next = rest.replace(PREFIX, "")) rest = next;
  return rest.trim().split(/\s+/).join(" ").toLowerCase();
}

/**
 * The conversation a draft's copy will join once it's sent, or undefined for one of its own: a new
 * email, a forward, a reply from another account or with another subject. `original` is what it answers.
 */
export function joins(draft: Pick<OutgoingDraft, "account" | "subject">, original: Message | undefined) {
  if (!original || original.account !== draft.account || topic(original.subject) !== topic(draft.subject)) return undefined;
  return original.conversation ?? original.id;
}

/** `draft`, sent now from `account`, as its `conversation` shows it. */
export function sendingMessage(
  draft: OutgoingDraft,
  account: Pick<AccountView, "name" | "email"> | undefined,
  conversation: number,
  now: number,
): Message {
  return {
    id: 0,
    account: draft.account,
    category: "people",
    state: "filed",
    unread: false,
    pinned: false,
    priority: false,
    screening: false,
    from: account?.name.trim() || account?.email || "Me",
    address: account?.email ?? "",
    timestamp: now,
    subject: draft.subject.trim(),
    snippet: draft.body.split(/\s+/).join(" ").trim().slice(0, 200),
    conversation,
  };
}

/**
 * `list` brought up to date from the outbox's `rows`. `known` are the outbox ids the list had when
 * they were asked for: one queued since may be missing from them. `undone` are those taken back
 * here, which rows from before that still have.
 */
export function updateSending(
  list: readonly Sending[],
  rows: readonly SendingView[],
  known: ReadonlySet<number>,
  undone: ReadonlySet<number>,
  newCard: () => number,
): readonly Sending[] {
  const byId = new Map(rows.map((r) => [r.id, r]));
  const next: Sending[] = [];
  let changed = false;
  for (const was of list) {
    const row = was.id === undefined ? undefined : byId.get(was.id);
    if (!row) {
      // Its card stays its copy's after the outbox has forgotten it. Otherwise it was taken back, or refused.
      if (was.id === undefined || was.stored !== undefined || !known.has(was.id)) next.push(was);
      else changed = true;
      continue;
    }
    const now = updated(was, row);
    changed ||= now !== was;
    next.push(now);
  }
  // A row that isn't in the list can be the one still being queued here, which would show twice: once
  // that's done, the rows are read again.
  if (!list.some((s) => s.id === undefined)) {
    const listed = new Set(list.map((s) => s.id));
    for (const row of rows) {
      if (listed.has(row.id) || undone.has(row.id) || row.stored !== undefined) continue;
      const { id, message, sent = false, failed } = row;
      next.push({ card: newCard(), id, message, own: false, sent, failed });
      changed = true;
    }
  }
  return changed ? next : list;
}

function updated(was: Sending, row: SendingView): Sending {
  // What said it's sent can come before rows from when it wasn't.
  const sent = was.sent || row.sent === true;
  const failed = sent ? undefined : row.failed;
  const stored = was.stored ?? row.stored;
  const { conversation } = row.message;
  const timestamp = row.sent ? row.message.timestamp : was.message.timestamp;
  if (
    sent === was.sent &&
    failed === was.failed &&
    stored === was.stored &&
    conversation === was.message.conversation &&
    timestamp === was.message.timestamp
  ) {
    return was;
  }
  return { ...was, sent, failed, stored, message: { ...was.message, conversation, timestamp } };
}

/**
 * `conversation` (oldest first) with its emails on their way out: those sent in their place by when
 * they went, then those waiting to, in the order the user sent them. A copy stored since is in the
 * card its email had. The same array when there are none.
 */
export function withSending(conversation: Message[], sending: readonly Sending[]): ShownMessage[] {
  const [first] = conversation;
  if (!first || sending.length === 0) return conversation;
  const cards = new Map(sending.flatMap((s) => (s.stored === undefined ? [] : [[s.stored, s.card] as const])));
  const shown: ShownMessage[] = conversation.some((m) => cards.has(m.id))
    ? conversation.map((m) => (cards.has(m.id) ? { ...m, card: cards.get(m.id) } : m))
    : conversation;
  const key = first.conversation ?? first.id;
  const here = sending.filter(
    (s) => s.stored === undefined && s.message.account === first.account && s.message.conversation === key,
  );
  if (here.length === 0) return shown;
  const card = ({ card, message, own, sent, failed }: Sending): ShownMessage => ({
    ...message,
    id: card,
    card,
    sending: { own, sent, failed },
  });
  const all = [...shown];
  // The server dates the copies by its own clock: one of an email that went earlier stays before those after it.
  const went = new Map(sending.map((s) => [s.card, s.message.timestamp]));
  for (const s of here.filter((s) => s.sent)) {
    const when = s.message.timestamp;
    const later = (m: ShownMessage) => m.timestamp > when && (went.get(cardOf(m)) ?? Infinity) > when;
    let at = all.length;
    while (at > 0 && later(all[at - 1])) at--;
    all.splice(at, 0, card(s));
  }
  return [...all, ...here.filter((s) => !s.sent).map(card)];
}

/** How many emails whose copies are stored stay in the list, for their cards. */
const STORED_KEPT = 20;

export interface SendingList {
  /** `message` is being sent from this window: shown from now on. Returns its card. */
  start(message: Message): number;
  /** It's queued, as `id`. */
  queued(card: number, id: number): void;
  /** It couldn't be queued. */
  drop(card: number): void;
  /** Send `id` was taken back, or the server refused it for good. */
  end(id: number): void;
  /** The server took send `id`. */
  sent(id: number): void;
  /** The outbox ids in the list, for `update`: ask before reading the rows. */
  known(): ReadonlySet<number>;
  update(rows: readonly SendingView[], known: ReadonlySet<number>): void;
  clear(): void;
}

/**
 * What's on its way out, as `changed` hears it. `opened` hears of the card a send queued elsewhere
 * gets (`id`: its outbox id), and `closed` of cards that are gone.
 */
export function sendingList(
  changed: (list: readonly Sending[]) => void,
  opened: (card: number, id: number) => void,
  closed: (card: number) => void,
): SendingList {
  let list: readonly Sending[] = [];
  let lastCard = 0;
  /** Sends that ended here, which rows read before that still have. */
  const ended = new Set<number>();
  const set = (next: readonly Sending[]) => {
    if (next === list) return;
    const cards = new Set(next.map((s) => s.card));
    const gone = list.filter((s) => !cards.has(s.card));
    list = next;
    changed(next);
    for (const s of gone) closed(s.card);
  };
  const change = (id: number, to: (s: Sending) => Sending) =>
    set(list.some((s) => s.id === id) ? list.map((s) => (s.id === id ? to(s) : s)) : list);
  return {
    start(message) {
      const card = --lastCard;
      set([...list, { card, message, own: true, sent: false }]);
      return card;
    },
    queued: (card, id) => set(list.map((s) => (s.card === card ? { ...s, id } : s))),
    drop: (card) => set(list.filter((s) => s.card !== card)),
    end(id) {
      ended.add(id);
      set(list.filter((s) => s.id !== id));
    },
    // Its place among the others goes by when it went, not by when it was written.
    sent: (id) =>
      change(id, (s) =>
        s.sent ? s : { ...s, sent: true, failed: undefined, message: { ...s.message, timestamp: Date.now() } },
      ),
    known: () => new Set(list.flatMap((s) => (s.id === undefined ? [] : [s.id]))),
    update(rows, known) {
      const fresh: number[] = [];
      const next = updateSending(list, rows, known, ended, () => {
        fresh.push(--lastCard);
        return lastCard;
      });
      const stored = next.filter((s) => s.stored !== undefined);
      const over = new Set(stored.slice(0, Math.max(stored.length - STORED_KEPT, 0)));
      for (const s of next) if (s.id !== undefined && fresh.includes(s.card)) opened(s.card, s.id);
      set(over.size ? next.filter((s) => !over.has(s)) : next);
    },
    clear: () => set(list.length ? [] : list),
  };
}
