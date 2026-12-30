// What Settings' search finds: every setting, by the name it has on its page, and other words people may
// type for it. settingsSearch.test.ts checks the names against the pages, both ways.

import type { SettingsPage } from "../components/Settings";

export interface SettingEntry {
  page: SettingsPage;
  /** Its name in the results. */
  label: string;
  /** The heading it's under. */
  group?: string;
  /** Its name on the page (`data-setting`), if that's not `label`. */
  at?: string;
  /** Other words that find it. */
  keywords?: string;
  /** When it's on its page, if it isn't always. */
  when?: string;
  /** What to show on the page while it isn't there. */
  or?: string;
}

/** Other words for a page's own name. */
export const PAGE_KEYWORDS: Record<SettingsPage, string> = {
  accounts: "mailbox email address",
  server: "phone iphone android mobile spark-server",
  composer: "writing compose write new email",
  signatures: "sign off footer",
  templates: "canned saved replies snippets",
  ai: "artificial intelligence assistant summary +ai",
  connections: "apps integrations mcp erp crm assistant",
  automation: "ai automatic",
  rules: "filters automatic sort",
  labels: "tags categories",
  agents: "mcp cli claude code codex hermes",
  home: "wallpaper greeting",
  inbox: "smart list",
  gatekeeper: "new senders screening block",
  priority: "important vip",
  notifications: "alerts notify",
  appearance: "look display view",
  about: "version update",
};

const NEEDS_DRAFTS = "With Auto-Drafts on";
const NEEDS_TERMINAL = "With the Terminal theme";

