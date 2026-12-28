// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Message, OutgoingDraft, SendingView } from "../types.ts";
import { cardOf, joins, sendingList, sendingMessage, withSending, type Sending } from "./sending.ts";

const mail = (id: number, timestamp: number, over: Partial<Message> = {}): Message => ({
  id,
  account: 1,
  category: "people",
  state: "inbox",
  unread: false,
  pinned: false,
  priority: false,
  screening: false,
  from: "Ana Ruiz",
  address: "ana@example.com",
  timestamp,
  subject: "Plan",
  snippet: "",
  conversation: 1,
  ...over,
});

const draft = (over: Partial<OutgoingDraft> = {}): OutgoingDraft => ({
  account: 1,
  to: "Ana Ruiz <ana@example.com>",
  cc: "",
  bcc: "",
  subject: "Re: Plan",
  body: "Yes,\n\non Friday.",
  replyTo: 1,
  sendAt: 5_000,
  attachments: [],
  ...over,
});

const me = { name: "Me", email: "me@example.com" };
const reply = (now = 5_000) => sendingMessage(draft(), me, 1, now);
const row = (id: number, over: Partial<SendingView> = {}): SendingView => ({ id, message: reply(), ...over });

/** A list, what it last said, and the cards it opened and closed. */
function listed() {
  const seen = { list: [] as readonly Sending[], opened: [] as [number, number][], closed: [] as number[] };
  const list = sendingList(
    (next) => (seen.list = next),
    (card, id) => seen.opened.push([card, id]),
    (card) => seen.closed.push(card),
  );
  return { list, seen, shown: (conversation: Message[]) => withSending(conversation, seen.list) };
}

test("a reply joins the conversation it answers, unless its copy won't", () => {
  const original = mail(7, 0, { conversation: 3, subject: "[team] Re: Q4  plan" });
  assert.equal(joins(draft({ subject: "RE[2]: Fwd: q4 plan" }), original), 3);
  assert.equal(joins(draft({ subject: "Re: Lunch" }), original), undefined);
  assert.equal(joins(draft({ subject: "Regarding: Q4 plan" }), original), undefined);
  assert.equal(joins(draft({ account: 2, subject: "Re: Q4 plan" }), original), undefined);
  assert.equal(joins(draft(), undefined), undefined);
  assert.equal(joins(draft(), mail(9, 0, { conversation: undefined })), 9);
});

test("a reply shows at the end from the click on, and its copy takes its card", () => {
  const { list, seen, shown } = listed();
  const conversation = [mail(1, 1_000), mail(2, 2_000)];
  const card = list.start(reply());
  assert.ok(card < 0);
  let last = shown(conversation).at(-1)!;
  assert.deepEqual([cardOf(last), last.id, last.snippet, last.from], [card, card, "Yes, on Friday.", "Me"]);
  assert.deepEqual(last.sending, { own: true, sent: false, failed: undefined });

  list.queued(card, 40);
  list.update([row(40)], list.known());
  assert.equal(shown(conversation).length, 3);
  list.sent(40);
  assert.equal(shown(conversation).at(-1)!.sending!.sent, true);
  // Rows read before it went don't gray it again.
  list.update([row(40)], list.known());
  assert.equal(shown(conversation).at(-1)!.sending!.sent, true);

  // Its copy comes in the same read that says so: one email, in the same card.
  const copy = mail(3, 5_000, { address: me.email });
  list.update([row(40, { sent: true, stored: 3 })], list.known());
  const after = shown([...conversation, copy]);
  last = after.at(-1)!;
  assert.deepEqual([after.length, last.id, cardOf(last), last.sending], [3, 3, card, undefined]);
  // And after the outbox has forgotten it.
  list.update([], list.known());
  assert.equal(cardOf(shown([...conversation, copy]).at(-1)!), card);
  // Deleted, it doesn't come back.
  assert.equal(shown(conversation).length, 2);
  assert.deepEqual([seen.opened, seen.closed], [[], []]);
});

test("a send read of before it was queued here doesn't show twice, nor go away", () => {
  const { list, seen } = listed();
  const card = list.start(reply());
  // Its own row, before `sendMessage` said its id.
  list.update([row(40)], list.known());
  assert.equal(seen.list.length, 1);
  // Rows asked for before it was queued don't have it.
  const known = list.known();
  list.queued(card, 40);
  list.update([], known);
  assert.equal(seen.list.length, 1);
  list.update([row(40)], list.known());
  assert.deepEqual(seen.list.map((s) => [s.card, s.id]), [[card, 40]]);
});

