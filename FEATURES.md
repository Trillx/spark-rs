# spark-rs and Spark, feature by feature

spark-rs rebuilds [Spark](https://sparkmailapp.com), Readdle's email app, as
a free, open-source Windows app with a Rust core. This page takes every
feature on [Spark's pricing page](https://sparkmailapp.com/pricing), from
all of its plans together, and shows how much of each spark-rs has. spark-rs has no
plans: everything in it is free, and +AI runs on your own AI provider's key.

| Mark | Meaning |
|---|---|
| ✅ | Works as it does in Spark |
| 🟡 | Partly there; the note says what's missing |
| ❌ | Not built yet |
| ➖ | Not planned; the note says why |

Spark's support and enterprise rows (priority support, a success manager,
coaching, central billing, security controls) are services rather than app
features, so they're left out.

Last full check: 2026-10-26.

## Essentials

| Feature | spark-rs | Notes |
|---|:-:|---|
| Unlimited Email Accounts | ✅ | Microsoft 365 through Microsoft Graph, Gmail, and any IMAP server. Gmail signs in with an app password or with Google in the browser (Google sign-in isn't tried with a real account yet, and needs a Google Cloud client: your own, or one in the build), which also opens its calendar |
| Cross-Device Sync | 🟡 | Mail, read, Done, pins and folders go through your mail servers, so every device sees them, and so do your own labels in Gmail and Microsoft 365 accounts. `spark-server`, on a Linux computer of your own that's always on, notifies your phone of new mail and before events, and has your mail in a web app: the Inbox and the other lists and folders, search, reading, attachments, Done, delete, snooze, Set Aside, pin, move and mute, and writing: replies, forwards, new messages, drafts, signatures, templates, attachments, Undo and Send Later; reminders, accepting and blocking new senders, unsubscribing, answering invitations, the calendar, the AI Assistant and writing with AI. One command installs it and sets it up step by step. Connect your PC to it (Settings → Your server), and snooze, Set Aside, mute, reminders, Priority, sender categories, Gatekeeper decisions, templates and signatures are the same on both too, a second later or once they see each other again. The apps you connect for the AI Assistant are there on both. Missing: rules, labels made in spark-rs, Auto-Labels, Auto-Drafts and settings, which stay on each. Connecting a PC isn't tried with a real account yet |
| Smart Inbox | ✅ | Priority, Pins, Invitations, People, Responses, Notifications and Newsletters as cards (each can be turned off or show more), or as one focused list; a sender can be moved to another category; a starred folder's unread mail shows as a card of its own, unless Settings → Inbox turns that off. In the phone app a tap on a card's heading folds it away, and Catch me up sums up what's unread on top, on your own AI provider: what needs you first, each with its email to open or mark done |
| Unified Inbox | ✅ | Every account in one inbox, with a row per account to see one alone; Set Aside, Reminders and the other lists then show only that account's mail too |
| Smart Search | 🟡 | Full-text search on your computer and on each mail server, in every account or just the one you're in, with `from:`, `has:attachment`, `is:unread` and `date:today`, search by sender and recent searches; no plain-language searches such as "PDFs from Anna last week" |
| Smart Notifications | ✅ | Smart alerts you to mail from people. Choose All, Priority or Off instead. Desktop alerts can also appear while you use the app. Mail saved before a connection drops still counts, and separate batches on the phone keep their own notifications. The phone app has quiet times, on the days and hours you pick, and a pause that ends by itself; one notification then sums up what came meanwhile (not on the desktop yet). Sign-in codes can notify from any sender, with a Copy button on Windows and in the list and open email (code alerts not yet tried with a real account) |
| Scheduled Sends | ✅ | Send Later with Spark's presets or a day and time you pick; the Scheduled list sends now, moves, edits or cancels what's waiting, and lists mail that couldn't be sent yet, with why, while it's tried again |
| Snooze | ✅ | Spark's presets, Someday, a time typed in words ("fri 3pm") or picked, and Discard Snooze; Snoozed lists mail by when it comes back, and the conversation returns to the top of the Inbox with a notification, or sooner if someone replies |
| Set Aside | ✅ | Listed by when you set it aside; a new reply brings the conversation back to the Inbox |
| Reminders | ✅ | On an email you send or any you have (H), at a preset, typed or picked time: only if it isn't answered, by them or by you, or either way. A forward or a vacation reply doesn't count as an answer (on Microsoft 365, a vacation reply is known only by its subject or sender). The email comes back to the top of the Inbox with a notification, and the Reminders list moves or removes them. In the phone app they're in a card of their own on top of the Inbox |
| Mark as Done | ✅ | Done archives on the server; Undo in the toast, or `Ctrl+Z` for a minute, back through several |
| Swipe Actions | ✅ | In the phone app: a short and a long swipe each way, which you can change, for Done, Delete, Snooze, Reply, Pin, read, Set Aside or a folder. Not on the desktop, as in Spark |
| Command Center | ✅ | `Ctrl+K` lists every action with its shortcut, the best match first and the latest under Recent, and works while you write an email; `?` lists the shortcuts |
| Quick Replies | ➖ | An iOS feature in Spark; the +AI quick replies below work |
| Print Emails | ✅ | An email or a whole conversation, through Windows' print dialog, which also saves as PDF; Save as .eml too |
| Dark Mode | ✅ | Light, dark, terminal (the default, with color choices and terminal-font emails), or the same as Windows. The phone app follows the phone, emails too |

## Enhanced Productivity

| Feature | spark-rs | Notes |
|---|:-:|---|
| Priority | ✅ | Priority conversations and Priority senders, whose mail is all Priority; the Priority card's size is in Settings → Priority. Beyond Spark: a Priority or pinned conversation with new mail stays lit, with how many are new, until you read it |
| Gatekeeper | ✅ | Spark's three modes (before the Inbox, inside it, off); accept or block a new sender or a whole domain once for every account; colleagues, people you've written to and big companies get through without asking; blocked mail moves to a Blocked folder on the server |
| Group by Sender & Domain | ✅ | A sender's or custom domain's mail folds into one row in the Inbox, opening as a list of its own |
| Smart Folders | ✅ | Save any search as a smart folder, and edit its search, name and icon afterwards |
| Mute Threads | ✅ | New mail in a muted conversation doesn't notify |
| Templates | ✅ | Your own templates with a name, subject and rich text, a Recent section, and placeholders for the recipient's name, yours and custom fill-ins; Send asks if any are left empty. Make one from a draft |
| Productivity Integrations | 🟡 | With a `spark-server`, in the desktop app and the phone app: connect any app that has an MCP server on the web (Settings → Connections), and the AI Assistant looks things up in it, and changes things there once you approve them. Connected on one device, it's there on all that use the server. Missing: one-tap integrations like Spark's, and a try with a real app |
| Home Screen | ✅ | Opens at launch and after 15 minutes in the background (adjustable), with what came in while you were away, a Priority, People or All preview, and Email Focus times with reminders. Wallpapers are gradients, not photos |
| CRM Integrations | 🟡 | Only through the AI Assistant, for a CRM with an MCP server (see Productivity Integrations). No contact panel beside an email |
| Link Sharing | ➖ | Needs a server to host the shared email |
| Spark CLI (Agent access) | 🟡 | `spark-cli` has the Spark CLI's commands and flags, as a command line and an MCP server, with Read, Triage or Send per account, skills (the commands, 27 recipes and 5 roles), and an activity log with Undo. Spark's team, shared-inbox and meeting-notes commands have nothing behind them; agents can't add a label without moving the email or see other people's free time. Not yet tried with a real account |

## Calendars and Meetings

| Feature | spark-rs | Notes |
|---|:-:|---|
| Unlimited Calendar Connections | ✅ | Every calendar of every Microsoft 365 account you add, and of every Gmail account signed in with Google |
| Multi-Provider Support | 🟡 | Microsoft 365, and Google for Gmail accounts signed in with Google (not with an app password); Google calendars aren't tried with a real account yet. No iCloud or other CalDAV calendars |
| Create Events | 🟡 | New Event (Ctrl+E), dragging on the grid, Edit, Delete, Duplicate and Copy/Paste in Microsoft 365 and Google calendars, with people to invite, an alert, a Teams or Meet call and repeat rules (presets and Custom, with All Future); events move and resize by dragging. The phone app shows a day and its week, and adds, changes, deletes and answers events, with every day, week, month or year as its repeats, and alerts you before them. Not yet tried with a real Microsoft 365 or Google account |
| Zoom Integration | 🟡 | Join from the calendar and the meeting pop-up; adding a Zoom call to an event needs a Zoom sign-in spark-rs doesn't have |
| Google Meet Integration | 🟡 | Join from the calendar, on the phone too, and the meeting pop-up, and add a Meet call to events in Google calendars; adding one isn't tried with a real account yet |
| Microsoft Teams Integration | 🟡 | Join from the calendar, on the phone too, and the meeting pop-up, and add a Teams call to events in Microsoft 365 calendars |

## Spark +AI

| Feature | spark-rs | Notes |
|---|:-:|---|
| Monthly Credits | ✅ | No credits to run out of: +AI uses your own Anthropic, OpenAI or OpenAI-compatible key, or a local model through Ollama |
| Writing Assistant | 🟡 | Writes an email from a few words, and rephrases, shortens, expands, proofreads or changes the tone of a draft, or does what you ask in your own words. Text selected in the draft offers the same from the formatting bar, changing just that text. The phone app has it over the keyboard, for the selected text or all of it. The desktop composer also corrects spelling as you type in the subject and body, using an offline English dictionary with US, British, Canadian and Australian spellings. No translation |
| Quick Replies | ✅ | Interested, Not interested and Thanks, written by AI, on your PC and in the phone app |
| Email Summaries | 🟡 | Short, detailed or action-point summaries of one email, not of a whole conversation |
| Translations | ❌ | |
| AI Assistant | 🟡 | A chat beside your mail that searches and reads your email and calendar on your own AI provider, opens attachments and the pictures in emails (images, PDFs, Word, Excel, PowerPoint and OpenDocument files, text and attached emails), takes files you attach to a question (from the open conversation, your computer or the clipboard), cites the emails and lists the files it used, proposes changes for you to approve, adds events to Microsoft 365 and Google calendars once you approve them, drafts emails to open in the composer, and keeps past chats. Answers show as they're written, also from the Claude models that hold their text back until the end. The phone app has it too, with chats of its own and ideas for what to ask next, and notifies you of an answer that comes while the phone is locked. With a `spark-server`, both also use the other apps you connect over MCP (tried with a pretend one so far). On the desktop, selecting text in an email offers Explain, Ask AI and Reply to this (you comment on it, and AI writes the reply from your comment). No memories, web search or meeting notes yet; it can't read HEIC photos, old Word and PowerPoint files (.doc, .ppt) or CAD files; it can't invite people, or change or delete events; and it's been tried with a real AI provider and a test mail server, but not yet with a real mail account |
| Meeting Notes | ❌ | |
| Autopilot | ❌ | |
| Auto-Drafts | 🟡 | New mail that needs an answer gets a reply waiting in Drafts and in the conversation, written with your own AI provider: up to three options to pick from, your custom instructions, senders to leave out, and cleanup of drafts you didn't use. Auto-Labels sort new mail into To respond, FYI and Spark's other labels, kept on Gmail and in Outlook too, on a small, fast model of their own (Claude Haiku 5.5 on Anthropic's API) while drafts keep the stronger one. AI can put labels of your own on new mail too, by your description of each. Drafts don't learn your writing style yet |

## Team Collaboration

Spark's team features run on Readdle's servers. spark-rs has no server, so
they aren't planned, except where the mail server does the sharing.

| Feature | spark-rs | Notes |
|---|:-:|---|
| Create Team | ➖ | Needs a shared server |
| Private Comments | ➖ | Needs a shared server |
| Shared Threads | ➖ | Needs a shared server |
| Shared Drafts | ➖ | Needs a shared server |
| Assignments | ➖ | Needs a shared server |
| Team File Storage | ➖ | Needs a shared server |
| Shared Inboxes | 🟡 | Microsoft 365 shared mailboxes you have access to open as accounts of their own, with your sign-in: mail, calendar, and sending from the mailbox's address. Spark's team inbox features (assigning, comments, seeing who's replying) need a shared server. Not yet tried with a real shared mailbox |
| Shared Templates | ➖ | Needs a shared server |
| Team Administration | ➖ | Needs a shared server |
| Read Statuses | ➖ | Needs a server to track when an email is opened |
