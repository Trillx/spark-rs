<div align="center">

<img src="assets/icon.svg" width="88" height="88" alt="">

# spark-rs

**Spark-style email for Windows, with a Rust core and AI on your own key.**

[![Download](https://img.shields.io/github/v/release/Trillx/spark-rs?label=download&color=f59e0b)](https://github.com/Trillx/spark-rs/releases/latest)
[![Windows on ARM and x64](https://img.shields.io/badge/Windows-ARM64%20%C2%B7%20x64-0078d4)](https://github.com/Trillx/spark-rs/releases/latest)
[![Built with Rust and Tauri](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-b7410e)](https://v2.tauri.app)
![AI: bring your own key](https://img.shields.io/badge/AI-bring%20your%20own%20key-7c3aed)
[![License: MIT](https://img.shields.io/badge/license-MIT-16a34a)](https://git.cafe/michael/spark-rs/blob/main/LICENSE)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/inbox-dark.png">
  <img src="assets/screenshots/inbox-light.png" alt="The spark-rs Smart Inbox: Priority, New senders, Pinned and People cards next to an open conversation">
</picture>

<p align="center"><sub>Screenshots show the demo mailbox that spark-rs opens with until you add an account. The demo doesn't call an AI provider, so the +AI summary in them was written by hand.</sub></p>

spark-rs is a desktop email client modeled on Spark: the Smart Inbox, the
Gatekeeper for new senders, pins, snooze, Set Aside, the single-key shortcuts
and the +AI tools, rebuilt as a Windows app with a Rust core. Windows on ARM
(`aarch64-pc-windows-msvc`) was the first target, and Windows x64 works too.

It differs from Spark on purpose in a few places. AI runs on your own
Anthropic, OpenAI or OpenAI-compatible account. The app talks to your mail
servers itself, so snooze, Set Aside, reminders, Priority and new-sender
screening stay on the computer you set them on, unless you connect it to
[a server of your own](#your-phone). That's also where notifications on your
phone come from. Nothing goes through spark-rs's servers, because there aren't
any.

Created in [T3 Code](https://t3.codes).

## Features

- **Smart Inbox.** Priority, Pins, People, Notifications and Newsletters as
  cards, or as one focused list. Mail from new senders waits in the
  Gatekeeper until you accept or block the sender, once for all your
  accounts. Colleagues at your work domain, people you've written to (from
  any app: spark-rs checks Sent), and a few big companies' notifications
  skip it. A blocked sender's mail goes to a Blocked folder on the server,
  as in Spark, so it leaves the inbox on your phone and in webmail too.
  Settings → Gatekeeper screens new senders before the Inbox (the default),
  inside it (the email asks when you open it), or not at all. An email's
  Accept and Block menus, the Command Center and Spark's shortcuts (Ctrl+T
  accepts, Ctrl+B blocks, E accepts and marks Done) also take a whole domain.
- **Priority.** Priority conversations stay on top of the Inbox until
  they're Done. Make a sender Priority and all their mail is, the emails
  you have and the ones still to come; notifications can be just for
  Priority mail.
- **Work and personal mail together.** Microsoft 365 through Microsoft Graph,
  Gmail by signing in with Google or with an app password, and any IMAP
  server, in one inbox.
- **Fast triage.** Done, snooze, pin, Set Aside, Remind Me and Priority on
  single keys, snooze and reminder times typed in words ("fri 3pm"),
  Ctrl+K for every command, ? for every shortcut, and Ctrl+Z to step back
  through what you did in the last minute.
- **+AI on your own key.** Summaries, quick replies, and writing and rewriting
  in the composer, through Anthropic, OpenAI, or an OpenAI-compatible server
  such as Ollama on your own computer. The AI Assistant answers questions
  about your mail, what's attached to it and your calendar, and tidies the
  inbox when you ask. Turn on Auto-Labels and Auto-Drafts and new mail is
  sorted under To respond, FYI and the like, with replies waiting in Drafts
  for the mail that needs one.
- **Rules and labels of your own.** Sort new mail into folders in every kind of
  account, with rules you build, describe in your own words, or make from an
  email, and undo what they did. Labels go to Gmail and Outlook too.
- **Calendar.** Microsoft 365 and Google calendars by day, week or month,
  invitations you answer from the email, event alerts with Snooze, and a pop-up before
  meetings, with Join for Teams, Zoom and Meet calls.
- **Search.** A full-text index on your computer answers as you type, and the
  servers are searched too, for mail that isn't downloaded yet.
- **Agents.** Claude Code, Codex and other agents can read, triage, draft
  and send your mail and use your calendar through `spark-cli`, with the
  Spark CLI's commands, as far as you allow for each account, and you can
  undo what they changed.
- **Native on Windows.** Builds for ARM and x64, about 12 MB to download, with
  the tray, notifications, and drafts that save offline. Passwords and keys
  stay in Windows Credential Manager.

[spark-rs and Spark, feature by feature](https://git.cafe/michael/spark-rs/blob/main/FEATURES.md)
goes through every feature on Spark's pricing page and shows which ones
spark-rs has, has in part, or doesn't have yet.

<table>
  <tr>
    <td width="50%" valign="top">
      <b>+AI Summary</b><br>
      <sub>Short, detailed or action points, from your own AI provider.</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/ai-summary-dark.png">
        <img src="assets/screenshots/ai-summary-light.png" width="100%" alt="A short +AI summary under an email about a lease renewal">
      </picture>
    </td>
    <td width="50%" valign="top">
      <b>Write with +AI</b><br>
      <sub>Describe the email, pick a quick reply, or have your draft rewritten.</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/ai-compose-dark.png">
        <img src="assets/screenshots/ai-compose-light.png" width="100%" alt="The +AI menu in a reply: an instruction, quick replies and templates">
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <b>Calendar</b><br>
      <sub>Day, week or month, with the next meeting and its Join button.</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/calendar-dark.png">
        <img src="assets/screenshots/calendar-light.png" width="100%" alt="The calendar's week view with the next meeting in the side panel">
      </picture>
    </td>
    <td width="50%" valign="top">
      <b>Meeting pop-up</b><br>
      <sub>A minute before each meeting, over your other windows.</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/meeting-popup-dark.png">
        <img src="assets/screenshots/meeting-popup-light.png" width="100%" alt="The meeting pop-up with Join, over the calendar">
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <b>Invitations</b><br>
      <sub>Accept, Maybe or Decline from the email, with who's coming.</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/invite-dark.png">
        <img src="assets/screenshots/invite-light.png" width="100%" alt="A meeting invitation shown as a card with Accept, Maybe and Decline">
      </picture>
    </td>
    <td width="50%" valign="top">
      <b>Command center</b><br>
      <sub>Ctrl+K for every action, with its single-key shortcut.</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/command-dark.png">
        <img src="assets/screenshots/command-light.png" width="100%" alt="The command center listing actions and their shortcuts">
      </picture>
    </td>
  </tr>
</table>

## Download

Download the latest installer from the
[GitHub mirror](https://github.com/Trillx/spark-rs/releases/latest).
Choose `windows-arm64-setup.exe` for Windows on ARM or
`windows-x64-setup.exe` for Intel and AMD. The installer puts spark-rs and
spark-cli together in `%LOCALAPPDATA%\spark-rs` by default, creates a Start
menu shortcut, and offers desktop and Run shortcuts. It doesn't need admin
rights or change PATH. The first time it opens, spark-rs walks you through
adding your first account (see Accounts below).

spark-rs isn't Authenticode-signed. SmartScreen may show a warning: choose
**More info → Run anyway** if you trust the download. Windows 11's **Smart
App Control** can block unsigned apps, including their updates, outright.
It must be off for this unsigned build to run; check Windows Security → App
& browser control before downloading. A managed work PC may also block
apps installed in your user folder; ask your administrator about its policy.
The updater uses a separate signature to verify downloads from this project.

Moving from a zip copy: quit it completely, including its tray icon, run the
installer, then delete the old extracted folder. Your mail and settings carry
over. Re-copy agent commands from Settings → Agents so they use the installed
`spark-cli.exe`. A running zip copy can intercept a new copy's launch.

### Updates

Installed copies check for completed builds from `main` on start and every
four hours. A dot on Settings means an update is waiting. Settings → About
shows the version, build, commit, how many **commits behind** you are, and the
newest commit subjects. That count includes only app-changing commits in the
newest finished build, so documentation changes and unfinished builds don't
increase it. The last check remains visible offline.

Choose **Update and restart**, confirm, and let the download finish. The
installer replaces the app and CLI and restarts spark-rs. Agents already
using spark-cli stay connected: their requests wait for the new app, and
they get the new CLI the next time they start it. Updates keep your mail,
settings and saved passwords. Nothing installs until you choose it. Copies
built locally can't update themselves.

Uninstalling keeps mail and saved passwords by default. Select **Also delete
my mail data and saved passwords** in the uninstaller to remove them too.

## Accounts

The first time it opens, spark-rs shows a first-run setup: add an account
(Gmail, Microsoft 365 or IMAP), then choose the theme, whether to screen new
senders, which mail notifies you, and whether to use AI with your own key and
let agents on this computer work with your mail. Every choice after the account
can be skipped and changed later in Settings. If you quit partway, it picks up
where you left off. **Explore with sample mail** opens a demo mailbox instead.
Removing your last account brings the welcome screen back, and Settings →
Accounts → First-run setup goes through it all again without resetting
anything.

To add more accounts: Settings (`Ctrl+,`) → Accounts → Add account. Throughout Settings, the small info icon
after an option says what it does, with an example. To find a setting, start
typing, or press `Ctrl+F`: other words for it work too, such as "startup" for
Open at sign-in. `Enter` opens its page and lights it up.

Mail is stored in `mail.sqlite` in the app's local data folder
(`%LOCALAPPDATA%\dev.sparkrs.desktop` on Windows). Passwords and Google
and Microsoft sign-ins are kept in Windows Credential Manager under
`spark-rs`, never in files. Removing an account deletes its local mail and saved sign-in; nothing
is deleted on the server.

**Gmail.** There are two ways in, and both use `imap.gmail.com:993` and
`smtp.gmail.com:465`, checked before the account is saved:

- **With an app password.** Turn on 2-Step Verification, create one at
  <https://myaccount.google.com/apppasswords>, then choose **Gmail** and enter
  your address and the 16 letters.
- **With Google**, in your browser: choose **Gmail** → **Sign in with Google**.
  Leave every box ticked on Google's page: one opens your mail, the others your
  calendar, which an app password can't. This takes a Google client, which some
  builds come with; for the others, [make your own](#sign-in-with-google).

To move an account from its app password to Google sign-in, choose **Sign in
with Google** in its **…** menu in Settings → Accounts, or add it again with
your own client: its mail and settings stay, and the app password is deleted
from this computer. Google ends a sign-in when you change your password or
don't use it for six months; the account then says so, with **Sign in again**
next to it.

**Microsoft 365 (work or school).** This needs an app registration in your
organization's Microsoft Entra tenant (<https://entra.microsoft.com> → App
registrations → New registration). If you can't register apps, ask IT:

- Supported account types: this organizational directory only.
- Platform: **Mobile and desktop applications**, redirect URI
  `http://localhost` (any port matches; spark-rs picks a free one).
- API permissions, Microsoft Graph, delegated: `User.Read`,
  `Mail.ReadWrite`, `Mail.Send`, `Calendars.ReadWrite`, `offline_access`. If
  your tenant requires admin consent, IT has to grant it. For shared
  mailboxes, also `Mail.ReadWrite.Shared`, `Mail.Send.Shared` and
  `Calendars.ReadWrite.Shared`.
- No client secret: desktop apps are public clients.

Then choose **Microsoft 365** and enter the Application (client) ID and the
Directory (tenant) ID, or your domain such as `contoso.onmicrosoft.com`.
Your browser opens Microsoft's sign-in; when it's done the account appears.
Check your company's rules first: using your own mail client on work mail may
not be allowed, and neither may AI (see AI below).

**Microsoft 365 shared mailboxes.** A shared mailbox (like
`support@contoso.com`) your admin has given you Full Access to can be added
as an account of its own: fill in the Microsoft 365 form as above, put the
shared mailbox's address under **Shared mailbox**, and sign in as yourself.
Its mail and calendar sync like any account's, and mail you send from it
comes from its address, which needs the Send As permission on it.

**Other IMAP servers.** Choose **Other (IMAP)** and enter the servers. Ports
993 and 465 use TLS from the start; 143 and 587 use STARTTLS.

What syncs: the inbox (the newest 300 messages on Gmail/IMAP, the last 30
days on Microsoft 365), checked every two minutes and on demand. Scrolling
to the end of a list brings in older mail, 100 messages at a time (on
Microsoft 365, mail from before the first 30 days doesn't pick up changes
made in other apps, such as being read or moved). Done,
Delete, read and pinned go back to the server after the 6-second undo
window; Done archives (All Mail on Gmail). Snooze, Set Aside, reminders,
Priority and new-sender screening stay on this computer. On other IMAP
servers, spark-rs saves a copy of what you send to the Sent folder if the
server doesn't.

Ctrl+Z undoes your last change, and pressed again, the ones before it, each for
a minute. After the 6 seconds the server is told to put the mail back too. A
sent email can be undone only until it goes out, and a deleted draft for 5
seconds.

Drag the line between the list and the open email to make the list wider or
narrower. It stays that way on this computer; double-click the line to reset
it. A narrow list shows one label per email and how many more there are. To fit
more emails, choose Compact under Settings → Appearance → Row height: it leaves
out the line of preview, which a wide list then shows after the subject.

On IMAP servers, moving mail requires MOVE or UIDPLUS, and removing old
server drafts requires UIDPLUS. The app reports an error when safe removal
isn't supported.

Closing the composer saves the message to the account's Drafts folder
(it's also saved as you type), on this computer at once and on the server
with the next sync, so it works offline. Opening a draft from Drafts edits
it; sending it or Delete Draft removes it from the server too, and undoing
the send keeps it. If a send is permanently rejected, its latest content and
copied files return to Drafts. Sent and Drafts list who the mail is to.

A reply shows in its conversation the moment you send it, gray until the
server has really taken it. If it can't go out yet, it says "Not sent yet"
there while spark-rs keeps trying; Undo, or a server that refuses it, takes
it out again. A new email, a forward and a scheduled reply don't show in the
conversation you're reading.

A Send Later choice stays with a saved draft on this computer, including
after a restart or server sync. Click Schedule to queue it for delivery.
Reply and Reply All use the message's Reply-To addresses when present and
leave your own account out of the recipients.

Drag the floating composer's top edge, left edge or the corner between them to
resize it. It opens at that size from then on, on this computer; double-click
an edge to go back to the usual size.

The composer writes rich text, as Spark's does. Select some text for the
formatting bar (bold, italic, underline, strikethrough, link, text and
highlight color, lists, quote, indent, heading, font and size), or use
Spark's shortcuts, such as Ctrl+Shift+8 for a bulleted list and Ctrl+Shift+K
for a link. Ctrl+Shift+V pastes without the formatting. Pictures pasted or
dropped on what you're writing go in it, and the Image Size button under it
makes them Small, Medium or Large. Typing @ and a name links the person and
adds them to To; Undo takes them off again. A reply quotes the original
with its formatting.

The desktop composer checks spelling as you type in the subject and body.
Its offline English dictionary recognizes US, British, Canadian and
Australian spellings. It can fix a missing, extra or mistyped letter or a
pair of swapped letters. When there's no clear match, it leaves the word
alone. Try typing `archtecture` and pressing Space. To keep your original
spelling, press Backspace right away, then Space to carry on. Turn it off
on this computer under Settings → Composer → Autocorrect.

Templates are in Settings → Templates, and the template button in the
composer (or Ctrl+Shift+T) puts one in, under Recent once you've used it.
Placeholders fill in the first recipient's name and yours; a custom one
stays highlighted until you click it and type, and Send asks first if any
are left. "Create a New Template from draft" starts one from what you're
writing. Settings → Composer → Attachments with Replies makes replies take
the original's files always, never, or when you say so.

Make Default under Settings → Composer → Default email app registers
spark-rs as an email app, and Windows' Default apps opens for you to choose
it. Email links (`mailto:`) then start a new email in spark-rs, with the
addresses, subject and text they carry.

Signatures are in Settings → Signatures, where you write them or paste one
in (or edit the HTML). Each address starts new mail with its default: Most
recent (the signature last sent from it), No signature, or a particular one.
A reply takes the signature you used last in that conversation. In the
composer the signature sits under what you write and above the email you're
replying to or forwarding: the arrows at its left switch to another one or
hide it, and you can change it for that one email. Mail from the composer
goes out as HTML as well as plain text, with its pictures and the
signature's in the email.
Agents' email gets the account's signature too, unless they leave it off.

Attachments download as you open an email (Settings → Appearance →
Auto-download attachments; off, when you open or save one), also from
archived mail, and stay on this computer so they open at once next time:
up to 1 GB, the least recently used going first, and an account's going
with it.
Program files (`.exe`, `.js`, `.lnk` and the like) ask first, as Spark's do
("Open Anyway"), and downloaded files are marked as coming from the
internet, so Windows checks them and Office opens them in Protected View
(not pictures, which Photos would only ask about each time). Attach files with the paperclip,
Ctrl+Shift+A in the composer, or by dropping them on the window (pictures
dropped on the message itself go in it); forwards keep
the original's attachments. Messages over 10 MB are stored without their body
or file list.

Links in email open in your browser; `mailto:` links start a new email in
spark-rs. A link to another app (`zoommtg:`, `slack:`) asks first, and
script and file links (`javascript:`, `file:`) never open.

Ctrl+Shift+F (or Find in Conversation in the ⋯ menu) searches the open
conversation's emails, with Enter for the next match. The ⋯ menu also prints
the conversation, and each email's own ⋯ prints it, saves it as an .eml file,
copies it as Markdown, or copies everyone's addresses. Windows' print dialog
saves as PDF too (Microsoft Print to PDF).

Ctrl+Alt+N (or Open in a New Window in the ⋯ menu) opens the conversation in
a window of its own, which closes with Esc or once you're done with it.
With Settings → Appearance → Always open conversations in a new window, the
one-column layout does that for every conversation you open. Read to its
end, a conversation scrolls to a new email as it arrives.

Calendar invitations show as a card in place of the email: the date and time
in your time zone, who's invited and how they answered, the call to join,
the place and the description. Accept, Maybe or Decline emails your answer to
the organizer at once (there's no undo window), and Change lets you pick
another. Replies and cancellations show as a banner over the event. The email
itself is behind the ⋯ button under the card. Where spark-rs shows the
account's calendar (Microsoft 365, or Gmail signed in with Google), the answer
goes in that calendar, which tells the organizer.

### Sign in with Google

A build that doesn't come with a Google client (its Gmail form asks for an app
password first) can use one of your own. Making one is free:

1. Create a project at <https://console.cloud.google.com>, open **Google Auth
   Platform** in it, and fill in the app's name (`spark-rs`) and your address.
   The audience is **External**, or **Internal** if it's only for your own
   Google Workspace organization.
2. Under **Audience**, publish the app, so its status is **In production**.
   While it's **Testing**, only the test users you list can sign in, and
   Google signs them out every 7 days.
3. Turn on the [Google Calendar API](https://console.cloud.google.com/apis/library/calendar-json.googleapis.com)
   for the project. Mail works without it; the calendar doesn't.
4. Under **Clients**, create a client of the type **Desktop app**, and copy its
   client ID and client secret.
5. In spark-rs, choose **Gmail** → **Sign in with Google, using your own Google
   Cloud client**, and enter both.

Unless the app is internal or Google has verified it, Google warns that it
hasn't: choose **Advanced**, then **Go to spark-rs**. An unverified app can
have 100 users in all, which is plenty for yourself and your family.

To build a client into your own builds, set `SPARK_GOOGLE_CLIENT_ID` and
`SPARK_GOOGLE_CLIENT_SECRET` when compiling. Google doesn't treat a desktop
app's client secret as a secret, since everyone with the app has it, but it
still doesn't belong in the repository.

## Calendar

The Calendar button in the sidebar (it shows today's date) opens your
Microsoft 365 and Google calendars in Day, Week or Month view, with the
calendars you pick under Calendars. Clicking an event shows its details, a Join button for
Teams, Zoom or Meet calls, and Yes / Maybe / No, which answers it in your
calendar and tells the organizer. The calendar is read from Microsoft or Google when you
open it, every five minutes while it's open, and as you move to other weeks;
what was read stays on this computer, so it opens at once.

New event (Ctrl+E) opens Spark's editor: the calendar, title, all day or
the times, how it repeats (every day, week, month or year, or a custom rule,
ending never, after some times or on a date), an alert, free or busy, a
Teams call (Google Meet in a Google calendar), the people to invite, the place and a note. An event of your own
shows Edit and Delete in its details; for a repeating event they ask whether
to change only that occurrence, all of them, or it and those after it. Saving writes to your calendar at once, and Outlook
or Google mails the invitations and updates. Settings → Calendar has the length and
alerts new events start with.

On the grid, drag across empty time (or double-click it) for a new event
there; drag your own events to move them, by their top or bottom edge to
change their length, or into the all-day row and out of it. In Month view
they move to another day. Right-click an event for Edit, Duplicate, Copy,
Delete, your answer to an invitation and Show only this calendar, and
empty time for New Event and Paste Event.

Gmail accounts show their calendar when they're signed in with Google; one with
an app password shows only mail. If you signed in before spark-rs had Google
calendars, or left the calendar boxes on Google's page unticked, choose Sign in
on the calendar screen and tick them. If it says the Google Calendar API is
off, turn it on in the Google Cloud project
([step 3](#sign-in-with-google)).

Microsoft 365 accounts added before the calendar arrived signed in without
the calendar permission: add `Calendars.ReadWrite` to the app registration
(see above), then choose Sign in on the calendar screen.

At each event's alert time (the reminder Outlook or Google has for it), a Windows
notification says what starts and when, such as "Starts in 15 minutes at
10:00 AM". Snooze puts it off for 5, 10 or 30 minutes, and clicking it opens
the event in the calendar. An alert missed while spark-rs was closed or the
computer was asleep isn't shown late. Settings → Notifications → Calendar →
Event alerts turns them off.

A minute before each meeting, unless you pick another time, a pop-up shows at
the top of the screen, over your other windows, with a soft chime: who's in it, the time to go (then the time left), and
Join, which opens the call. Its other buttons open the meeting in the calendar,
copy the call link, snooze it for a minute and dismiss it; drag it to move it.
It stays until the meeting ends unless you dismiss it; once you've joined,
Join turns into a button that opens the call again. Your own Microsoft 365
and Google calendars pop up and alert, not the ones others share with you, and the pop-up
leaves out declined, canceled and all-day events, and by default events that
have no one else and no call link, like focus time. To catch meetings added
since you last looked, spark-rs reads the next two hours of your calendar every
five minutes, and the next two weeks every hour. Settings → Notifications →
Meeting pop-up sets when it shows (as the meeting starts, or 1, 2, 3, 5, 10 or
15 minutes before) or turns it off, turns its chime off and shows a sample.

## Notifications and the tray

Closing the window leaves spark-rs running in the notification area, still
syncing; click its icon to bring the window back, or right-click it to check
for mail or quit. Clicking a Windows notification opens the message.

In **Settings → Notifications**, **Smart** alerts you to mail from people.
Choose **All** to include automated mail and newsletters, **Priority** for
Priority senders and conversations, or **Off** to stop new mail alerts.
Sign-in codes can get through even from a new sender, with a button to copy
the code. Muted conversations, other mail waiting in New senders, the first
sync and older mail you scroll back to stay quiet.

By default the main window stays quiet while you're using it. Turn on
**Notify while using spark-rs** to get alerts for new mail, returning
snoozes and reminders while you work in the app. **Send test** checks
Windows notifications independently of your mail filters. If the banner
doesn't appear, check Notification Center and Do not disturb. You can also
turn off the sound, stop closing to the tray or start spark-rs in the
background when you sign in to Windows.

Starting spark-rs again while it runs brings the running window forward.

## Your phone

A server of your own notifies your phone of new mail and has your Inbox in a web
app, with your PC off too. It runs on a Linux computer that's always on: an old
PC, a Raspberry Pi with a 64-bit system, or a small rented server. Without one,
spark-rs works as it always has.

On the phone, the Inbox has the same cards as on your PC. The other lists and
your folders are a tap away, and Search looks through the mail here and on your
mail servers. Open an email from a list, or by tapping its notification, to read
it with its attachments. On a dark phone emails are dark too, as on your PC; the
few made to stay light keep a white background. Fingers do the rest:

- **Swipe** an email right to mark it Done, or further to delete it; left to
  snooze it, or further to pin it. The gear's settings change what each does.
- **Hold** one, or tap its circle, to choose several.
- **Pull down** to look for new mail now.
- The check on a card marks everything in it done.
- **Tap a card's heading** to fold it away. Folded, it says how many emails it
  has and who wrote, and it stays that way until you tap it again.

People who write for the first time wait in New senders: swipe right to accept
one, or left to block them, or use the buttons. Mail from someone you block goes
to Blocked in your mailbox, so it leaves your PC's Inbox too. An invitation shows
its event, to accept or decline right there, and newsletters have Unsubscribe on
top.

**Catch me up**, on top of the Inbox once an AI key is set up, reads what's
unread and tells you in a few lines: first what needs you, then what's good to
know, with the rest in one line. Each opens its email, and a swipe or its tick
marks it Done, as in the lists. It stays as you left it while you work through it,
and offers to add what came since.

The pencil starts a new message, and Reply is under every email. Write with
formatting, your signature, a template and files or photos attached, and send
now or later; Undo takes a message back for the first seconds. One you leave
unfinished goes to Drafts, where your PC finds it too. Messages waiting for
their time are in Folders, under Scheduled, and go out with your phone and PC
off.

**Remind me if nobody replies**, under what you write, brings an email you send
back at a time you choose, unless someone answers it first. **Remind me…** under
More does it for one you have: only if you haven't replied, or either way. When
its time comes, the email is in a Reminders card on top of the Inbox until you
mark it Done, and your phone tells you. Folders has a list of all reminders, to
change or remove them.

**Calendar** has your Microsoft 365 calendars, and those of Gmail accounts signed
in with Google. It opens at today: what's planned, what you haven't answered yet,
and Join for the call that's about to start. Swipe the day for the next one, or
the week over it for the next week, or tap a day; the dots under the days show
which are full. Tap an event for who's coming, its notes and the map, and to
accept or decline it. The plus adds one, with people to invite, a Teams or Meet
call, an alert and a repeat, and your own can be changed or deleted: only that
day, those after it too, or all. The three dots hide a calendar or go to a date.
An invitation in your mail has a link to its day, to see what else is on.

At the alert time each event has, your phone says what starts, when and where;
tap that to open the event. As on the PC, only your own calendars alert, not the
ones others share with you. Your PC still alerts too, and Snooze there puts off
only its own. **Alert me before events**, in the gear's settings, turns the
phone's off.

**Quiet times**, in the gear's settings, are hours when your phone leaves you
alone: nights, weekends, or any days and hours you pick. **Pause for now…** does
the same once, for an hour, until tomorrow or until a time you choose. New mail,
returning snoozes and reminders wait, and one notification sums them up when it's
over, without what you've read or dealt with by then. Sign-in codes, the
assistant's answers and an email that couldn't be sent still come, and so do
alerts before events, unless you turn those off for quiet times. The hours go by
the clock of the phone that opened the app last. Your PC has no quiet times yet.

AI writes with you, too. Under an email from someone, **Write a reply…** turns a
few of your words into an answer, and Interested, Not interested and Thanks need
none. While you write, the round button over the keyboard has Shorter,
Friendlier, More formal, Fix spelling, Longer, Rephrase, and Say how… for
anything else. They change the text you selected, or else all of it. Undo goes
back a step at a time, and nothing is sent until you send it.

**Assistant** is the AI Assistant your PC has, on your own AI key. Ask it to
find things in your mail and calendar, or to read a photo or file you attach;
its answers link to the emails they're based on. It writes drafts for you to open
and send, and asks before it changes anything. Ask AI under an open email asks
about that one. You read an answer while it's being written. Under it are the
emails it used, what it did to find out, Copy, and what you might ask next. An
answer goes on while the phone is locked, and a notification says when it's
there. A new chat lists the last few to go on with, and the rest are under the
clock. To set it up, open the gear's settings, paste your key under AI Assistant
and tap Save. The server keeps its own copy of the key, encrypted: your PC's
isn't used, and neither shows the other's chats. Catch me up and writing with AI
use that key as well.

**Connections**, in the gear's settings, lets the assistant use your other apps:
an ERP, a CRM, an issue tracker, anything with an
[MCP](https://modelcontextprotocol.io) server on the web. Tap **Connect an app**,
enter the app's MCP address (its help pages have it) and sign in on its own page,
or paste an API key if it gives you one. From then on you can ask about an email
"find out more about this job", and the assistant looks it up there. What only
looks goes ahead. Before anything is changed, a card shows all that would be sent,
for you to approve or skip. You can turn single tools off, have lookups ask too,
or let a change you trust go ahead. An app that doesn't say which of its tools
only look is judged by their names, and anything unclear asks.

On your PC the same is in Settings → Connections, once the PC is connected to
your server (see the next part). The server holds the sign-ins, encrypted, so an
app you connect on one device is there on all of them, with the same rules. What
the assistant finds goes to your AI provider, as your emails do, so connect only
apps whose data may go there. Some apps let in only programs they've approved,
and those can't be connected. For Fulcrum, the address is
`https://your-site.fulcrumpro.com/api/mcp`, and your user needs its Connect
OAuth permission.

### Your PC and your phone together

Connect the desktop app to your server, and what you do on your PC shows on your
phone, and the other way around. On the phone, open the gear's settings and tap
**Connect another device**, under Devices, for a pairing code. On your PC, open
Settings → Your server and enter it. The PC needs Tailscale too, and then
spark-rs finds the server's address by itself. Connect as many computers as you
like.

Mail, read, pins, Done and folders go through your mail servers, as always. What
only spark-rs knows goes through your server, in about a second: snooze, Set
Aside, muted conversations, reminders, Priority, senders you accepted, blocked or
moved to another category, templates and signatures. If you change the same thing
on both, the later change holds. The first time, the two are put together, so
what you had on either is on both. What's about an account only one of them has
waits until you add it to the other.

Your PC keeps its own copy of everything and gets mail straight from your mail
provider. With the server off, or your PC offline, it works as before, and both
catch up when they see each other again. Disconnect in the same place, or remove
the computer under Devices on the phone: your mail and settings stay on both, and
only stop following each other.

Rules, labels made in spark-rs, Auto-Labels, Auto-Drafts and AI settings still
stay on your PC. So mail a rule files away notifies your phone too, unless the
rule got to it first. Without connecting, only what goes through your mail
servers reaches the other: what you snooze, set aside or mute on the phone stays
in your PC's Inbox, and a reminder comes only where you set it.

### Setting it up

On the computer that's always on, run:

```sh
curl -fsSL https://github.com/Trillx/spark-rs/releases/latest/download/install-server.sh | sh
```

It asks a few questions, and goes through everything with you:

1. **Tailscale**, which gives the server an address only your own devices can
   open. It's installed and connected if it isn't yet.
2. **Your mail.** Bring the mailbox of a PC with spark-rs on it, or add your
   accounts right there. Passwords don't come along with a mailbox, so you sign
   in to each account once more.
3. **Keeping it running**, also while you're signed out and after a restart.
   It's shared with your devices at an HTTPS port nothing else uses.
4. **Your phone**, with a code to scan and a pairing code to enter. On an iPhone
   or iPad (iOS 16.4 or later), add the page to the Home Screen and open it from
   there, then tap **Turn on notifications**.

Stop whenever you like: `spark-server setup` goes on where it was. To update the
server, run the line above again.

Its settings (the gear) pick what notifies (mail from people, Priority mail, all
or nothing), what the number on the app's icon counts, the assistant's AI
provider, where mail from new senders waits, what swipes do and how long you can
undo sending, connect other apps, and list recent notifications, your accounts
and the devices that are let in. On the server, `spark-server add` adds a mail
account, `spark-server pair` gives a pairing code too, and `spark-server devices`
and `spark-server forget <number>` list them and lock one out. `journalctl
--user -u spark-server` has its log.

The browser maker's push service (Apple's or Google's, for example) carries each
notification encrypted for your phone, so it sees when one goes, not what it says.

Your mailbox's copy is in `~/.local/share/spark-server`, and so are the
assistant's chats, and the sign-ins (your other apps' too) and AI keys,
encrypted with the key in `~/.config/spark-server`. Whoever has both can read
your mail, so keep them apart in backups.

To build the server yourself instead, you need Rust and a C compiler:
`cargo install --locked --path apps/server`, then `spark-server setup`.

## Sidebar and folders

The sidebar starts as a narrow strip of icons. `/` or the ≡ button opens it
over the list, and Lock Sidebar keeps it open. Right under the Inbox is a top
section (Pins, Drafts, Sent, Trash at first), then Folders. Only the top
section shows in the narrow strip.

More opens every list you can add: shared lists like Snoozed, Spam, Blocked
and Recently Seen, smart folders (saved searches), and each account's own
folders and Gmail labels. Clicking one opens it and keeps it under Recents;
Ctrl-click or the star adds it to the sidebar. Right-click an entry, there or
in the sidebar, to move it to the top, hide its counter, give it an icon or a
color, or rename or delete a folder.

"Icon…" in that menu gives a folder, smart folder or Auto-Label one of about
50 icons (search them by name) or any emoji, typed, pasted or picked, and a
color. It shows wherever the folder does: the sidebar, More, the Move picker
and a starred folder's Inbox card. In the narrow strip, a folder without an
icon of its own shows a folder with the first letters of its name, and its
tooltip has the full name, and the account when there are several.

New Folder is in the sidebar's Folders section, under each account's folders
in More, and in the right-click menus of a folder (New Subfolder too) and of
the Folders heading. It creates the folder on the server, in the account you
pick when there are several, and adds it to the sidebar. The search field's
Save button turns a search into a smart folder, and Edit Search… in the smart
folder's right-click menu changes it later.

Your own labels, like "PO" or "Family", are listed under Labels beside the
Auto-Labels: press L on an email to add one or make a new one, drag the email
onto a label, or set them up in Settings → Labels.

Drag entries in the open sidebar to reorder them or move them between the top
section and Folders; Recents can be dragged into either. Drag an email from
the list onto a folder (of its own account) to move it there, or onto Inbox,
Archive, Trash or Pins; this works on the narrow strip's icons too, and Undo
puts it back. With more than one account, the Inbox and the shared lists
(Sent, Drafts, Archive, Trash, Spam, Snoozed, Pins…) expand into a row per
account that shows just that account's mail.

While you're in one account's inbox, every list you open from there (Set
Aside, Reminders, Pins, labels, smart folders…) shows only that account's
mail, and so do the sidebar's counters, Mark All as Read and Empty. The list's
title names the account. Click Inbox to go back to all accounts.

Moving an email to a folder moves it on the server once the undo window
passes. On Gmail, folders are labels: moving between them swaps the labels,
and the email keeps its other labels.

A folder shows its newest 200 messages, and 100 more each time you scroll
to the end. Folders in the sidebar stay in sync, as does the one that's
open; others are fetched when opened.

## Rules

Settings → Rules sorts new mail for you, in any account: Gmail, Microsoft 365
and IMAP alike. A rule has conditions (who an email is from or to, its
subject, its text, its files, its category, its label) and what to do with
mail that matches, for example "from @vendor.example with PO in the subject:
move to PO Reports".

A rule can move an email to one of your folders, mark it Done, put one of your
labels on it, mark it Priority, pin it, mark it as read, or mute its
conversation. It can't delete, forward or answer mail, so whatever a rule
does can be undone.

Make one from scratch, from an example, or from an email you have: right-click
it and choose **Create Rule from This Email…**. Or say what you want in your
own words, like "Move invoices from acme.com to Finance and mark them as
Priority", and AI fills in the rule for you to check before you save it. It's
sent what you typed and the names of your accounts, folders and labels, and
nothing of your email.

- **When they run.** As mail arrives, while spark-rs is open or in the
  notification area. What came while it was closed is sorted when it starts.
  A new rule, or one you turn back on, sorts mail that arrives from then on;
  the mail an account comes with when you add it is left as it is.
- **Mail that's here already.** The rule builder shows which emails in your
  Inbox a rule matches, and can run it on them if you want.
- **Order.** Rules run from top to bottom, and every rule that matches does
  its part. If two of them move an email (to a folder, or to Done), the higher
  one wins. A rule can also stop the ones below it.
- **Labels.** AI labels an email a moment after it arrives, so a rule that asks
  for a label runs when the label goes on, whether AI, you or another rule put
  it there. It won't move mail that you or another rule moved meanwhile. AI
  only looks at mail in the Inbox, so an email a rule moved out of it gets no
  Auto-Label, none of your labels from AI, and no Auto-Draft.
- **New senders.** Mail from a sender waiting in the Gatekeeper is sorted once
  you accept them.
- **Notifications.** Mail a rule moves out of the Inbox doesn't notify, unless
  the rule says **Notify me anyway**. That also covers mail Settings →
  Notifications would leave out. It still respects **Off** and **Notify
  while using spark-rs**.

**Undo.** A log keeps what each rule did to which email for 90 days (the last
5,000 at most). Undoing an entry puts the email back as it was: in the Inbox,
unread, without the label or the pin. Anything you changed yourself since then
stays, so an email you moved somewhere else isn't moved back. Rules don't sort
that email again.

If a folder, label or account a rule uses is deleted, the rule says so in
Settings, and the rest of it keeps working.

## Commands and shortcuts

Ctrl+K opens the Command Center, which has every command: type part of its
name. The best match comes first, and the commands you used last are under
Recent (never one that sends, deletes or blocks). It also changes the theme.
While you're writing an email it starts with what the composer can do, such as
attaching files or adding Cc, and typing goes on where it was when you close it.

Press ? for the list of keyboard shortcuts, and type in it to find one. In a
text field, where ? is only a question mark, it's Keyboard shortcuts in Ctrl+K.
J and K move to the next and previous email, as the arrows do; with Shift they
select as they go.

## The email menu

Right-click an email anywhere it's listed (the Inbox's cards and lists, a
folder, search results, new senders, the Home Screen) for what you can do with
it, each with its shortcut: reply, mark as Done, snooze, get reminded of it,
move it to a recent or a new folder, put your labels on it or take them off,
make a rule from it, block the sender, open it in its own window. The Menu key or
Shift+F10 opens the same menu for the current email. In an open conversation,
right-click the subject for the conversation, or an email's header for that
email: replying, moving to Trash and blocking the sender are then about that
one.

With several emails selected (Ctrl- or Shift-click), a right-click on one of
them acts on them all; a right-click on another email acts on that one and
leaves the selection alone. Arrows, Enter, Esc and an entry's first letters
work in the menu. In the text of an email, and in text fields, a right-click
still opens the usual menu for copying and pasting.

## Search

Ctrl+F opens the search field at the top of the list. spark-rs keeps a
full-text index of the mail it has stored (senders, recipients, subjects and
text), so a search finds words anywhere in a message, ignoring case and
accents. Each word matches the start of a word ("invo" finds "Invoice"),
"quoted words" have to appear together, and `from:`, `has:attachment`,
`is:unread` and `date:today` narrow the results, newest first.

Results from this computer show at once. A second after you stop typing, the
search also goes to every account's server, as in Spark, for mail spark-rs
hasn't fetched yet: Microsoft 365 through Graph's `$search`, Gmail in its own
search syntax, and other IMAP servers with `SEARCH`. Up to 100 of the newest
hits per place are fetched and stored, so they show in the results and are
found locally from then on. Gmail and IMAP search the inbox and the archive
folder; Microsoft 365 searches every folder except Deleted Items, Junk Email
and Drafts. Searches with only filters, or for today's mail, stay local.

## AI

The +AI features use your own AI provider, set up in Settings → AI:

- **Anthropic** (Claude) or **OpenAI**: enter your API key and the model.
  Anthropic starts with Claude Opus 5.5.
- **Custom**, for any server with the OpenAI Chat Completions API: enter its
  base URL, such as `http://localhost:11434/v1` for Ollama on your own
  computer, and the model. The key is optional, since local servers usually
  don't need one.

Test connection checks the key and the base URL by loading the provider's
models, which the Model field then suggests. It doesn't try the model itself,
so a misspelled model name shows up only when you first use +AI. The key is
kept in Windows Credential Manager, not in a settings file.

- **+AI Summary** in the toolbar puts a summary under the email: Short
  (`Ctrl+Shift+S`), Detailed (`Ctrl+Shift+D`) or Action Points
  (`Ctrl+Shift+A`; in the composer it attaches files instead).
- **Quick replies** (Interested, Not interested, Thanks) start a reply that AI
  writes. They're under the latest email in a conversation when it's from a
  person rather than a newsletter or notification, isn't one you sent, and
  isn't waiting in the Gatekeeper.
- **Selected text** in an email gets a small bar over it. **Reply to this**
  takes your comment on that part, and AI writes the reply from it. **Explain**
  and **Ask AI** put it to the AI Assistant.
- **+AI in the composer** writes an email from a few words, or rephrases,
  shortens, expands or proofreads what you've written, changes its tone, or
  changes it the way you describe.

### AI Assistant

**Ask me anything...** at the bottom right of the mail (or `Ctrl+Shift+C`, or
AI Assistant in `Ctrl+K`) opens a chat beside your mail. While an email is
open, the button is only its icon. Hover over it for a few questions to start
with. The assistant searches and reads your
email and looks at your calendar to answer. Each email it relies on is a
small number in the answer, listed under Sources, and clicking one opens
that email. "This email" means the one open in the reader.

When the answer is in a file, it opens the file: pictures and screenshots,
PDFs, Word, Excel, PowerPoint and OpenDocument files, CSV, text, web pages and
attached emails, also the pictures in an email's text. Ask "which of these
invoices are due this week?" and it reads the invoices. The files it read are
listed under the answer, and clicking one opens it. Pictures and PDFs are shown to the model as
they are, so scans and handwriting work with a model that sees pictures. PDF
pages are shown to Anthropic, OpenAI and OpenRouter models; others get a PDF's
text. It reads files up to 40 MB, long ones in parts, and can't read HEIC
photos, old Word and PowerPoint files (.doc, .ppt), CAD files, audio or video;
of a zip it sees the list of files.

You can attach files to a question too. The paperclip in the chat box lists
the attachments of the open conversation and takes files from your computer.
You can also drop files on the chat, paste a screenshot into it, or click Ask
AI on an attachment in an email. Then ask about them, or press Enter with
nothing typed for a summary. A question takes up to 10 files. The chat keeps
its own copy of files that aren't from an email.

With a server of your own, it can use your other apps too, such as your ERP or
CRM: connect them in Settings → Connections, and ask it to find out more about
an email there. See Connections under the phone app for how that works.

Ask it to tidy up and it proposes the change on a card: mark emails Done,
snooze, pin, set aside or delete them, set or clear reminders, or accept or
block senders. Ask it to add something to your calendar, such as a webinar
from an email, and the card shows the event, when it is on your clock and which calendar it goes in; it
gets your usual length and alert from Settings → Calendar, and invites no one.
Events go in Microsoft 365 and Google calendars. Nothing changes until you click
Approve. When it writes an email or a reply, it
shows a draft with **Open Draft**, which opens it in the composer for you to
edit and send. The assistant can't send email itself.

Stop ends an answer early. **Start new chat** clears the panel, and **View
past chats** brings back an earlier chat, which you can continue or delete.
Chats are saved on your computer, with the files you attached and the pictures
and PDFs the assistant opened in them; the 50 most recent are kept.

### Labels

You can make labels of your own, each with a name and a color, and put as many
on an email as you like, beside its Auto-Label. A label never moves an email.
When you take one off, nothing puts it back but you.

You put them on by hand, a rule can, and so can AI: describe what mail a label
is for, turn on **Let AI add it to new mail**, and AI puts it on new Inbox mail
that fits. That works with Auto-Labels on or off, on the same AI model. Mail
that came before you turned it on stays as it is.

Where your labels go depends on the account:

- **Gmail** gets them as Gmail labels, and **Microsoft 365** as Outlook
  categories. A label you put on or take off here shows in Gmail or Outlook,
  and one you put on or take off there, or on another computer, shows here
  after the next sync. Gmail's label changes on archived email show once
  Archive or the label's own folder syncs.
- **Other IMAP servers** have nothing like them, so there your labels stay in
  spark-rs, on this computer.

Labels aren't created from Gmail's or Outlook's: make one here with the same
name, in capitals or not, and the email that has it there gets it here. Colors
stay on this computer. Renaming a label renames it on the email you have here,
and deleting it takes it off that email. Email spark-rs hasn't downloaded keeps
the old one in Gmail or Outlook, and Gmail keeps the old label in its list.

Names go up to 50 characters. They can't have `/ , ; " \ * %` in them or be a
name Gmail, Outlook or spark-rs uses itself, such as Inbox, Important or To
respond.

### Auto-Labels and Auto-Drafts

Settings → Inbox Automation turns these on for each account. Both are off
until you do.

- **Auto-Labels** give each new Inbox email one of Spark's labels: To
  respond, FYI, Comment, Notification, Meeting update, Actioned, Marketing or
  News. The label shows on the email, each label has a list you can keep in
  the sidebar, and you can change or remove it from the conversation. Gmail
  gets them as Gmail labels and Microsoft 365 as Outlook categories, so they
  show in your other mail apps too; other IMAP servers keep them in spark-rs
  only. When you turn Auto-Labels on, the past week's mail is labeled too.
  Replying to a To respond conversation makes it Actioned.
- **Auto-Drafts** write a reply to new mail that needs one. It waits in
  Drafts and under the email, signed with your signature, and nothing is
  sent until you send it. When an email asks you to choose, such as yes or no
  or one time or another, there are up to three replies to pick from. Custom
  instructions change how drafts are written, senders you list never get one,
  and drafts you don't touch are deleted after 7 days (you can change this).
  Senders waiting in the Gatekeeper get none unless you turn that on. Any
  email's menu has **Auto-Draft a Reply** to get one on request.

Sorting runs on every new email, so you can give inbox automation a smaller,
cheaper model than the one in Settings → AI.

Your provider gets only what you use AI on, under its terms. A summary sends
the email's sender, date, subject and text. The composer sends what you ask
for, the draft or the part you selected, the email you're replying to or
forwarding, and, when no signature follows, your name for the sign-off.
The AI Assistant sends your question and the files you attach to it, the date
and time, the subject and sender of the email open in the reader and the names
of its attachments, and what its tools find while it answers: the sender,
subject, date and snippet of emails it searches or lists, the full text of
emails it reads, the attachments and pictures it opens, and your calendar
events for the days it checks. A file goes as its text, or as the picture or
PDF itself. The rest of a chat goes too when you continue it. What it finds in the
apps you connected goes to your provider as well, and the app gets what the
assistant looks up or changes there.
Nothing is sent in the background unless you turn on Inbox Automation: then
each new Inbox email in those accounts is sent (sender, recipients, date,
subject and text, a few at a time), and for a draft, the earlier emails of
its conversation, your instructions and your name. Check your employer's
policy before using AI on work mail.

## AI agents

Agents on this computer, such as Claude Code, Codex and Hermes, can work
with your mail through `spark-cli`. Its commands follow the Spark CLI's
names and flags, so agents and skills written for Spark find their way:

```bash
spark-cli emails --filter "category:priority is:unread"
spark-cli search "bracket price"
spark-cli thread 1114
spark-cli draft --reply-to 1114 --body "Thanks, that works."
spark-cli action archive 1114 1120
spark-cli events --week
spark-cli history
```

Add `--json` to any command for JSON. Agents can also run it as an MCP
server (`spark-cli mcp`), where each command is a tool. spark-cli also
carries skills for agents: one that teaches the commands, recipes for jobs
such as a morning briefing, inbox triage, chasing replies, meeting prep, a
person brief or a receipts roundup, and roles (assistant, founder,
freelancer, sales, project lead). `spark-cli skill --list` shows them and
`spark-cli skill --install <folder> --all` installs them into an agent's
skills folder. Agents see nothing until you choose what they may do in each
account under Settings → Agents:

- **Read**: list, search and read mail and attachments, and see the
  calendar, contacts and templates.
- **Triage**: also write drafts, archive, pin, snooze, move or delete mail,
  set reminders, change a sender's category or Priority, and (with triage in every
  account) accept or block senders and domains. Changes reach the server
  after the usual undo window.
- **Send**: also send drafts as you, schedule them, and make, change or
  answer calendar events. spark-rs holds each email for 30 seconds and
  shows it with Undo (or a notification while the window is hidden).

Settings → Agents also lists what agents did, kept on your computer for 30
days, with Undo for what they changed (`spark-cli history undo <id>` does
the same). The page has the command that connects each agent, for example
`claude mcp add --scope user spark-rs -- "<path>\spark-cli.exe" mcp`.
`spark-cli` reaches the running app over a loopback port with a token that
only your Windows account can read, and starts spark-rs in the background if
it isn't running. `spark-cli status` says what agents may do. Spark's team,
shared-inbox and meeting-notes commands have nothing behind them here.
Emails are written by other people and can contain text aimed at agents, so
allow sending only if you trust the agents you use.

## Layout

```
crates/store              SQLite storage: accounts, messages, folders, outbox, drafts, signatures (bundled SQLite with FTS5)
crates/mail               IMAP/SMTP and Microsoft Graph: sync, sending, Microsoft sign-in
crates/ai                 bring-your-own-key AI client (Anthropic, OpenAI-compatible)
crates/assistant          the AI Assistant for the desktop app and the phone app: its chats, tools and settings
crates/mcp                MCP client: signs in to other apps and runs their tools for the assistant
crates/link               connects the desktop app to the user's spark-server and keeps the two in step
crates/documents          reads attachments for the AI Assistant: pictures, PDFs, Office files, text
crates/alerts             which new mail and events notify and when it's quiet, and what the notification says
crates/agent              how spark-cli reaches the running app (loopback port + token)
apps/cli                  spark-cli: the command line and MCP server for AI agents, plus headless dev checks
apps/desktop              desktop app UI: React + Tailwind + daisyUI (Vite)
apps/desktop/src-tauri    desktop app shell (Tauri 2): accounts, sync workers, demo mailbox
apps/server               spark-server: new mail's notifications and your mail on phones, from an always-on Linux computer
tools/cross               Docker image for building Windows binaries on Linux
tools/server              what installs spark-server from a release
```

## Building

Everything builds in a Docker image, so the host needs nothing besides
Docker. The first run builds the image (a few minutes). On the first Windows
build, cargo-xwin downloads the MSVC CRT and Windows SDK (about 5 GB, cached in
`~/.cache/spark-rs-cross`); using those means accepting Microsoft's license
terms for them.

```sh
# Desktop UI first (Node on the host): spark-desktop embeds apps/desktop/dist
# and doesn't compile without it
(cd apps/desktop && npm install && npm run build)
(cd apps/desktop && npm run dev)   # UI alone in a browser at localhost:1420; choose "Explore with sample mail"

# Linux: lint, test, run
tools/cross/run.sh cargo clippy --workspace --all-targets -- -D warnings
tools/cross/run.sh cargo test --workspace
tools/cross/run.sh cargo run -p spark-cli -- doctor

# IMAP/SMTP end-to-end test against GreenMail (setup in crates/mail/tests/greenmail.rs)
SPARK_CROSS_DOCKER_ARGS='--network spark-test -e SPARK_TEST_GREENMAIL=spark-greenmail' \
  tools/cross/run.sh cargo test -p spark-mail --test greenmail

# Windows on ARM
tools/cross/run.sh cargo xwin build --release --target aarch64-pc-windows-msvc -p spark-desktop -p spark-cli
# → target/aarch64-pc-windows-msvc/release/{spark-desktop,spark-cli}.exe

# Windows x64
tools/cross/run.sh cargo xwin build --release --target x86_64-pc-windows-msvc -p spark-desktop -p spark-cli
# → target/x86_64-pc-windows-msvc/release/{spark-desktop,spark-cli}.exe
```

`spark-desktop.exe` is a single file with the UI embedded; it needs the
WebView2 runtime, which Windows 11 includes. On the Windows machine,
`spark-cli.exe doctor` checks that SQLite, TLS and networking work there.

### Natively on Windows ARM64

On an ARM64 Windows machine you can skip Docker. You need rustup, Node,
Visual Studio Build Tools 2022 with the **MSVC ARM64 build tools**, and
clang-cl: aws-lc-sys won't build with MSVC's `cl` on ARM64. Either install
LLVM (`winget install LLVM.LLVM`) or add the **C++ Clang Compiler for
Windows** component to the Build Tools. `tools\win-arm64\cargo.cmd` runs
cargo in the ARM64 build environment with clang-cl; it finds cargo in
`%USERPROFILE%\.cargo\bin` and LLVM in its default folder when they aren't on
`PATH`.

From the repo root, in cmd or PowerShell:

```
cd apps\desktop
npm install
npm run build
cd ..\..
tools\win-arm64\cargo.cmd clippy --workspace --all-targets -- -D warnings
tools\win-arm64\cargo.cmd test --workspace
tools\win-arm64\cargo.cmd build --release -p spark-desktop -p spark-cli
```

The binaries land in `target\release\`.

For the GreenMail test without Docker, run the standalone jar with Java 17+
(`java -Dgreenmail.setup.test.all -Dgreenmail.hostname=127.0.0.1
-Dgreenmail.auth.disabled -jar greenmail-standalone-2.1.5.jar`, from Maven
Central) and set `SPARK_TEST_GREENMAIL=127.0.0.1` before `cargo.cmd test`. If
its ports are taken, move them and set `SPARK_TEST_GREENMAIL_PORTS="imap,smtp"`.

TLS uses rustls with the aws-lc-rs backend. Don't switch it to `ring`: ring's
build forces plain `clang` on ARM64 Windows, which fails with cargo-xwin's
MSVC-style flags.

## Releases

Development happens on GitCafe (<https://git.cafe/michael/spark-rs>). GitHub
(<https://github.com/Trillx/spark-rs>) is a read-only mirror that exists for
its release downloads. `.github/workflows/mirror.yml` copies `main` across;
anything pushed to GitHub directly is overwritten. A systemd user timer on
the development server checks every minute and triggers that workflow when
the branches differ. GitHub's scheduled mirror remains a fallback, but its
schedule can be delayed for hours. Install the timer with
`bash tools/mirror/install.sh` after logging in with `gh auth login` on that
server. Its status and logs are available with
`systemctl --user status spark-rs-mirror.timer` and
`journalctl --user -u spark-rs-mirror.service`.

Every push that changes the app produces an installer build for ARM64 and
x64, numbered `X.Y.Z+N`. N counts app-changing commits along main's
first-parent history; `tools/release/manifest.py` owns the path filter. Keep
main's history intact: build numbers must increase and Windows caps them at
65535. CI refuses publication if that condition fails.

CI runs clippy and workspace tests, then builds the UI and both
signed-for-update installers through `tools/cross/run.sh`. On real ARM64 and
x64 Windows runners it installs each, runs the installed `spark-cli doctor`,
replaces a running CLI in update mode, and checks that data survives an
ordinary uninstall. It also builds spark-server for x64 and ARM64 Linux, as one
file each that needs nothing installed, and installs it with
`tools/server/install.sh`. Only then does it publish a GitHub build with
`latest.json`. The latest 20 ordinary builds and all named releases are kept.

For a named release, bump the version in `apps/desktop/src-tauri/tauri.conf.json`,
`apps/desktop/src-tauri/Cargo.toml` and `apps/desktop/package.json` (they must
match) and push to `main`. That build is named `v<version>`; subsequent builds
use `build-N`. Both feed the same updater. To trigger either workflow by hand,
use `gh workflow run mirror.yml -R Trillx/spark-rs` (or `release.yml`).

The updater key and its password live in the GitHub Actions secrets
`TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. With
`SPARK_GOOGLE_CLIENT_ID` and `SPARK_GOOGLE_CLIENT_SECRET` there too, releases
come with [Sign in with Google](#sign-in-with-google).
Keep a backup of both in the owner's password manager. The matching public
key is committed in `tauri.conf.json`. Never commit the private key or its
password. Losing them requires a new key and a manual reinstall for users;
existing installed copies won't accept updates signed by a replacement key.

## License

spark-rs is open source under the
[MIT License](https://git.cafe/michael/spark-rs/blob/main/LICENSE): you can
use, change and share it freely, as long as the copyright notice stays
with it.

The offline dictionary uses the [English Speller Database](https://wordlist.aspell.net/)
and SCOWL. [Dictionary credits and licenses](apps/desktop/dictionary/NOTICE.txt)
are also in Settings → About.

---

<sub>spark-rs is an independent project. It isn't affiliated with or endorsed
by Readdle, which makes Spark.</sub>