test("undone or refused, it's gone, whatever rows from before say", () => {
  const { list, seen } = listed();
  const card = list.start(reply());
  list.queued(card, 40);
  const known = list.known();
  list.end(40);
  assert.deepEqual([seen.list, seen.closed], [[], [card]]);
  list.update([row(40)], known);
  assert.deepEqual(seen.list, []);

  // Refused, or taken back elsewhere: its row is just gone.
  const other = list.start(reply());
  list.queued(other, 41);
  list.update([], list.known());
  assert.deepEqual([seen.list, seen.closed], [[], [card, other]]);
  // It never got queued.
  list.drop(list.start(reply()));
  assert.deepEqual(seen.list, []);
});

test("what an agent, another window or an earlier run queued shows too", () => {
  const { list, seen, shown } = listed();
  list.update([row(40), row(41, { failed: "Offline." }), row(42, { sent: true, stored: 9 })], list.known());
  assert.equal(seen.opened.length, 2);
  const [, first, second] = shown([mail(1, 1_000)]);
  assert.deepEqual(first.sending, { own: false, sent: false, failed: undefined });
  assert.equal(second.sending!.failed, "Offline.");
  // The same rows change nothing.
  const before = seen.list;
  list.update([row(40), row(41, { failed: "Offline." })], list.known());
  assert.equal(seen.list, before);
  // It went after all.
  list.update([row(40), row(41, { sent: true })], list.known());
  assert.deepEqual(shown([mail(1, 1_000)]).at(-2)!.sending, { own: false, sent: true, failed: undefined });
});

test("those sent are placed by when they went, those waiting after them", () => {
  const { list, shown } = listed();
  const [a, b] = [list.start(reply(3_000)), list.start(reply(3_500))];
  list.queued(a, 40);
  list.queued(b, 41);
  const conversation = [mail(1, 1_000), mail(2, 9_000)];
  assert.deepEqual(shown(conversation).map(cardOf), [1, 2, a, b]);
  const sentAt = (timestamp: number) => ({ sent: true, message: { ...reply(), timestamp } });
  list.update([row(40, sentAt(8_000)), row(41)], list.known());
  assert.deepEqual(shown(conversation).map(cardOf), [1, a, 2, b]);
});

test("two sent quickly keep their order, whichever clock dates them", () => {
  const { list, shown } = listed();
  const start = Date.now();
  const [a, b] = [list.start(reply(start - 9_000)), list.start(reply(start - 8_000))];
  list.queued(a, 40);
  list.queued(b, 41);
  // The first went later than the second was written.
  const first = row(40, { sent: true, message: { ...reply(), timestamp: start - 3_000 } });
  list.update([first, row(41)], list.known());
  list.sent(41);
  const conversation = [mail(1, 1_000)];
  assert.deepEqual(shown(conversation).map(cardOf), [1, a, b]);
  // The server's clock is ahead.
  list.update([{ ...first, stored: 3 }, row(41)], list.known());
  assert.deepEqual(shown([...conversation, mail(3, start + 60_000)]).map(cardOf), [1, a, b]);
});

test("only its own conversation shows it", () => {
  const { list, shown } = listed();
  list.start(reply());
  const other = [mail(5, 1_000, { conversation: 5 })];
  assert.equal(shown(other), other);
  const same = [mail(6, 1_000, { account: 2 })];
  assert.equal(shown(same), same);
  assert.deepEqual(shown([]), []);
  list.clear();
  const conversation = [mail(1, 1_000)];
  assert.equal(shown(conversation), conversation);
});

test("cards of emails stored long ago are let go", () => {
  const { list, seen } = listed();
  const cards = Array.from({ length: 25 }, () => list.start(reply()));
  cards.forEach((card, i) => list.queued(card, i + 1));
  list.update(cards.map((_, i) => row(i + 1, { sent: true, stored: 100 + i })), list.known());
  assert.deepEqual(seen.list.map((s) => s.card), cards.slice(5));
  assert.deepEqual(seen.closed, cards.slice(0, 5));
});
