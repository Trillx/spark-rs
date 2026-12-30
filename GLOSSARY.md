# spark-rs

Spark-style email for Windows. These terms cover how a copy of spark-rs gets
onto a computer and stays current, how it sorts mail, and how other devices
reach it.

## Language

### Getting spark-rs

**Installer**:
The Windows setup program, with its wizard, that puts spark-rs on a computer for the current user.
_Avoid_: Install wizard, setup.exe, zip

**First-run setup**:
The steps spark-rs walks a new user through in the app before their first mailbox opens.
_Avoid_: Onboarding, install wizard, welcome screen

**Demo mailbox**:
The sample mail spark-rs shows when no real account has been added.
_Avoid_: Demo mode, sample data

### Staying current

**Build**:
An installable copy of spark-rs made from one commit on `main` that changes the app.
_Avoid_: Nightly, snapshot, artifact

**Update**:
Replacing the installed copy with a newer build, when the user chooses to.
_Avoid_: Upgrade, patch

**Commits behind**:
How many app-changing commits the newest build has that the installed copy doesn't.
_Avoid_: Out of date, versions behind

**Release**:
A build whose version number was bumped, which gets a name and release notes.
_Avoid_: Stable, channel

### Sorting mail

**Rule**:
What the user set to happen to new mail that meets its conditions. Rules run in spark-rs, not on the mail server.
_Avoid_: Filter, server rule, automation

**Label**:
A name and color the user made to put on emails, as many on one as they like. It never moves an email.
_Avoid_: Tag, category, Gmail label

**Auto-Label**:
The one built-in label AI gives an email, such as To respond or FYI.
_Avoid_: Smart label, AI label

**Folder**:
A place on the mail server an email is in, one at a time.
_Avoid_: Label, mailbox

**Smart folder**:
A saved search, shown as a list. No email is kept in it.
_Avoid_: Virtual folder, saved search

### Other devices

**Server**:
A Linux computer of the user's own that's always on and runs `spark-server`.
_Avoid_: Cloud, relay, sync server

**Server setup**:
The questions `spark-server setup` asks in the terminal, from a new server to
notifications on a phone. The desktop app's own is the first-run setup.
_Avoid_: Wizard, onboarding, install

**Device**:
A phone or computer the server lets in: a browser with its web app, or a connected computer.
_Avoid_: Client, session

**Connected computer**:
A computer whose spark-rs is connected to the server, in Settings → Your server.
_Avoid_: Linked, synced, client

**Shared state**:
What only spark-rs knows, kept the same on the server and connected computers: snooze, Set Aside, Priority, reminders, decisions about senders, templates and the like. Not mail, which each has from the mail server.
_Avoid_: Sync data, metadata

**Phone app**:
The web app the server gives its devices: the lists, search, the reader, the composer, reminders, the calendar, the AI Assistant and settings.
_Avoid_: PWA, mobile app, webapp

**Quiet time**:
Hours on some days of the week in which nothing notifies the user's phones; what came is told of once they're over. A pause does the same once, until a time.
_Avoid_: Do not disturb, quiet hours, focus

**Brief**:
What Catch me up tells in the phone app: the unread emails that need the user, those good to know, and the rest in a line, written by AI.
_Avoid_: Digest, summary (that's of one conversation)

**Connection**:
Another app the user signed in to for the AI Assistant, over MCP. It's the server's, so all its devices have it.
_Avoid_: Integration, plugin, connector, MCP server (that's the app's side)

**Pairing code**:
The code from the server, or from a device that's in, that lets one device in, once, for ten minutes.
_Avoid_: Password, PIN, token
