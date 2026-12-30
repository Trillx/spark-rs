# One always-on server in charge of the mailbox

Status: accepted, 2026-12-29

Phones can't fetch mail in the background from a web app, so notifying them
takes a computer that's always on. Mail itself already syncs through the mail
servers. What only spark-rs knows (snooze, Set Aside, reminders, rules,
Priority, Gatekeeper decisions) lives in one computer's `mail.sqlite`.

**Decision.** The user can run `spark-server` on a Linux computer of their
own. In the end it's in charge: it fetches, runs rules and Auto-Drafts, and
keeps what only spark-rs knows. The desktop app and phones are its clients,
the desktop app with a full copy that works offline and sends its changes when
it's back. Without a server, the desktop app stays as it is, in charge of
itself.

- **Not two equals.** Two computers both running rules and Auto-Drafts would
  write drafts twice and disagree about snoozes.
- **Not end-to-end encrypted from the server.** It signs in to the mail
  accounts and reads new mail to say what's in a notification, so it can't be
  kept from reading it. Saved sign-ins are encrypted with a key kept in
  another folder, and backups will be encrypted with a phrase of the user's.
- **Not public.** It listens on localhost, and `tailscale serve` puts it on
  the user's own devices. Each is let in with a one-time code as well.
- **AI runs on it.** The phones' AI Assistant asks the provider from the
  server, with a key of the user's saved there like a sign-in: phones hold no
  key, and an answer goes on while the one that asked is asleep.
- **Connections live on it.** The other apps the AI Assistant can use (over
  MCP) are signed in to from the server, and only it asks them. Copying the
  sign-ins to each device wouldn't work: what renews one is good for once, so
  two holders would sign each other out. Changes wait for the user's approval
  unless they allowed that one tool.

**On the way there.** Until the desktop app can be a client, it stays in
charge, and the server's engine is a second copy's (`Engine::second_copy`): it
brings mail in, and only what the user does on a phone goes out to the mail
servers, where the desktop app picks it up: Done on an email, a draft, a reply,
or a change the AI Assistant asked for and the user approved.
It never sends, labels or moves mail by itself, but for mail from senders the
user blocked on a phone, which goes to Blocked (`Store::blocked_here`). Those
the desktop app blocked are its own to move. The copy it starts from leaves
behind what was queued to go out (`Store::copy`).
