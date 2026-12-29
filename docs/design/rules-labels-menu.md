# Rules, labels, the email menu and folder icons

What the user decided (2026-12-28), and how the parts fit. The types are the
contract: `apps/desktop/src/rules.ts`, `apps/desktop/src/labels.ts` and
`Label`/`Message.labels` in `types.ts` on the UI side; `crates/store/src/rules.rs`
and `labels.rs` (types and tables) on the other. Tauri commands have the names
and argument names those two TypeScript files call.

## Rules

- Run in spark-rs, for Gmail, Microsoft 365 and IMAP alike, so only while it's
  open or in the background. Mail that came while it was closed is caught up on.
- Every rule that matches runs, top to bottom. Of two that move an email
  (Move to Folder, Done), the higher one wins. A rule can stop those below it.
- A new rule sorts mail that arrives from then on. For mail already in the
  Inbox the builder shows what it would match, and the user may apply it, with
  Undo.
- Only actions that can be undone: move, Done, label, Priority, Pin, mark as
  read, mute. No trash, forward or automatic reply.
- Mail a rule moves out of the Inbox doesn't notify, only counts as unread in
  its folder, unless the rule says "Notify me anyway".
- The Gatekeeper goes first: rules run on a new sender's mail once they're
  accepted, not while it waits, nor on blocked mail.
- Rules with a label condition wait for the label: AI labels mail after it
  arrives, so those rules run when a label goes on.
- A log says what each rule did, with Undo.
- A rule is made from an email (right-click), in Settings → Rules, from a
  starter example, or from the user's own words by AI, which the user checks
  before it's saved.

## Labels

- One Auto-Label at most on an email, as before, and any number of the user's.
  A list row shows the first two of the user's and "+1", or in a narrow list one label and "+2"; the open email all.
- Put on by hand, by a rule, or by AI going by the label's description. One the
  user takes off isn't put back by AI or a rule.
- AI is asked about an email's labels once, in the same request as its
  Auto-Label where that's on. Turned on for a label, it starts with mail that
  arrives from then on; mail in the Gatekeeper waits until its sender is
  accepted.
- Kept on Gmail as labels and in Outlook as categories; on other IMAP servers
  only in spark-rs. On Gmail a label is a folder too: it's listed under Labels,
  not again among the folders.

## Email menu and folders

- Right-click on an email anywhere it's listed opens our menu, never the
  browser's. It acts on the selection when the email is part of it.
- New Folder is a click away wherever folders are listed or chosen, and a
  folder can have an icon or an emoji, which the narrow sidebar shows.

## Tooltips

- Every setting whose effect isn't obvious has a tip saying what it does, with
  an example.