export const SETTINGS: SettingEntry[] = [
  {
    page: "accounts",
    label: "Add an account",
    keywords:
      "new connect mailbox gmail google oauth browser app password microsoft 365 outlook office exchange shared mailbox client tenant id imap smtp server port sign in login",
  },
  { page: "accounts", label: "First-run setup", keywords: "welcome wizard onboarding start over run again" },
  { page: "accounts", label: "Rename or remove an account", at: "Your accounts", keywords: "delete disconnect name label color sign out log out sign in again with google reconnect expired" },

  { page: "server", label: "Connect to your server", or: "Connection", keywords: "devices computers tailscale pair pairing code web app cloud disconnect" },

  { page: "composer", group: "Writing", label: "Autocorrect", keywords: "auto correct spelling spell check spellcheck typos typing mistakes dictionary English" },
  { page: "composer", group: "Replies", label: "Reply in the conversation", keywords: "inline floating window full screen forward" },
  { page: "composer", group: "Sending", label: "Undo Send", keywords: "unsend recall take back delay seconds cancel" },
  { page: "composer", group: "Sending", label: "Mark as Done after sending replies", keywords: "send and archive" },
  { page: "composer", group: "Sending", label: "Attachments with Replies", keywords: "files include original" },
  {
    page: "composer",
    group: "Default email app",
    label: "Open email links in spark-rs",
    keywords: "make default mailto mail program client windows",
    when: "In the Windows app",
  },
  { page: "composer", label: "Automatic Cc and Bcc", keywords: "always copy blind address", when: "Once you have an account" },
  { page: "composer", group: "GIFs", label: "GIPHY API key", keywords: "gif animated pictures" },
  { page: "composer", group: "Recipients", label: "Suggest recipients", keywords: "autocomplete contacts people addresses to suggestions" },

  { page: "signatures", label: "Default signatures", keywords: "per account address reply automatic" },
  { page: "signatures", label: "Create signature", keywords: "new add sign off footer edit delete" },

  { page: "templates", label: "Create template", keywords: "new add canned saved reply snippet placeholder" },
  { page: "templates", label: "My Templates", keywords: "edit delete duplicate order move", when: "Once you have a template", or: "Create template" },

  { page: "ai", label: "Provider", keywords: "anthropic claude openai chatgpt gpt custom ollama openrouter lm studio local" },
  { page: "ai", group: "Connection", label: "API key", keywords: "token secret password anthropic openai" },
  { page: "ai", group: "Connection", label: "Base URL", keywords: "address server endpoint proxy gateway" },
  { page: "ai", group: "Connection", label: "Model", keywords: "claude opus sonnet haiku gpt" },
  { page: "ai", group: "Connection", label: "Effort", keywords: "thinking reasoning speed cost", when: "With Anthropic" },
  { page: "ai", label: "Test connection", keywords: "check try" },
  { page: "ai", label: "Privacy", keywords: "data sent what is shared" },

  {
    page: "connections",
    label: "Connect an app",
    keywords: "integration mcp server erp crm fulcrum hubspot jira notion sign in api key",
    when: "With your server connected",
    or: "Your server",
  },
  {
    page: "connections",
    label: "Your apps",
    keywords: "disconnect remove rename tools permissions rules allow ask approve sign in again",
    when: "With an app connected",
    or: "Your server",
  },

  { page: "automation", label: "Auto-Labels", keywords: "automatic labeling sort categories" },
  {
    page: "automation",
    label: "Labels",
    keywords: "which to respond fyi comment notification meeting update actioned marketing news",
    when: "With Auto-Labels on",
    or: "Auto-Labels",
  },
  { page: "automation", label: "Auto-Drafts", keywords: "automatic replies write drafts" },
  { page: "automation", group: "Auto-Drafts", label: "Delete unused Auto-Drafts", keywords: "clean up days remove", when: NEEDS_DRAFTS },
  {
    page: "automation",
    group: "Auto-Drafts",
    label: "Create Auto-Drafts for new senders in Gatekeeper",
    keywords: "first time",
    when: NEEDS_DRAFTS,
  },
  {
    page: "automation",
    label: "Custom instructions",
    keywords: "tone style language prompt how drafts are written",
    when: NEEDS_DRAFTS,
    or: "Auto-Drafts",
  },
  { page: "automation", label: "Disable Auto-Drafts for", keywords: "exclude senders never skip", when: NEEDS_DRAFTS, or: "Auto-Drafts" },
  {
    page: "automation",
    group: "Models",
    label: "Model for sorting",
    keywords: "ai cheaper cost",
    when: "With Auto-Labels or Auto-Drafts on",
    or: "Auto-Labels",
  },
  {
    page: "automation",
    group: "Models",
    label: "Model for drafts",
    keywords: "ai",
    when: "With Auto-Labels or Auto-Drafts on",
    or: "Auto-Drafts",
  },

  { page: "rules", label: "New rule", keywords: "create add filter move folder automatic describe ai" },
  { page: "rules", label: "Start from an example", keywords: "examples ideas" },
  { page: "rules", label: "Your rules", keywords: "edit delete order turn off filters", when: "Once you have a rule", or: "New rule" },
  { page: "rules", label: "Activity", keywords: "history log what rules did undo" },

  { page: "labels", label: "New label", keywords: "create add tag category color" },
  { page: "labels", label: "My labels", keywords: "edit rename delete color tags categories description added by ai" },

  { page: "agents", label: "What agents can do", keywords: "access permission read triage send allow" },
  { page: "agents", label: "Connect an agent", keywords: "claude code codex hermes mcp server command skills install spark-cli" },
  { page: "agents", label: "Agent activity", keywords: "history log undo changes" },

  { page: "home", label: "Enable Home Screen", keywords: "turn off disable greeting wallpaper" },
  { page: "home", label: "Show Home Screen after", keywords: "minutes inactivity idle timeout away background" },
  { page: "home", group: "Email Focus", label: "Set Email Focus Schedule", keywords: "times remind me check hours" },

  { page: "inbox", group: "New mail", label: "Check for new mail", keywords: "sync refresh fetch how often interval every seconds minutes" },
  {
    page: "inbox",
    label: "Unread cards",
    keywords: "smart inbox hide show size emails priority pins pinned invitations people responses notifications newsletters seen",
  },
  {
    page: "inbox",
    group: "Starred folders",
    label: "Show starred folders' unread mail as cards",
    keywords: "favorite folder",
  },

  { page: "gatekeeper", label: "Screen new senders", keywords: "accept block unknown strangers spam before inside inbox turn off" },

  { page: "priority", group: "Priority emails in Inbox", label: "How many Priority emails show", at: "Show", keywords: "lines all top card size" },
  { page: "priority", label: "Priority senders", keywords: "important vip people add remove" },

  { page: "notifications", label: "Notify me about new mail", keywords: "turn off mute quiet smart all alerts notifications disable" },
  { page: "notifications", label: "Notify while using spark-rs", keywords: "alerts active foreground focused window in front open" },
  { page: "notifications", label: "New mail sound", at: "Sound", keywords: "mute silent quiet notification" },
  { page: "notifications", label: "Snoozed mail returns", keywords: "snooze alert back" },
  { page: "notifications", label: "Sign-in codes", keywords: "one-time verification 2fa otp login copy" },
  { page: "notifications", label: "After copying a code", keywords: "sign-in verification mark read done" },
  { page: "notifications", label: "Test notification", keywords: "try send check" },
  { page: "notifications", group: "App icon badge", label: "Badge count", keywords: "number taskbar unread icon" },
  { page: "notifications", group: "Calendar", label: "Event alerts", keywords: "reminders meetings calendar notification" },
  { page: "notifications", group: "Calendar", label: "Default event duration", keywords: "length minutes meeting new" },
  { page: "notifications", group: "Calendar", label: "Default alert for new events", keywords: "reminder minutes before meeting" },
  { page: "notifications", group: "Calendar", label: "Default all-day event alert", keywords: "reminder" },
  {
    page: "notifications",
    group: "Meeting pop-up",
    label: "Show meeting pop-up",
    keywords: "popup join call teams zoom meet minutes before reminder",
  },
  { page: "notifications", group: "Meeting pop-up", label: "Only meetings with others", keywords: "popup guests focus time" },
  { page: "notifications", group: "Meeting pop-up", label: "Meeting pop-up sound", at: "Sound", keywords: "popup chime mute" },
  { page: "notifications", group: "Meeting pop-up", label: "Preview the meeting pop-up", at: "Preview", keywords: "popup test sample show" },
  { page: "notifications", group: "In the background", label: "Keep running when closed", keywords: "tray minimize quit exit close window" },
  {
    page: "notifications",
    group: "In the background",
    label: "Open at sign-in",
    keywords: "startup start boot launch login autostart windows",
  },

  { page: "appearance", label: "Theme", keywords: "dark light mode system terminal night colors" },
  {
    page: "appearance",
    group: "Terminal colors",
    label: "Terminal color",
    at: "Color",
    keywords: "accent green amber highlight",
    when: NEEDS_TERMINAL,
    or: "Theme",
  },
  {
    page: "appearance",
    group: "Terminal colors",
    label: "Terminal background",
    at: "Background",
    keywords: "color black",
    when: NEEDS_TERMINAL,
    or: "Theme",
  },
  {
    page: "appearance",
    group: "Terminal colors",
    label: "One-color text",
    keywords: "monochrome mono",
    when: NEEDS_TERMINAL,
    or: "Theme",
  },
  {
    page: "appearance",
    group: "Terminal colors",
    label: "How emails look in Terminal",
    at: "Emails",
    keywords: "font as sent colors",
    when: NEEDS_TERMINAL,
    or: "Theme",
  },
  {
    page: "appearance",
    group: "Email list",
    label: "Row height",
    keywords: "density compact comfortable size spacing preview snippet lines smaller bigger",
  },
  { page: "appearance", group: "Conversations", label: "Minimize old emails", keywords: "collapse thread read" },
  {
    page: "appearance",
    group: "Conversations",
    label: "Always open conversations in a new window",
    keywords: "pop out separate thread",
  },
  {
    page: "appearance",
    group: "Conversations",
    label: "Load remote images",
    keywords: "pictures tracking pixels block privacy external",
  },
  {
    page: "appearance",
    group: "Conversations",
    label: "Auto-download attachments",
    keywords: "automatic files save",
  },

  { page: "about", label: "Updates", keywords: "check for new version upgrade install build" },
];

/** The part of a page's text that a setting is under, or null. */
const named = (root: ParentNode, name: string) =>
  [...root.querySelectorAll<HTMLElement>("[data-setting]")].find((el) => el.dataset.setting === name) ?? null;

/** A setting on its page, or the closest thing to it that's there. */
export function findSetting(root: ParentNode, s: SettingEntry): HTMLElement | null {
  const group = s.group ? named(root, s.group) : null;
  const own = s.group && !group ? null : named(group ?? root, s.at ?? s.label);
  return own ?? group ?? (s.or ? named(root, s.or) : null);
}
