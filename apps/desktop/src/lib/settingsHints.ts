// What the info icons in Settings say: what a setting does beyond its own
// line on the page, and an example. Kept together so they're easy to review;
// each was written from the code behind the setting, so a change there may
// need one here. Names and addresses are made up.

/** A tip on an info icon (`Hint`). */
export interface HintText {
  /** A sentence or two on what it does. */
  text: string;
  /** What happens in one concrete case. Shown under "Example". */
  example: string;
}

export const HINTS = {
  accounts: {
    label: {
      text: "Your name for the account. With more than one account, notifications say it too, so you can tell which one the mail came to.",
      example: "Call them Work and Personal, and a notification for a work email ends with \"Work\".",
    },
    appPassword: {
      text: "A separate password that Google makes for one app. Your usual Google password doesn't work here.",
      example: "Google shows \"abcd efgh ijkl mnop\". Paste it with or without the spaces.",
    },
    googleClient: {
      text: "Tells Google which app is signing in. It's in Google Cloud, under Clients, on the client you made. Google counts the sign-ins as that client's.",
      example: "It looks like 1234567890-abc123def456.apps.googleusercontent.com.",
    },
    microsoftClient: {
      text: "Tells Microsoft which app is signing in. It's on the app registration's Overview page. If you can't open the admin center, ask IT for it.",
      example: "It looks like 1a2b3c4d-0000-1111-2222-333344445555.",
    },
    microsoftTenant: {
      text: "Tells Microsoft which organization you sign in to. It's on the same Overview page, under the client ID.",
      example: "If your work address is ana@example.com, entering example.com usually does it.",
    },
    sharedMailbox: {
      text: "The shared mailbox becomes an account of its own here, with its own mail and calendar. Mail you send from it comes from its address, if your admin allows that.",
      example: "Enter support@example.com and sign in as ana@example.com. Your replies there come from support@example.com.",
    },
    imapPassword: {
      text: "The password for this mailbox. Some providers want an app password here instead of your usual one, mostly when you sign in to them with a code.",
      example: "If your usual password is refused, look for \"app passwords\" in your provider's security settings.",
    },
    imapServer: {
      text: "Where your mail is read from. Left empty, spark-rs tries \"imap.\" and the end of your address. Your provider's help pages have the right name.",
      example: "For ana@example.com, it tries imap.example.com.",
    },
    smtpServer: {
      text: "Where your mail is sent through. Left empty, spark-rs tries \"smtp.\" and the end of your address.",
      example: "For ana@example.com, it tries smtp.example.com.",
    },
  },
  server: {
    shared: {
      text: "Changes go both ways as you make them. If one of the two was off, it catches up later, and the later change to the same thing holds.",
      example: "You snooze an email on your phone at lunch. Back at your desk, it's snoozed here too, until the same time.",
    },
    code: {
      text: "Lets this computer in, once, within 10 minutes. The server can make one too: run spark-server pair there.",
      example: "Your phone shows K7RM-2XQD. Type it here with or without the dash.",
    },
  },
  connections: {
    address: {
      text: "Where an app lets AI assistants in. Look for \"MCP\" or \"Connect to Claude\" on its help pages. It has to be on the web and start with https://.",
      example: "For Fulcrum it's https://your-site.fulcrumpro.com/api/mcp, with your own site's name.",
    },
    lookups: {
      text: "Tools that only read, such as finding a job. An app that doesn't say which ones those are is judged by their names, and unclear ones count as changes.",
      example: "You ask where job 1042 is. With Goes ahead, the assistant looks it up and answers right away.",
    },
    changes: {
      text: "Before anything changes in the app, a card shows all that would be sent, for you to approve or skip. You can let single tools go ahead below.",
      example: "You ask to move a job a week. A card shows the job and its new date, and nothing happens until you approve.",
    },
  },
  composer: {
    autocorrect: {
      text: "The dictionary recognizes US, British, Canadian and Australian spellings. If two corrections look equally likely, your word stays as typed.",
      example: "Type “archtecture” and press Space. It changes to “architecture”.",
    },
    undoSend: {
      text: "The email waits on this computer until the time is up. Undo stops it and opens it again for you to change. Emails you schedule go out at the time you picked.",
      example: "At 30 seconds, you spot a wrong price right after pressing Send. Press Undo, fix it and send it again.",
    },
    sendAndDone: {
      text: "This is only how replies start. You can switch it off in any reply before you send it. New emails and forwards aren't affected.",
      example: "You answer Ana Ruiz about Invoice 1042, and that email leaves your Inbox as your reply goes out.",
    },
    replyAttachments: {
      text: "Ask Every Time lists the files as you start the reply. Forwards always take the files along, whatever you choose here.",
      example: "Ana Ruiz sends Invoice 1042.pdf. With Always include, your reply has the PDF attached too.",
    },
    defaultApp: {
      text: "This is for email addresses you click outside spark-rs. The new email starts with the address, and with the subject and text if the link has them.",
      example: "Clicking hello@example.com on a website opens a new email here, addressed to it.",
    },
    autoCc: {
      text: "They show in the composer, where you can take them off for one email. If you change From, that account's addresses take their place. Put a comma between several.",
      example: "Put archive@example.com in Bcc for Work, and it gets a copy of everything you send from Work, without the others seeing it.",
    },
    gifKey: {
      text: "A key is a line of letters and numbers that lets spark-rs search GIPHY for you. Without one, the GIF button asks for it.",
      example: "Save a key, press the GIF button in an email, search \"thank you\" and click one to put it in.",
    },
    suggestRecipients: {
      text: "The people you write to come first, then the people who write to you. They come from the mail on this computer.",
      example: "Type \"an\" in To, and Ana Ruiz <ana@example.com> comes up.",
    },
  },
  signatures: {
    defaults: {
      text: "New emails and forwards start with it. A reply takes the signature you last used in that conversation. With No signature, replies go without one too.",
      example: "ana@example.com can start with your full work signature, and ana@home.example.com with just \"Ana\".",
    },
  },
  templates: {
    order: {
      text: "The composer lists them in this order, with the last three you used on top. Use Move Up and Move Down in a template's ⋯ menu to change it.",
      example: "Move \"Payment reminder\" to the top if you send it every week.",
    },
    placeholder: {
      text: "Names are filled in when you use the template. A custom placeholder stays highlighted for you to type over, and Send asks first if one is left.",
      example: "\"Hi (Recipient's first name)\" becomes \"Hi Ana\" in an email to Ana Ruiz.",
    },
  },
  ai: {
    provider: {
      text: "Who runs the AI. They get the text you use AI on, and bill you for it. With Custom, that can be a program on your own computer.",
      example: "Run Ollama on this computer, choose Custom, and the text AI works on stays here.",
    },
    apiKey: {
      text: "A password that lets spark-rs use your account with the provider. You make one on the provider's website, and what AI costs goes on that account.",
      example: "Make a key named \"Email\" there, paste it here, save it and press Test connection.",
    },
    baseUrl: {
      text: "The address everything for the AI is sent to, your key and the email text included. Only enter one you trust.",
      example: "If your company has its own AI gateway, it could be https://ai.example.com/v1.",
    },
    model: {
      text: "Used for all AI features, unless you choose others in Inbox Automation. Bigger models write better, smaller ones are faster and cost less.",
      example: "If a summary takes too long, pick one of the provider's smaller models.",
    },
    effort: {
      text: "Counts for summaries, writing, the AI Assistant and Auto-Drafts. Auto-Labels always use Low, since picking a label is quick work.",
      example: "Low is enough for a short thank-you reply. High helps when you ask the AI Assistant to compare three quotes.",
    },
    test: {
      text: "Checks your key and the address by asking for the provider's models. It doesn't try the model you chose.",
      example: "A mistyped key fails here. A mistyped model name shows up the first time you use AI.",
    },
  },
  automation: {
    labels: {
      text: "You can change or remove a label in the conversation, and one you remove isn't put back. An email that fits none gets none.",
      example: "\"Can you approve Invoice 1042?\" gets To respond. The payment receipt gets Notification.",
    },
    labelSwitches: {
      text: "An email that would get a label you turned off gets none, not the next best one. Emails that have the label already keep it.",
      example: "With News off, Friday's newsletter comes in without a label.",
    },
    drafts: {
      text: "If the email asks you to choose, there are up to three replies to pick from. An email you've answered, or started a reply to, gets none.",
      example: "\"Does Tuesday or Thursday suit you?\" can get one reply for Tuesday and one for Thursday.",
    },
    cleanup: {
      text: "Only the draft goes, never the email it answers. Changing its text or recipients, or adding a file, makes it yours, and it stays.",
      example: "At 7 days, a draft written on March 1 that you never touched is gone soon after March 8.",
    },
    gatekeeperDrafts: {
      text: "On, first-time senders get a draft while they still wait in New senders. Each draft uses your AI provider, for people you may end up blocking too.",
      example: "Ana Ruiz writes for the first time to ask for a quote. A reply is ready before you accept the address.",
    },
    instructions: {
      text: "Every draft written from now on follows all of these, or only the drafts of one account if you pick it. Drafts you already have don't change.",
      example: "Add \"Offer a call instead of a long answer\" for your work account only.",
    },
    excluded: {
      text: "This only stops the drafts that are written on their own. Their mail still gets labels, and Auto-Draft a Reply in an email's menu still works.",
      example: "Add ana@example.com if you'd rather write to Ana Ruiz yourself every time.",
    },
  },
  agents: {
    access: {
      text: "Each account has its own setting, and it's the same for every agent. What agents change is listed under Agent activity.",
      example: "With Triage for Work and No access for Personal, an agent can file your work newsletters but never sees your personal mail.",
    },
    connect: {
      text: "This tells the agent how to reach spark-rs. What it may do there is up to the switches above.",
      example: "Connect one, give it Read, and ask it \"What did Ana Ruiz write this week?\"",
    },
    activity: {
      text: "Changes shows what agents did to your mail and calendar. All activity also shows what they searched and read.",
      example: "Archiving five emails is under Changes. A search for \"invoice\" is only under All activity.",
    },
  },
  home: {
    enable: {
      text: "It takes the place of your mail when you come back, until you open the Inbox. Your mail keeps coming in behind it.",
      example: "Back from lunch, you see \"3 emails from people, 2 newsletters\" instead of the whole list.",
    },
    timeout: {
      text: "Come back sooner and spark-rs is as you left it. With the list and the email side by side, only writing holds it off, not reading.",
      example: "At 15 minutes, a half-hour call brings up the Home Screen. A quick look at a website doesn't.",
    },
    schedule: {
      text: "It's a suggestion: Open Inbox is there any time, and new mail notifies as usual.",
      example: "With 9:00 AM and 6:00 PM on, the Home Screen at noon suggests checking your inbox at 6:00 PM.",
    },
  },
  inbox: {
    checkMail: {
      text: "Bringing spark-rs to the front checks for mail too, so a longer time mostly affects when notifications come.",
      example: "At 5 minutes, a Microsoft 365 email that arrives at 10:01 may not notify you until 10:06.",
    },
    cards: {
      text: "For the Inbox's Unread cards view. The number is how many emails a card lists before Show all.",
      example: "At 3 emails, a Newsletters card with 9 unread lists the newest 3, and Show all opens the rest.",
    },
    priorityCard: {
      text: "Priority emails stay here after you read them, until they're Done. Off, they show in the card they'd have without Priority. Its size is in Settings → Priority.",
      example: "You read Ana Ruiz's Priority email on Monday. It's still on top on Tuesday if you haven't marked it Done.",
    },
    pinnedCard: {
      text: "Emails you pinned, read or not. Off, they show in the card they'd have without the pin, and stay pinned.",
      example: "Pin the email with your train ticket, and it stays in this card until you unpin it.",
    },
    peopleCard: {
      text: "Unread mail written by a person, not by a system or a mailing list. Most cards you turn off put their mail here, so it's always on.",
      example: "A question from Ana Ruiz is here. The newsletter you both get isn't.",
    },
    responsesCard: {
      text: "Unread answers to meeting invitations you sent.",
      example: "Ana Ruiz accepts your invitation to \"Budget review\", and the answer shows here.",
    },
    seenCard: {
      text: "Emails you've read that are still in your Inbox. Off, they show under People with the unread ones.",
      example: "You read an email and leave it for later. The next time you open the Inbox, it's here.",
    },
    folderCards: {
      text: "Shows mail that a rule, here or on your mail server, moves straight to a starred folder. Once read, it leaves the card and stays in its folder.",
      example: "A rule moves mail from orders@example.com to your Orders folder. Star Orders, and new orders show in the Inbox too.",
    },
  },
  gatekeeper: {
    mode: {
      text: "Accept someone and all their mail goes to the Inbox, now and later. Block them and it goes to Blocked. If you change your mind, open their email in Blocked and accept them.",
      example: "sales@example.com writes for the first time. Block it once, and its next ten emails never reach your Inbox.",
    },
  },
  priority: {
    lines: {
      text: "For the Priority card on top of the Inbox, in the Unread cards and Focused list views.",
      example: "At 3 lines with 5 Priority emails, you see the newest 3, and Show all has the other 2.",
    },
    senders: {
      text: "Removing a sender takes Priority off all their emails too, the ones you marked yourself included.",
      example: "Add ana@example.com, and everything from Ana Ruiz stays on top of your Inbox until it's Done.",
    },
  },
  notifications: {
    newMail: {
      text: "Mail in a muted conversation never notifies, whatever you choose. When more than three emails come in at once, they share one notification.",
      example: "With Smart, a question from Ana Ruiz notifies you, and a shop's automatic receipt doesn't.",
    },
    sound: {
      text: "Also for snoozed mail coming back and for reminders. Emails that come in together make one sound. Calendar alerts have a sound of their own.",
      example: "Off, an email from Ana Ruiz still shows its notification, but silently.",
    },
    snoozed: {
      text: "This works even with new mail notifications off. Turn on Notify while using spark-rs to see it even while the window is in front.",
      example: "You snooze Invoice 1042 until Monday at 9:00 AM. Then it's back, and a notification says so.",
    },
    signInCodes: {
      text: "Even if the sender is new, or Smart or Priority would leave the email out. Not for muted conversations, or codes that arrive over an hour late.",
      example: "You sign up on a website and \"Your code is 482911\" pops up. Click the button, then paste the code.",
    },
    afterCode: {
      text: "This happens only when you copy the code with its button, and it's for the whole conversation. Selecting it in the email's text and copying that doesn't count.",
      example: "With Mark as Done, copying 482911 also clears that email out of your Inbox.",
    },
    badge: {
      text: "A conversation counts once, however many emails it has. Mail waiting in New senders doesn't count.",
      example: "With 40 conversations in the Inbox and 3 of them unread, New emails shows 3 and Whole Inbox shows 40.",
    },
    badgeAccounts: {
      text: "The switch next to an account says whether its mail is in the number.",
      example: "Turn Personal off, and the badge only counts work mail.",
    },
    eventAlerts: {
      text: "For your own Microsoft 365 and Google calendars, not the ones others share with you. An alert you missed while the computer was off isn't shown later.",
      example: "\"Budget review\" is at 10:00 AM with a 15-minute alert. At 9:45 AM, a notification says it starts in 15 minutes.",
    },
    eventAlert: {
      text: "What a new event starts with. You can change it in the event itself, and events you already have keep theirs.",
      example: "At 10 minutes before, a new event at 2:00 PM alerts you at 1:50 PM.",
    },
    allDayAlert: {
      text: "An all-day event has no start time, so its alert comes at noon some days before.",
      example: "At 1 day before, a new all-day event on Friday alerts you on Thursday at noon.",
    },
    meetingPopup: {
      text: "For your own Microsoft 365 and Google calendars. It leaves out all-day events and meetings you declined, and stays until the meeting ends unless you dismiss it.",
      example: "At 1 minute before, your 10:00 AM call with Ana Ruiz shows at 9:59 AM, with Join one click away.",
    },
    keepRunning: {
      text: "Off, closing the window quits spark-rs. New mail, snoozed mail and meetings don't notify you until you open it again.",
      example: "On, you close the window at 9:00 AM, and an email that comes in at 9:30 AM still notifies you.",
    },
  },
  appearance: {
    minimize: {
      text: "So you start reading at what's new. If nothing is, you start at the email you opened.",
      example: "In a conversation of 12 emails where the last 2 are new, the first 10 show as one line each.",
    },
    popOut: {
      text: "Useful for keeping several emails open next to each other. With the list and the email side by side, it does nothing. Drafts still open in the composer.",
      example: "Open Ana Ruiz's question and Invoice 1042, and read both while you answer.",
    },
    remoteImages: {
      text: "Remote images aren't in the email but on the sender's server, which can tell when they load. Off, Show images above an email loads them for that email.",
      example: "Off, a shop's newsletter opens without its photos until you click Show images.",
    },
    autoDownload: {
      text: "Files stay on this computer, up to 1 GB in all. After that, the ones you haven't used for longest go first. They stay on the server.",
      example: "Open the email with Invoice 1042.pdf, and the PDF is ready by the time you click it.",
    },
  },
  about: {
    behind: {
      text: "A commit is one change to spark-rs. This counts the changes in the newest version that yours doesn't have yet.",
      example: "\"3 commits behind\" means updating brings you three changes.",
    },
  },
} satisfies Record<string, Record<string, HintText>>;
