import {
  ArrowLeft,
  Bell,
  Bold,
  Bot,
  Building2,
  Check,
  ChevronRight,
  ChevronsUpDown,
  Code,
  ImagePlus,
  Italic,
  Link,
  ListFilter,
  RemoveFormatting,
  Signature as SignatureIcon,
  Underline,
  CircleAlert,
  CircleCheck,
  CircleX,
  Copy,
  Ellipsis,
  Eye,
  House,
  Inbox,
  Info,
  LayoutTemplate,
  KeyRound,
  LoaderCircle,
  LogIn,
  Mail,
  MonitorSmartphone,
  Monitor,
  Moon,
  SquareTerminal,
  Palette,
  Plug,
  Pencil,
  Plus,
  RefreshCw,
  Send,
  Server,
  Sparkles,
  SquarePen,
  Sun,
  Tag,
  Trash2,
  UserCheck,
  UsersRound,
  WandSparkles,
  X,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import {
  EFFORTS,
  KEY_STORE,
  KNOWN_MODELS,
  PRESETS,
  getAiSettings,
  listAiModels,
  presetDefaults,
  presetLabel,
  saveAiSettings,
  testAiConnection,
  type AiSettings,
  type Effort,
  type Preset,
  type ProviderConfig,
} from "../ai";
import { hasGifKey, saveGifKey } from "../gifs";
import {
  addGmailAccount,
  addGoogleAccount,
  addImapAccount,
  addMicrosoftAccount,
  cancelSignIn,
  deleteSignature,
  failureOf,
  getAgentActivity,
  getAgents,
  getPrefs,
  googleSignInReady,
  onAgentActivity,
  onAgentSending,
  onSettingsChanged,
  mailApp,
  makeDefaultMailApp,
  openExternal,
  previewMeetingPopup,
  reconnectAccount,
  removeAccount,
  listSignatures,
  renameAccount,
  savePrefs,
  saveSignature,
  setAgentAccess,
  setDefaultSignature,
  undoAgentActivity,
  testNotification,
  trustCertificate,
  type TrustedCerts,
} from "../api";
import { isDemoMode, useAccounts } from "../lib/accounts";
import { formatAgo, plural } from "../lib/format";
import { PRIORITY_LINE_CHOICES } from "../lib/priority";
import { alertChoices } from "../lib/eventDraft";
import { CARDS, CARD_LIMIT, CARD_ORDER, type CardKey, type CardPrefs } from "../lib/layout";
import {
  DEFAULT_SETTINGS as HOME_DEFAULTS,
  TIMEOUT_MAX,
  TIMEOUT_MIN,
  addFocusTime,
  focusLabel,
  type FocusTime,
  type HomeSettings,
} from "../lib/homeScreen";
import { saveLoadRemoteImages, useLoadRemoteImages } from "../lib/remoteImages";
import {
  ACCENTS,
  BACKGROUNDS,
  DEFAULT_TERMINAL,
  saveTerminal,
  useTerminalPrefs,
  type EmailStyle,
  type TerminalPrefs,
} from "../lib/terminal";
import type { ThemePref } from "../lib/theme";
import { saveReplyInline, useReplyInline } from "../lib/replyPlace";
import { saveAutocorrect, useAutocorrect } from "../lib/typing";
import { saveRowHeight, useRowHeight, type RowHeight } from "../lib/rowHeight";
import { signatureLabel } from "../lib/signatures";
import type {
  AccountView,
  AgentAccess,
  AgentActivity,
  AgentsView,
  AfterCodeCopy,
  BadgeCount,
  DefaultSignature,
  GatekeeperMode,
  NotifyFor,
  Prefs,
  Signature,
  SignaturesView,
  SyncStatus,
  Untrusted,
} from "../types";
import AccountMark from "./AccountMark";
import GoogleMark from "./GoogleMark";
import About from "./About";
import { CertificateDialog } from "./Dialog";
import type { Updates } from "../lib/updates";
import Dropdown, { MenuItem } from "./Dropdown";
import ModelPicker from "./ModelPicker";
import { SettingsResults, SettingsSearchField, useSettingsSearch, useShowSetting } from "./SettingsSearch";
import SignatureFrame, { type SignatureFrameHandle } from "./SignatureFrame";
import TemplatesPage, { type TemplateDraft } from "./TemplatesPage";
import InboxAutomationPage from "./InboxAutomationPage";
import RulesPage from "./RulesPage";
import ConnectionsPage from "./ConnectionsPage";
import ServerPage from "./ServerPage";
import LabelsPage from "./LabelsPage";
import { matchShortcut } from "../lib/shortcuts";
import { tipAttrs } from "../lib/tooltip";
import { HINTS, type HintText } from "../lib/settingsHints";
import type { SettingEntry } from "../lib/settingsSearch";
import Hint from "./Hint";

export type SettingsPage =
  | "accounts"
  | "server"
  | "composer"
  | "signatures"
  | "templates"
  | "ai"
  | "connections"
  | "automation"
  | "rules"
  | "labels"
  | "agents"
  | "home"
  | "inbox"
  | "gatekeeper"
  | "priority"
  | "notifications"
  | "appearance"
  | "about";

/** Nav groups, in order. Only pages that exist so far. */
const NAV: { key: SettingsPage; label: string; Icon: LucideIcon }[][] = [
  [
    { key: "accounts", label: "Accounts", Icon: UsersRound },
    { key: "server", label: "Your server", Icon: MonitorSmartphone },
    { key: "composer", label: "Composer", Icon: SquarePen },
    { key: "signatures", label: "Signatures", Icon: SignatureIcon },
    { key: "templates", label: "Templates", Icon: LayoutTemplate },
    { key: "ai", label: "AI", Icon: Sparkles },
    { key: "connections", label: "Connections", Icon: Plug },
    { key: "automation", label: "Inbox Automation", Icon: WandSparkles },
    { key: "rules", label: "Rules", Icon: ListFilter },
    { key: "labels", label: "Labels", Icon: Tag },
    { key: "agents", label: "Agents", Icon: Bot },
  ],
  [
    { key: "home", label: "Home Screen", Icon: House },
    { key: "inbox", label: "Inbox", Icon: Inbox },
    { key: "gatekeeper", label: "Gatekeeper", Icon: UserCheck },
    { key: "priority", label: "Priority", Icon: Zap },
    { key: "notifications", label: "Notifications", Icon: Bell },
    { key: "appearance", label: "Appearance", Icon: Palette },
  ],
  [{ key: "about", label: "About", Icon: Info }],
];
const PAGES = NAV.flat();

/**
 * The Settings modal: 900px wide, viewport height − 80px, a 280px
 * nav that shrinks to an icon rail on narrow windows. Clicking outside
 * doesn't close it; Esc does. Changes apply as they're made. The search finds
 * a setting on any page (lib/settingsSearch.ts) and takes you to it.
 */
export default function Settings({
  page,
  onPage,
  onClose,
  theme,
  onTheme,
  minimize,
  onMinimize,
  popOut,
  onPopOut,
  cards,
  onCards,
  priorityLines,
  onPriorityLines,
  prioritySenders,
  onPrioritize,
  onAccountsChanged,
  onSetup,
  gatekeeper,
  onGatekeeper,
  home,
  onHome,
  updates,
  newTemplate,
  onNewTemplateTaken,
}: {
  page: SettingsPage;
  onPage: (page: SettingsPage) => void;
  onClose: () => void;
  theme: ThemePref;
  onTheme: (theme: ThemePref) => void;
  /** Minimize old emails in a conversation. */
  minimize: boolean;
  onMinimize: (on: boolean) => void;
  /** In the one-column layout, conversations open in windows of their own. */
  popOut: boolean;
  onPopOut: (on: boolean) => void;
  /** Unread cards: which are on, and how many emails each shows. */
  cards: CardPrefs;
  onCards: (cards: CardPrefs) => void;
  /** Rows the Priority card shows; 0 shows them all. */
  priorityLines: number;
  onPriorityLines: (lines: number) => void;
  prioritySenders: string[];
  /** Adds senders to the Priority senders, or takes them off. */
  onPrioritize: (addresses: string[], priority: boolean) => void;
  /** After an add, rename or remove, so the list updates without waiting for the event. */
  onAccountsChanged: () => void;
  /** Shows the first-run setup again. */
  onSetup: () => void;
  gatekeeper: GatekeeperMode;
  onGatekeeper: (mode: GatekeeperMode) => void;
  home: HomeSettings;
  onHome: (settings: HomeSettings) => void;
  updates: Updates;
  /** A template to start writing on the Templates page (made from a draft). */
  newTemplate?: TemplateDraft | null;
  onNewTemplateTaken?: () => void;
}) {
  const tabRefs = useRef<Partial<Record<SettingsPage, HTMLButtonElement | null>>>({});
  const title = PAGES.find((p) => p.key === page)!.label;
  const pageRef = useRef<HTMLDivElement>(null);
  /** The setting a search led to; a new object each time, so finding it again shows it again. */
  const [found, setFound] = useState<SettingEntry | null>(null);
  const search = useSettingsSearch(PAGES, ({ page, setting }) => {
    openPage(page.key);
    if (setting) setFound({ ...setting });
    else tabRefs.current[page.key]?.focus();
  });
  useShowSetting(pageRef, found);

  function openPage(next: SettingsPage) {
    search.type("");
    setFound(null);
    onPage(next);
  }

  useEffect(() => {
    tabRefs.current[page]?.focus();
    function onKey(e: globalThis.KeyboardEvent) {
      if (e.defaultPrevented) return;
      if (matchShortcut(e) === "search") {
        e.preventDefault();
        search.input.current?.select();
        return;
      }
      if (e.key !== "Escape") return;
      e.preventDefault();
      onClose();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // Only on open: focus the tab and listen for Esc and Ctrl+F.
  }, []);

  function onNavKey(e: KeyboardEvent) {
    // Typing on the list of pages searches: the letter goes to the field that has the focus by then.
    if (e.key.length === 1 && e.key !== " " && !e.ctrlKey && !e.metaKey && !e.altKey) return search.input.current?.focus();
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const i = PAGES.findIndex((p) => p.key === page);
    const next = PAGES[(i + (e.key === "ArrowDown" ? 1 : -1) + PAGES.length) % PAGES.length].key;
    openPage(next);
    tabRefs.current[next]?.focus();
  }

  return (
    <div className="fixed inset-0 z-[104] grid place-items-center bg-black/30">
      <div
        role="dialog"
        aria-modal
        aria-label="Settings"
        className="grid h-[calc(100vh-80px)] w-[900px] max-w-[calc(100vw-32px)] grid-cols-[74px_1fr] overflow-hidden rounded-2xl bg-base-100 shadow-popup md:grid-cols-[280px_1fr]"
      >
        <nav className="overflow-y-auto border-r border-hairline bg-base-200 px-3 pt-8" aria-label="Settings sections">
          <div className="mb-4 hidden px-3 text-lg font-semibold md:block">Settings</div>
          <div role="tablist" aria-orientation="vertical" onKeyDown={onNavKey} className="space-y-4">
            {NAV.map((group, i) => (
              <ul key={i} className="space-y-0.5">
                {group.map(({ key, label, Icon }) => (
                  <li key={key}>
                    <button
                      ref={(el) => {
                        tabRefs.current[key] = el;
                      }}
                      role="tab"
                      aria-selected={page === key}
                      tabIndex={page === key ? 0 : -1}
                      aria-label={label}
                      data-tip={label}
                      onClick={() => openPage(key)}
                      className={`flex h-9 w-full items-center justify-center gap-3 rounded-lg px-3 text-[13px] md:justify-start ${
                        page === key && !search.searching ? "bg-row-selected font-medium" : "hover:bg-base-content/5"
                      }`}
                    >
                      <Icon size={17} className={page === key && !search.searching ? "text-primary" : "text-text-2"} />
                      <span className="hidden md:inline">{label}</span>
                    </button>
                  </li>
                ))}
              </ul>
            ))}
          </div>
        </nav>

        <section role="tabpanel" aria-label={title} className="flex min-h-0 min-w-0 flex-col">
          <header className="flex h-16 shrink-0 items-center gap-3 pl-8 pr-6">
            <h2 className="mr-auto shrink-0 text-lg font-semibold">{search.searching ? "Search" : title}</h2>
            <SettingsSearchField search={search} />
            <button
              className="btn btn-circle btn-ghost btn-sm shrink-0 text-text-2"
              {...tipAttrs({ label: "Close", keys: "Esc" })}
              aria-label="Close settings"
              onClick={onClose}
            >
              <X size={18} />
            </button>
          </header>
          {search.searching && <SettingsResults search={search} />}
          {/* Only hidden while searching, so what's being written on it (a signature, a template) stays. */}
          <div
            key={page}
            ref={pageRef}
            hidden={search.searching}
            className="min-h-0 flex-1 overflow-y-auto px-8 pb-10"
          >
            <div className="max-w-[560px]">
              {page === "accounts" && <AccountsPage onChanged={onAccountsChanged} onSetup={onSetup} />}
              {page === "server" && <ServerPage />}
              {page === "composer" && <ComposerPage />}
              {page === "signatures" && <SignaturesPage />}
              {page === "templates" && <TemplatesPage start={newTemplate} onStarted={onNewTemplateTaken} />}
              {page === "ai" && <AiPage />}
              {page === "connections" && <ConnectionsPage onOpenServer={() => openPage("server")} />}
              {page === "automation" && <InboxAutomationPage onOpenAi={() => openPage("ai")} />}
              {page === "rules" && <RulesPage />}
              {page === "labels" && <LabelsPage onOpenAi={() => openPage("ai")} />}
              {page === "agents" && <AgentsPage onAddAccount={() => openPage("accounts")} />}
              {page === "about" && <About updates={updates} />}
              {page === "home" && <HomeScreenPage settings={home} onChange={onHome} />}
              {page === "inbox" && <InboxPage cards={cards} onCards={onCards} />}
              {page === "gatekeeper" && <GatekeeperPage mode={gatekeeper} onMode={onGatekeeper} />}
              {page === "priority" && (
                <PriorityPage
                  lines={priorityLines}
                  onLines={onPriorityLines}
                  senders={prioritySenders}
                  onPrioritize={onPrioritize}
                />
              )}
              {page === "notifications" && <NotificationsPage />}
              {page === "appearance" && (
                <AppearancePage
                  theme={theme}
                  onTheme={onTheme}
                  minimize={minimize}
                  onMinimize={onMinimize}
                  popOut={popOut}
                  onPopOut={onPopOut}
                />
              )}
            </div>
          </div>
        </section>
      </div>
    </div>
  );
}

// ---- shared rows ----

/** A group's heading, with an info icon after it if it has a `hint`. */
function GroupTitle({ title, hint }: { title: string; hint?: HintText }) {
  const heading = <h3 className="text-[13px] font-semibold text-text-2">{title}</h3>;
  if (!hint) return <div className="mb-2 px-1">{heading}</div>;
  return (
    <div className="mb-2 flex items-center gap-1 px-1">
      {heading}
      <Hint {...hint} about={title} />
    </div>
  );
}

export function Group({
  title,
  children,
  note,
  hint,
}: {
  title?: string;
  children: ReactNode;
  note?: ReactNode;
  /** What the group does, on an info icon after its title. */
  hint?: HintText;
}) {
  return (
    <section className="mb-7" data-setting={title}>
      {title && <GroupTitle title={title} hint={hint} />}
      <div className="divide-y divide-hairline rounded-2xl border border-hairline">{children}</div>
      {note && <p className="mt-2 px-1 text-xs leading-[18px] text-text-2">{note}</p>}
    </section>
  );
}

export function Row({
  label,
  description,
  children,
  htmlFor,
  hint,
}: {
  label: string;
  description?: ReactNode;
  children?: ReactNode;
  htmlFor?: string;
  /** What the description leaves out, with an example, on an info icon after the label. */
  hint?: HintText;
}) {
  return (
    <div data-setting={label} className="flex min-h-[52px] flex-wrap items-center gap-x-4 gap-y-2 px-4 py-2.5">
      <div className="min-w-0 flex-1">
        {hint ? (
          // Inline, so the icon follows a long label's last word.
          <div className="text-[13px] leading-5">
            <label htmlFor={htmlFor} className="mr-1 font-medium">
              {label}
            </label>
            <Hint {...hint} about={label} />
          </div>
        ) : (
          <label htmlFor={htmlFor} className="block text-[13px] font-medium leading-5">
            {label}
          </label>
        )}
        {description && <div className="text-xs leading-[18px] text-text-2">{description}</div>}
      </div>
      {children}
    </div>
  );
}

export function Switch({
  id,
  on,
  disabled = false,
  onToggle,
}: {
  id: string;
  on: boolean;
  disabled?: boolean;
  onToggle: () => void;
}) {
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={on}
      disabled={disabled}
      onClick={onToggle}
      className={`relative h-5 w-9 shrink-0 rounded-full transition-colors disabled:opacity-40 ${
        on ? "bg-primary" : "bg-base-content/20"
      }`}
    >
      <span
        className={`absolute top-0.5 size-4 rounded-full bg-white shadow-sm transition-[left] ${
          on ? "left-[18px]" : "left-0.5"
        }`}
      />
    </button>
  );
}

export const INPUT = "input input-sm h-8 w-64 rounded-lg border-hairline bg-base-100 text-[13px] focus:outline-primary";

// ---- Accounts ----

export type Provider = "gmail" | "microsoft" | "imap";

const PROVIDERS: { key: Provider; label: string; detail: string; Icon: LucideIcon }[] = [
  { key: "gmail", label: "Gmail", detail: "Personal or work", Icon: Mail },
  { key: "microsoft", label: "Microsoft 365", detail: "Work or school", Icon: Building2 },
  { key: "imap", label: "Other (IMAP)", detail: "Any mail server", Icon: Server },
];

/** The kinds of account to add, as cards. */
export function ProviderCards({ onPick }: { onPick: (provider: Provider) => void }) {
  return (
    <div className="grid grid-cols-3 gap-3">
      {PROVIDERS.map(({ key, label, detail, Icon }) => (
        <button
          key={key}
          onClick={() => onPick(key)}
          className="flex flex-col items-start rounded-2xl border border-hairline px-3.5 py-3 text-left hover:border-splitter hover:bg-row-hover"
        >
          <Icon size={18} className="mb-2 text-primary" />
          <span className="block text-[13px] font-semibold leading-5">{label}</span>
          <span className="block text-xs leading-4 text-text-2">{detail}</span>
        </button>
      ))}
    </div>
  );
}

/** The form for one kind of account. */
export function AccountForm({ provider, ...form }: { provider: Provider } & FormProps) {
  if (provider === "gmail") return <GmailForm {...form} />;
  if (provider === "microsoft") return <MicrosoftForm {...form} />;
  return <ImapForm {...form} />;
}

function AccountsPage({ onChanged, onSetup }: { onChanged: () => void; onSetup: () => void }) {
  const accounts = useAccounts();
  const demo = isDemoMode(accounts);
  /** "choose" shows the provider cards; demo mode shows them until a form opens. */
  const [adding, setAdding] = useState<Provider | "choose" | null>(null);
  const now = useNow(30_000);
  const choosing = adding === "choose" || (adding === null && demo);

  function added() {
    setAdding(null);
    onChanged();
  }
  const back = () => setAdding(demo ? null : "choose");

  return (
    <>
      <div data-setting="Your accounts">
        <Group note={demo ? "These are demo mailboxes. They go away once you add an account of your own." : undefined}>
          {accounts.map((a) => (
            <AccountRow key={a.id} account={a} now={now} onChanged={onChanged} />
          ))}
        </Group>
      </div>

      {adding === null && !demo && (
        <button data-setting="Add an account" className="btn btn-sm h-8 rounded-lg" onClick={() => setAdding("choose")}>
          <Plus size={14} /> Add account
        </button>
      )}
      {choosing && (
        <section className="mb-7" data-setting="Add an account">
          <div className="mb-2 flex items-center px-1">
            <h3 className="text-[13px] font-semibold text-text-2">Add an account</h3>
            {!demo && (
              <button className="ml-auto text-xs text-text-2 hover:text-base-content" onClick={() => setAdding(null)}>
                Cancel
              </button>
            )}
          </div>
          <ProviderCards onPick={setAdding} />
        </section>
      )}
      {adding !== null && adding !== "choose" && <AccountForm provider={adding} onAdded={added} onCancel={back} />}
      {(adding === null || adding === "choose") && (
        <div className="mt-7">
          <Group>
            <Row
              label="First-run setup"
              description="Go through your accounts, the look, notifications, AI and agents again, one step at a time. Nothing is reset."
            >
              <button className="btn btn-sm h-8 rounded-lg" onClick={onSetup}>
                Run again
              </button>
            </Row>
          </Group>
        </div>
      )}
    </>
  );
}

/** One account: color, label, address and sync state, with Rename and Remove for real accounts. */
export function AccountRow({ account: a, now, onChanged }: { account: AccountView; now: number; onChanged: () => void }) {
  const [mode, setMode] = useState<"view" | "rename" | "remove" | "trust">("view");
  const [label, setLabel] = useState(a.label);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  /** Esc in the label field: the blur that follows must not save. */
  const discard = useRef(false);
  const busy = status.kind === "busy";
  const signIn = useBrowserSignIn();
  const googleReady = useGoogleReady();
  const signInLabel =
    a.signIn !== "password" ? "Sign in again" : a.kind === "gmail" && googleReady ? "Sign in with Google" : null;

  function reconnect() {
    setStatus({ kind: "idle" });
    void signIn.start(
      () => reconnectAccount(a.id),
      () => {
        setStatus({ kind: "ok", text: `Signed in to ${a.email}.` });
        onChanged();
      },
    );
  }

  async function saveLabel() {
    const next = label.trim();
    if (discard.current || !next || next === a.label) {
      discard.current = false;
      setLabel(a.label);
      setMode("view");
      return;
    }
    setStatus({ kind: "busy", what: "Saving…" });
    try {
      await renameAccount(a.id, next);
      setStatus({ kind: "idle" });
      setMode("view");
      onChanged();
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  async function remove() {
    setStatus({ kind: "busy", what: "Removing…" });
    try {
      await removeAccount(a.id);
      onChanged();
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return (
    <div className="px-4 py-3">
      <div className="flex items-center gap-3">
        <AccountMark color={a.color} size="lg" />
        <div className="min-w-0 flex-1">
          {mode === "rename" ? (
            <input
              autoFocus
              aria-label="Label"
              maxLength={40}
              spellCheck={false}
              value={label}
              disabled={busy}
              onChange={(e) => setLabel(e.target.value)}
              onBlur={() => void saveLabel()}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
                if (e.key === "Escape") {
                  e.preventDefault(); // keeps Settings open
                  discard.current = true;
                  e.currentTarget.blur();
                }
              }}
              className={`${INPUT} h-7 w-48`}
            />
          ) : (
            <div className="truncate text-[13px] font-medium leading-5">{a.label}</div>
          )}
          <div className="truncate text-xs leading-[18px] text-text-2">
            {a.email} · {a.provider}
          </div>
          {!a.demo && <SyncLine sync={a.sync} now={now} />}
          {!a.demo && a.sync.certificate && (
            <button className="text-xs font-medium leading-[18px] text-primary hover:underline" onClick={() => setMode("trust")}>
              Review the certificate…
            </button>
          )}
          {a.signIn !== "password" && !signIn.waiting && a.sync.status === "error" && /sign in again/i.test(a.sync.message ?? "") && (
            <button className="text-xs font-medium leading-[18px] text-primary hover:underline" onClick={reconnect}>
              Sign in again
            </button>
          )}
        </div>
        {a.demo ? (
          <span className="rounded-full bg-base-300 px-2 text-[11px] font-medium leading-[18px] text-text-2">Demo</span>
        ) : (
          <Dropdown
            align="end"
            width="w-48"
            trigger={({ toggle, open }) => (
              <button
                className={`btn btn-ghost btn-sm btn-square text-text-2 hover:text-base-content ${open ? "bg-base-content/10" : ""}`}
                data-tip="Account actions"
                aria-label={`${a.label} actions`}
                aria-haspopup="menu"
                aria-expanded={open}
                onClick={toggle}
              >
                <Ellipsis size={16} />
              </button>
            )}
          >
            <MenuItem
              label="Rename"
              icon={<Pencil size={14} />}
              onSelect={() => {
                setLabel(a.label);
                setStatus({ kind: "idle" });
                setMode("rename");
              }}
            />
            {signInLabel && !signIn.waiting && (
              <MenuItem label={signInLabel} icon={<LogIn size={14} />} onSelect={reconnect} />
            )}
            <MenuItem
              label="Remove…"
              icon={<Trash2 size={14} />}
              danger
              onSelect={() => {
                setStatus({ kind: "idle" });
                setMode("remove");
              }}
            />
          </Dropdown>
        )}
      </div>
      {mode === "remove" && (
        <div className="mt-3 rounded-xl bg-error/5 px-3.5 py-3">
          <p className="text-[13px] leading-5">
            Remove {a.email}? Its mail is removed from this computer. Nothing is deleted on the server.
          </p>
          <div className="mt-2.5 flex gap-1.5">
            <button className="btn btn-error btn-sm h-8 rounded-lg" disabled={busy} onClick={() => void remove()}>
              {busy && <LoaderCircle size={14} className="animate-spin" />}
              Remove
            </button>
            <button className="btn btn-ghost btn-sm h-8 rounded-lg" disabled={busy} onClick={() => setMode("view")}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {signIn.waiting && <BrowserWait onCancel={signIn.cancel} className="mt-3" />}
      {signIn.error && (
        <div className="mt-2 flex">
          <StatusLine status={{ kind: "error", text: signIn.error }} />
        </div>
      )}
      {(status.kind === "error" || status.kind === "ok") && (
        <div className="mt-2 flex">
          <StatusLine status={status} />
        </div>
      )}
      {mode === "trust" && a.sync.certificate && (
        <CertificateDialog
          certificate={a.sync.certificate}
          onTrust={async () => {
            await trustCertificate(a.id, a.sync.certificate!);
            onChanged();
          }}
          onClose={() => setMode("view")}
        />
      )}
    </div>
  );
}

/**
 * Adding an account whose server shows a certificate the system doesn't
 * trust: `failed` asks the user about it (`dialog`), and if they trust it,
 * `retry` tries again with it trusted. Other failures are returned to show.
 */
function useCertificateTrust() {
  const [trusted, setTrusted] = useState<TrustedCerts>({});
  const [asking, setAsking] = useState<{ certificate: Untrusted; retry: (trusted: TrustedCerts) => void } | null>(
    null,
  );

  function failed(error: unknown, retry: (trusted: TrustedCerts) => void): string | null {
    const failure = failureOf(error);
    if (!failure.certificate) return failure.message;
    setAsking({ certificate: failure.certificate, retry });
    return null;
  }

  const dialog = asking && (
    <CertificateDialog
      certificate={asking.certificate}
      onTrust={() => {
        const { service, fingerprint } = asking.certificate;
        const next = { ...trusted, [service === "imap" ? "trustedImap" : "trustedSmtp"]: fingerprint };
        setTrusted(next);
        asking.retry(next);
      }}
      onClose={() => setAsking(null)}
    />
  );
  return { trusted, failed, dialog };
}

function SyncLine({ sync, now }: { sync: SyncStatus; now: number }) {
  if (sync.status === "syncing") {
    return (
      <div className="flex items-center gap-1 text-xs leading-[18px] text-text-2">
        <LoaderCircle size={11} className="animate-spin" /> Syncing…
      </div>
    );
  }
  if (sync.status === "error") {
    return <div className="select-text text-xs leading-[18px] text-error">{sync.message ?? "Couldn't sync."}</div>;
  }
  return (
    <div className="text-xs leading-[18px] text-text-2">
      {sync.lastSync ? `Synced ${formatAgo(sync.lastSync, now)}` : "Not synced yet"}
    </div>
  );
}

/** The current time, refreshed every `ms`, for "Synced 2 min ago". */
export function useNow(ms: number) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), ms);
    return () => window.clearInterval(timer);
  }, [ms]);
  return now;
}

interface FormProps {
  onAdded: () => void;
  onCancel: () => void;
}

/** Submit (with a spinner while it works), Cancel, and the error if adding failed. */
function FormActions({
  label,
  busyLabel,
  busy,
  disabled,
  error,
  onCancel,
}: {
  label: string;
  busyLabel: string;
  busy: boolean;
  disabled: boolean;
  error: string | null;
  onCancel: () => void;
}) {
  return (
    <div className="mb-8 flex flex-wrap items-center gap-3">
      <button type="submit" className="btn btn-primary btn-sm h-8 rounded-lg px-4" disabled={disabled || busy}>
        {busy && <LoaderCircle size={14} className="animate-spin" />}
        {busy ? busyLabel : label}
      </button>
      <button type="button" className="btn btn-ghost btn-sm h-8 rounded-lg" disabled={busy} onClick={onCancel}>
        Cancel
      </button>
      {error && <StatusLine status={{ kind: "error", text: error }} />}
    </div>
  );
}

function Intro({ children }: { children: ReactNode }) {
  return <p className="mb-4 px-1 text-[13px] leading-5 text-text-2">{children}</p>;
}

/** A sign-in in the browser: waiting for it, giving up on it, and why it failed. Closing what shows it abandons it. */
function useBrowserSignIn() {
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const pending = useRef(false);
  const cancelled = useRef(false);

  useEffect(
    () => () => {
      if (pending.current) void cancelSignIn();
    },
    [],
  );

  async function start(signIn: () => Promise<unknown>, done: () => void) {
    setError(null);
    setWaiting(true);
    pending.current = true;
    cancelled.current = false;
    try {
      await signIn();
      pending.current = false;
      setWaiting(false);
      done();
    } catch (err) {
      pending.current = false;
      setWaiting(false);
      if (!cancelled.current) setError(String(err));
    }
  }

  function cancel() {
    cancelled.current = true;
    void cancelSignIn();
  }

  return { waiting, error, start, cancel };
}

function BrowserWait({ onCancel, className = "" }: { onCancel: () => void; className?: string }) {
  return (
    <div role="status" className={`flex items-center gap-3 rounded-2xl border border-hairline px-4 py-3 ${className}`}>
      <LoaderCircle size={16} className="shrink-0 animate-spin text-primary" />
      <span className="flex-1 text-[13px] leading-5">Finish signing in in your browser…</span>
      <button type="button" className="btn btn-sm h-8 rounded-lg" onClick={onCancel}>
        Cancel
      </button>
    </div>
  );
}

/** Whether this build has a Google sign-in of its own; null until known. */
function useGoogleReady() {
  const [ready, setReady] = useState<boolean | null>(null);
  useEffect(() => {
    let gone = false;
    googleSignInReady().then(
      (r) => !gone && setReady(r),
      () => !gone && setReady(false),
    );
    return () => {
      gone = true;
    };
  }, []);
  return ready;
}

const APP_PASSWORDS_URL = "https://myaccount.google.com/apppasswords";
const GOOGLE_CLIENT_HELP_URL = "https://git.cafe/michael/spark-rs#sign-in-with-google";

/** With Google in the browser, by this build's client or one of the user's own, or with an app password. */
function GmailForm(form: FormProps) {
  const ready = useGoogleReady();
  const [chosen, setChosen] = useState<"google" | "own" | "password" | null>(null);
  if (ready === null) return null;
  const way = chosen ?? (ready ? "google" : "password");
  if (way === "password") {
    return (
      <GmailPasswordForm
        {...form}
        other={
          <TextLink onClick={() => setChosen(ready ? "google" : "own")}>
            {ready ? "Sign in with Google instead" : "Sign in with Google, using your own Google Cloud client"}
          </TextLink>
        }
      />
    );
  }
  return (
    <GoogleForm
      key={way}
      own={way === "own"}
      {...form}
      other={<TextLink onClick={() => setChosen("password")}>Use an app password instead</TextLink>}
    />
  );
}

export function TextLink({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" className="text-primary hover:underline" onClick={onClick}>
      {children}
    </button>
  );
}

/** The last client ID used; the secret goes to the keychain with the account. */
const GOOGLE_KEY = "spark-rs.google-client";

function GoogleForm({ own, other, onAdded, onCancel }: FormProps & { own: boolean; other: ReactNode }) {
  const [clientId, setClientId] = useState(() => (own && localStorage.getItem(GOOGLE_KEY)) || "");
  const [clientSecret, setClientSecret] = useState("");
  const [label, setLabel] = useState("");
  const signIn = useBrowserSignIn();
  const missing = own && (!clientId.trim() || !clientSecret.trim());

  function submit(e: FormEvent) {
    e.preventDefault();
    const client = own ? { clientId: clientId.trim(), clientSecret: clientSecret.trim() } : undefined;
    if (client) localStorage.setItem(GOOGLE_KEY, client.clientId);
    void signIn.start(() => addGoogleAccount(label.trim() || "Personal", client), onAdded);
  }

  return (
    <form onSubmit={submit}>
      <Intro>
        {own ? (
          <>
            Make an OAuth client of the type "Desktop app" in Google Cloud and enter it here.{" "}
            <TextLink onClick={() => void openExternal(GOOGLE_CLIENT_HELP_URL)}>How to make one</TextLink>.
          </>
        ) : (
          "You sign in on Google's own page, in your browser. spark-rs never sees your password."
        )}{" "}
        Leave every box ticked there, so your mail and calendar both show. If Google warns that it hasn't verified the app, choose Advanced, then "Go to spark-rs".
      </Intro>
      <fieldset disabled={signIn.waiting}>
        <Group title="Gmail">
          {own && (
            <>
              <Row label="Client ID" htmlFor="google-client" hint={HINTS.accounts.googleClient}>
                <input
                  id="google-client"
                  autoFocus
                  autoComplete="off"
                  spellCheck={false}
                  placeholder="….apps.googleusercontent.com"
                  value={clientId}
                  onChange={(e) => setClientId(e.target.value)}
                  className={INPUT}
                />
              </Row>
              <Row label="Client secret" htmlFor="google-secret" description="Shown with the client ID.">
                <input
                  id="google-secret"
                  type="password"
                  autoComplete="off"
                  spellCheck={false}
                  value={clientSecret}
                  onChange={(e) => setClientSecret(e.target.value)}
                  className={INPUT}
                />
              </Row>
            </>
          )}
          <LabelRow id="google-label" placeholder="Personal" value={label} onChange={setLabel} />
        </Group>
      </fieldset>
      {signIn.waiting ? (
        <BrowserWait onCancel={signIn.cancel} className="mb-8" />
      ) : (
        <div className="mb-8">
          <div className="flex flex-wrap items-center gap-3">
            {/* Google's rules for the button set its colors, in either theme. */}
            <button
              type="submit"
              autoFocus={!own}
              disabled={missing}
              className="flex h-9 items-center gap-2.5 rounded-lg border border-[#747775] bg-white pl-3 pr-3.5 text-[13px] font-medium text-[#1f1f1f] hover:bg-[#f2f2f2] disabled:opacity-50"
            >
              <GoogleMark />
              Sign in with Google
            </button>
            <button type="button" className="btn btn-ghost btn-sm h-8 rounded-lg" onClick={onCancel}>
              Cancel
            </button>
            {signIn.error && <StatusLine status={{ kind: "error", text: signIn.error }} />}
          </div>
          <p className="mt-4 px-1 text-[13px] leading-5">{other}</p>
        </div>
      )}
    </form>
  );
}

function GmailPasswordForm({ other, onAdded, onCancel }: FormProps & { other: ReactNode }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [label, setLabel] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const trust = useCertificateTrust();

  async function add(trusted = trust.trusted) {
    setBusy(true);
    setError(null);
    try {
      // Google shows app passwords in groups of four; the spaces aren't part of it.
      await addGmailAccount(email.trim(), password.replace(/\s+/g, ""), label.trim() || "Personal", trusted);
      onAdded();
    } catch (err) {
      setError(trust.failed(err, (next) => void add(next)));
      setBusy(false);
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    void add();
  }

  return (
    <form onSubmit={submit}>
      {trust.dialog}
      <Intro>
        Turn on 2-Step Verification for your Google account, then create an app password at{" "}
        <TextLink onClick={() => void openExternal(APP_PASSWORDS_URL)}>myaccount.google.com/apppasswords</TextLink>.
      </Intro>
      <fieldset disabled={busy}>
        <Group title="Gmail">
          <Row label="Email" htmlFor="gmail-email">
            <input
              id="gmail-email"
              type="email"
              autoFocus
              autoComplete="off"
              spellCheck={false}
              placeholder="you@gmail.com"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              className={INPUT}
            />
          </Row>
          <Row label="App password" htmlFor="gmail-password" hint={HINTS.accounts.appPassword} description="16 letters, from Google.">
            <input
              id="gmail-password"
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder="abcd efgh ijkl mnop"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className={INPUT}
            />
          </Row>
          <LabelRow id="gmail-label" placeholder="Personal" value={label} onChange={setLabel} />
        </Group>
      </fieldset>
      <FormActions
        label="Add account"
        busyLabel="Checking…"
        busy={busy}
        disabled={!email.trim() || !password.trim()}
        error={error}
        onCancel={onCancel}
      />
      {!busy && <p className="-mt-4 mb-8 px-1 text-[13px] leading-5">{other}</p>}
    </form>
  );
}

/** The last app registration used; not secrets, so localStorage is fine. */
const MICROSOFT_KEY = "spark-rs.microsoft-app";

function savedMicrosoftApp(): { clientId: string; tenant: string } {
  try {
    const saved = JSON.parse(localStorage.getItem(MICROSOFT_KEY) ?? "{}");
    return { clientId: String(saved.clientId ?? ""), tenant: String(saved.tenant ?? "") };
  } catch {
    return { clientId: "", tenant: "" };
  }
}

function MicrosoftForm({ onAdded, onCancel }: FormProps) {
  const [app, setApp] = useState(savedMicrosoftApp);
  const [shared, setShared] = useState("");
  const [label, setLabel] = useState("");
  const signIn = useBrowserSignIn();

  function submit(e: FormEvent) {
    e.preventDefault();
    const clientId = app.clientId.trim();
    const tenant = app.tenant.trim();
    localStorage.setItem(MICROSOFT_KEY, JSON.stringify({ clientId, tenant }));
    const sharedAddress = shared.trim();
    void signIn.start(
      () => addMicrosoftAccount(clientId, tenant, label.trim() || (sharedAddress ? "" : "Work"), sharedAddress),
      onAdded,
    );
  }

  return (
    <form onSubmit={submit}>
      <Intro>
        Use the app registration from your organization's Microsoft Entra admin center (platform: Mobile and desktop,
        redirect URI http://localhost).
      </Intro>
      <fieldset disabled={signIn.waiting}>
        <Group title="Microsoft 365">
          <Row label="Application (client) ID" htmlFor="ms-client" hint={HINTS.accounts.microsoftClient}>
            <input
              id="ms-client"
              autoFocus
              autoComplete="off"
              spellCheck={false}
              placeholder="00000000-0000-0000-0000-000000000000"
              value={app.clientId}
              onChange={(e) => setApp({ ...app, clientId: e.target.value })}
              className={INPUT}
            />
          </Row>
          <Row label="Directory (tenant) ID" htmlFor="ms-tenant" hint={HINTS.accounts.microsoftTenant} description="Or your organization's domain.">
            <input
              id="ms-tenant"
              autoComplete="off"
              spellCheck={false}
              placeholder="contoso.onmicrosoft.com"
              value={app.tenant}
              onChange={(e) => setApp({ ...app, tenant: e.target.value })}
              className={INPUT}
            />
          </Row>
          <Row
            label="Shared mailbox"
            htmlFor="ms-shared"
            hint={HINTS.accounts.sharedMailbox}
            description="Optional. To open a shared mailbox you have access to, enter its address and sign in as yourself."
          >
            <input
              id="ms-shared"
              type="email"
              autoComplete="off"
              spellCheck={false}
              placeholder="support@contoso.com"
              value={shared}
              onChange={(e) => setShared(e.target.value)}
              className={INPUT}
            />
          </Row>
          <LabelRow
            id="ms-label"
            placeholder={shared.trim() ? shared.trim().split("@")[0] || "Shared" : "Work"}
            value={label}
            onChange={setLabel}
          />
        </Group>
      </fieldset>
      {signIn.waiting ? (
        <BrowserWait onCancel={signIn.cancel} className="mb-8" />
      ) : (
        <FormActions
          label="Sign in with Microsoft"
          busyLabel="Signing in…"
          busy={false}
          disabled={!app.clientId.trim() || !app.tenant.trim()}
          error={signIn.error}
          onCancel={onCancel}
        />
      )}
    </form>
  );
}

function ImapForm({ onAdded, onCancel }: FormProps) {
  const [form, setForm] = useState({
    email: "",
    password: "",
    label: "",
    imapHost: "",
    imapPort: "993",
    smtpHost: "",
    smtpPort: "465",
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const set = (patch: Partial<typeof form>) => setForm((f) => ({ ...f, ...patch }));
  const domain = form.email.includes("@") ? form.email.split("@").pop()!.trim() : "";
  const imapHost = form.imapHost.trim() || (domain && `imap.${domain}`);
  const smtpHost = form.smtpHost.trim() || (domain && `smtp.${domain}`);
  const imapPort = port(form.imapPort);
  const smtpPort = port(form.smtpPort);
  const ready = form.email.trim() && form.password && imapHost && smtpHost && imapPort && smtpPort;

  const trust = useCertificateTrust();

  async function add(trusted = trust.trusted) {
    setBusy(true);
    setError(null);
    try {
      await addImapAccount(
        {
          email: form.email.trim(),
          password: form.password,
          label: form.label.trim() || domain || "Mail",
          imapHost,
          imapPort,
          smtpHost,
          smtpPort,
        },
        trusted,
      );
      onAdded();
    } catch (err) {
      setError(trust.failed(err, (next) => void add(next)));
      setBusy(false);
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (ready) void add();
  }

  const portInput = "input input-sm h-8 w-20 rounded-lg border-hairline bg-base-100 text-[13px] focus:outline-primary";
  const hostInput = "input input-sm h-8 w-[178px] rounded-lg border-hairline bg-base-100 text-[13px] focus:outline-primary";
  return (
    <form onSubmit={submit}>
      {trust.dialog}
      <fieldset disabled={busy}>
        <Group title="Account">
          <Row label="Email" htmlFor="imap-email">
            <input
              id="imap-email"
              type="email"
              autoFocus
              autoComplete="off"
              spellCheck={false}
              placeholder="you@example.com"
              value={form.email}
              onChange={(e) => set({ email: e.target.value })}
              className={INPUT}
            />
          </Row>
          <Row label="Password" htmlFor="imap-password" hint={HINTS.accounts.imapPassword}>
            <input
              id="imap-password"
              type="password"
              autoComplete="off"
              value={form.password}
              onChange={(e) => set({ password: e.target.value })}
              className={INPUT}
            />
          </Row>
          <LabelRow id="imap-label" placeholder={domain || "Mail"} value={form.label} onChange={(label) => set({ label })} />
        </Group>
        <Group title="Servers" note="Port 993 or 465 uses TLS; 143 or 587 uses STARTTLS.">
          <Row label="IMAP (incoming)" htmlFor="imap-host" hint={HINTS.accounts.imapServer}>
            <div className="flex items-center gap-1.5">
              <input
                id="imap-host"
                autoComplete="off"
                spellCheck={false}
                placeholder={domain ? `imap.${domain}` : "imap.example.com"}
                value={form.imapHost}
                onChange={(e) => set({ imapHost: e.target.value })}
                className={hostInput}
              />
              <input
                aria-label="IMAP port"
                inputMode="numeric"
                value={form.imapPort}
                onChange={(e) => set({ imapPort: e.target.value })}
                className={portInput}
              />
            </div>
          </Row>
          <Row label="SMTP (outgoing)" htmlFor="smtp-host" hint={HINTS.accounts.smtpServer}>
            <div className="flex items-center gap-1.5">
              <input
                id="smtp-host"
                autoComplete="off"
                spellCheck={false}
                placeholder={domain ? `smtp.${domain}` : "smtp.example.com"}
                value={form.smtpHost}
                onChange={(e) => set({ smtpHost: e.target.value })}
                className={hostInput}
              />
              <input
                aria-label="SMTP port"
                inputMode="numeric"
                value={form.smtpPort}
                onChange={(e) => set({ smtpPort: e.target.value })}
                className={portInput}
              />
            </div>
          </Row>
        </Group>
      </fieldset>
      <FormActions
        label="Add account"
        busyLabel="Checking…"
        busy={busy}
        disabled={!ready}
        error={error}
        onCancel={onCancel}
      />
    </form>
  );
}

/** A port number, or 0 if the text isn't one. */
function port(text: string) {
  const n = Number(text.trim());
  return Number.isInteger(n) && n > 0 && n < 65536 ? n : 0;
}

function LabelRow({
  id,
  placeholder,
  value,
  onChange,
}: {
  id: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <Row label="Label" htmlFor={id} hint={HINTS.accounts.label} description="Shown in the sidebar.">
      <input
        id={id}
        autoComplete="off"
        maxLength={40}
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className={INPUT}
      />
    </Row>
  );
}

// ---- Agents ----

export const ACCESS: { key: AgentAccess; label: string; detail: string; Icon: LucideIcon }[] = [
  { key: "none", label: "No access", detail: "Agents can't see this account.", Icon: CircleX },
  {
    key: "read",
    label: "Read",
    detail: "Agents can list, search and read mail, and see the calendar, contacts and templates.",
    Icon: Eye,
  },
  {
    key: "triage",
    label: "Triage",
    detail: "Agents can also write drafts, archive, pin, snooze, move or delete mail, and accept or block senders.",
    Icon: Inbox,
  },
  {
    key: "send",
    label: "Send",
    detail:
      "Agents can also send drafts as you and change calendar events. Each email waits 30 seconds so you can undo it.",
    Icon: Send,
  },
];

/** What agents may do in each account, and changing it. */
export function useAgents() {
  const [view, setView] = useState<AgentsView | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });

  useEffect(() => {
    void getAgents().then(setView, (error) => setStatus({ kind: "error", text: String(error) }));
  }, []);

  async function change(account: number, access: AgentAccess) {
    try {
      setView(await setAgentAccess(account, access));
      setStatus({ kind: "idle" });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return { view, status, change };
}

/** The commands that connect an agent to spark-cli, which is at `cli`. */
export function AgentCommands({ cli: path }: { cli: string }) {
  const cli = `"${path}"`;
  return (
    <>
      <CommandRow label="Claude Code" command={`claude mcp add --scope user spark-rs -- ${cli} mcp`} />
      <CommandRow label="Codex" command={`codex mcp add spark-rs -- ${cli} mcp`} />
      <CommandRow label="Hermes" command={`hermes mcp add spark-rs --command ${cli} --args mcp`} />
      <CommandRow label="Other agents" description="Their MCP server command." command={`${cli} mcp`} />
      <CommandRow
        label="Skills for Claude Code"
        description="Teach it spark-cli's commands and recipes for jobs like a morning briefing, inbox triage or meeting prep. Other agents: spark-cli skill --list."
        command={`${cli} skill --install "%USERPROFILE%\\.claude\\skills" --all`}
      />
    </>
  );
}

function AgentsPage({ onAddAccount }: { onAddAccount: () => void }) {
  const { view, status, change } = useAgents();

  if (!view) return <StatusLine status={status} />;

  return (
    <>
      <p className="mb-6 text-[13px] leading-5 text-text-2">
        AI agents on this computer, such as Claude Code, Codex and Hermes, can work with your email through
        spark-cli. They see nothing until you allow it here, and they start spark-rs in the background when they
        need it.
      </p>

      <Group
        title="What agents can do"
        hint={HINTS.agents.access}
        note="Emails can contain text written to trick an agent. Allow sending only if you trust the agents you use."
      >
        {view.accounts.length === 0 ? (
          <Row label="No mail accounts yet" description="Demo mail can't be shared with agents.">
            <button className="btn btn-sm h-8 rounded-lg" onClick={onAddAccount}>
              Add account
            </button>
          </Row>
        ) : (
          view.accounts.map((a) => (
            <Row key={a.id} label={a.email} description={a.label}>
              <AccessPicker
                access={a.access}
                label={`What agents can do in ${a.email}`}
                onChange={(access) => void change(a.id, access)}
              />
            </Row>
          ))
        )}
      </Group>

      <Group
        title="Connect an agent"
        hint={HINTS.agents.connect}
        note="Run the command in a terminal, then start a new session in that agent."
      >
        {view.cli ? (
          <AgentCommands cli={view.cli} />
        ) : (
          <Row
            label="spark-cli is missing"
            description="Agents need spark-cli next to spark-rs. Build it with tools\win-arm64\cargo.cmd build -p spark-cli."
          />
        )}
      </Group>

      <AgentActivityGroup />

      <StatusLine status={status} />
    </>
  );
}

/** What agents did, newest first, as spark-rs records it; what they changed can be undone here. */
function AgentActivityGroup() {
  const [reads, setReads] = useState(false);
  const [rows, setRows] = useState<AgentActivity[] | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });

  useEffect(() => {
    let live = true;
    const load = () =>
      void getAgentActivity(reads).then(
        (list) => live && setRows(list),
        (error) => live && setStatus({ kind: "error", text: String(error) }),
      );
    load();
    const stops = [onAgentActivity(load), onAgentSending(load)];
    return () => {
      live = false;
      for (const stop of stops) stop();
    };
  }, [reads]);

  async function undo(row: AgentActivity) {
    try {
      const left = await undoAgentActivity(row.id);
      setRows(await getAgentActivity(reads));
      setStatus(
        left.length
          ? { kind: "ok", text: `Undone, except what changed since: ${left.join("; ")}.` }
          : { kind: "idle" },
      );
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return (
    <>
      <div data-setting="Agent activity" className="mb-2 flex items-center justify-between px-1">
        <div className="flex items-center gap-1">
          <h3 className="text-[13px] font-semibold text-text-2">Agent activity</h3>
          <Hint {...HINTS.agents.activity} about="Agent activity" />
        </div>
        <div role="radiogroup" aria-label="Show" className="flex rounded-full border border-hairline bg-base-200 p-0.5 text-xs">
          {[
            { key: false, label: "Changes" },
            { key: true, label: "All activity" },
          ].map((choice) => (
            <button
              key={choice.label}
              role="radio"
              aria-checked={reads === choice.key}
              onClick={() => setReads(choice.key)}
              className={`h-6 rounded-full px-2.5 ${
                reads === choice.key ? "bg-base-100 text-primary shadow-sm" : "text-text-2 hover:text-base-content"
              }`}
            >
              {choice.label}
            </button>
          ))}
        </div>
      </div>
      <Group note="Kept on this computer for 30 days. Sends and calendar changes can't be undone here.">
        {rows === null ? null : rows.length === 0 ? (
          <Row
            label={reads ? "No agent activity yet" : "No changes by agents yet"}
            description="What agents connected through spark-cli do shows here."
          />
        ) : (
          rows.map((row) => (
            <div key={row.id} className="flex min-h-[44px] items-center gap-3 px-4 py-2">
              <div className="min-w-0 flex-1">
                <div className="text-[13px] leading-5">
                  <span className="font-medium">{row.agent}</span> {row.summary}
                </div>
                <div className="text-xs leading-[18px] text-text-2">
                  {formatAgo(row.at)}
                  {row.result === "blocked" && " · Not allowed"}
                  {row.result === "error" && " · Failed"}
                  {row.undone && " · Undone"}
                  {row.result !== "success" && row.detail && (
                    <span className="block truncate" title={row.detail}>
                      {row.detail}
                    </span>
                  )}
                </div>
              </div>
              {row.canUndo && (
                <button className="btn btn-ghost btn-sm h-8 rounded-lg text-text-2" onClick={() => void undo(row)}>
                  Undo
                </button>
              )}
            </div>
          ))
        )}
      </Group>
      <StatusLine status={status} />
    </>
  );
}

/** Spark's four-way access switch: no access, read, triage, send. */
export function AccessPicker({
  access,
  label,
  onChange,
}: {
  access: AgentAccess;
  label: string;
  onChange: (access: AgentAccess) => void;
}) {
  return (
    <div role="radiogroup" aria-label={label} className="flex rounded-full border border-hairline bg-base-200 p-0.5">
      {ACCESS.map(({ key, label, detail, Icon }) => (
        <button
          key={key}
          role="radio"
          aria-checked={access === key}
          aria-label={label}
          {...tipAttrs({ label, detail })}
          onClick={() => onChange(key)}
          className={`grid h-7 w-10 place-items-center rounded-full ${
            access === key ? "bg-base-100 text-primary shadow-sm" : "text-text-2 hover:text-base-content"
          }`}
        >
          <Icon size={15} />
        </button>
      ))}
    </div>
  );
}

function CommandRow({ label, description, command }: { label: string; description?: string; command: string }) {
  const [copied, setCopied] = useState(false);

  function copy() {
    void navigator.clipboard.writeText(command).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    });
  }

  return (
    <div className="px-4 py-2.5">
      <div className="flex min-h-8 items-center gap-3">
        <div className="min-w-0 flex-1">
          <div className="text-[13px] font-medium leading-5">{label}</div>
          {description && <div className="text-xs leading-[18px] text-text-2">{description}</div>}
        </div>
        <button className="btn btn-ghost btn-sm h-8 gap-1.5 rounded-lg text-text-2" onClick={copy}>
          {copied ? <Check size={14} /> : <Copy size={14} />}
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <code className="mt-1 block select-text break-all rounded-lg bg-base-200 px-2.5 py-1.5 font-mono text-xs text-text-2">
        {command}
      </code>
    </div>
  );
}

// ---- Gatekeeper ----

const GATEKEEPER_CHOICES: { key: GatekeeperMode; label: string; detail: string }[] = [
  {
    key: "beforeInbox",
    label: "Screen new senders before the Inbox",
    detail: "Their mail waits in New senders at the top of the Inbox, out of the list until you accept them.",
  },
  {
    key: "insideInbox",
    label: "Screen new senders inside the Inbox",
    detail: "Their mail goes to the Inbox, and asks you to accept or block the sender when you open it.",
  },
  {
    key: "off",
    label: "Don't screen new senders",
    detail: "Everyone goes to the Inbox, including whoever is waiting now. You can still block a sender from an email's ⋯ menu.",
  },
];

export function GatekeeperChoice({ mode, onMode }: { mode: GatekeeperMode; onMode: (mode: GatekeeperMode) => void }) {
  return (
    <div role="radiogroup" aria-label="Gatekeeper mode" className="grid gap-2">
      {GATEKEEPER_CHOICES.map((c) => (
        <button
          key={c.key}
          role="radio"
          aria-checked={mode === c.key}
          onClick={() => mode !== c.key && onMode(c.key)}
          className={`rounded-2xl border px-3.5 py-3 text-left ${
            mode === c.key ? "border-primary bg-primary/5 ring-1 ring-primary" : "border-hairline hover:border-splitter"
          }`}
        >
          <span className="block text-[13px] font-semibold leading-5">{c.label}</span>
          <span className="block text-xs leading-4 text-text-2">{c.detail}</span>
        </button>
      ))}
    </div>
  );
}

function GatekeeperPage({ mode, onMode }: { mode: GatekeeperMode; onMode: (mode: GatekeeperMode) => void }) {
  return (
    <section data-setting="Screen new senders" className="mb-7">
      <p className="mb-4 px-1 text-[13px] leading-5 text-text-2">
        The Gatekeeper keeps unwanted mail out of your Inbox: the first time someone writes, you accept or block them.{" "}
        <Hint {...HINTS.gatekeeper.mode} about="the Gatekeeper" />
      </p>
      <GatekeeperChoice mode={mode} onMode={onMode} />
      <p className="mt-2 px-1 text-xs leading-[18px] text-text-2">
        A decision counts for all your accounts, and you can accept or block a whole domain from an email. Colleagues
        at your work domain, people you've written to, and notifications from a few big companies (GitHub, Google,
        Microsoft…) get through without asking. A blocked sender's mail goes to the Blocked folder on the server.
      </p>
    </section>
  );
}

// ---- Priority ----

/** Priority emails in the Inbox, and the Priority senders, whose mail is all Priority. */
function PriorityPage({
  lines,
  onLines,
  senders,
  onPrioritize,
}: {
  lines: number;
  onLines: (lines: number) => void;
  senders: string[];
  onPrioritize: (addresses: string[], priority: boolean) => void;
}) {
  const [address, setAddress] = useState("");
  const accounts = useAccounts();
  const key = address.trim().toLowerCase();
  const own = accounts.some((a) => a.email.toLowerCase() === key);
  const listed = senders.some((s) => s.toLowerCase() === key);
  const valid = /^[^\s@]+@[^\s@]+$/.test(key) && !own && !listed;

  function add(e: FormEvent) {
    e.preventDefault();
    if (!valid) return;
    onPrioritize([address.trim()], true);
    setAddress("");
  }

  return (
    <>
      <Group title="Priority emails in Inbox">
        <Row
          label="Show"
          description="Priority emails stay on top of your Inbox until they're Done. Show all opens the rest."
          htmlFor="priority-lines"
          hint={HINTS.priority.lines}
        >
          <select
            id="priority-lines"
            value={lines}
            onChange={(e) => onLines(Number(e.target.value))}
            className="select select-sm h-8 w-40 rounded-lg border-hairline text-[13px]"
          >
            {PRIORITY_LINE_CHOICES.map((n) => (
              <option key={n} value={n}>
                {n === 0 ? "All emails" : plural(n, "Line")}
              </option>
            ))}
          </select>
        </Row>
      </Group>

      <Group
        title="Priority senders"
        hint={HINTS.priority.senders}
        note="Every email from a Priority sender is Priority, the ones you have and the ones still to come. You can also add a sender from an email's ⋯ menu or the Command Center."
      >
        {senders.map((sender) => (
          <Row key={sender} label={sender}>
            <button
              className="btn btn-ghost btn-sm h-8 rounded-lg"
              aria-label={`Remove ${sender} from Priority senders`}
              onClick={() => onPrioritize([sender], false)}
            >
              Remove
            </button>
          </Row>
        ))}
        <div className="px-4 py-2.5">
          <form onSubmit={add} className="flex items-center gap-2">
            <input
              type="email"
              value={address}
              onChange={(e) => setAddress(e.target.value)}
              placeholder="name@example.com"
              aria-label="Address to add to Priority senders"
              className="input input-sm h-8 min-w-0 flex-1 rounded-lg border-hairline text-[13px]"
            />
            <button type="submit" className="btn btn-sm h-8 rounded-lg" disabled={!valid}>
              <Plus size={15} /> Add
            </button>
          </form>
          {(own || listed) && (
            <p className="mt-1.5 text-xs text-text-2">
              {own ? "That's one of your own addresses." : "That's a Priority sender already."}
            </p>
          )}
        </div>
      </Group>
    </>
  );
}

// ---- Notifications ----

/** What copying a sign-in code does to its email. */
const AFTER_CODE_COPY_CHOICES: { key: AfterCodeCopy; label: string }[] = [
  { key: "keep", label: "Leave it" },
  { key: "read", label: "Mark as Read" },
  { key: "done", label: "Mark as Done" },
];

const BADGE_CHOICES: { key: BadgeCount; label: string }[] = [
  { key: "new", label: "New emails" },
  { key: "inbox", label: "Whole Inbox" },
  { key: "off", label: "Off" },
];

/** When the meeting pop-up shows, as Spark offers it. */
/** Spark's Default event duration choices, in minutes. */
const DURATION_CHOICES: { minutes: number; label: string }[] = [
  { minutes: 15, label: "15 minutes" },
  { minutes: 30, label: "30 minutes" },
  { minutes: 45, label: "45 minutes" },
  { minutes: 60, label: "1 hour" },
  { minutes: 90, label: "1 hour 30 minutes" },
  { minutes: 120, label: "2 hours" },
];

const POPUP_CHOICES: { key: string; label: string }[] = [
  { key: "off", label: "Off" },
  { key: "0", label: "When meeting starts" },
  ...[1, 2, 3, 5, 10, 15].map((m) => ({ key: String(m), label: `${m} minute${m === 1 ? "" : "s"} before` })),
];

const NOTIFY_CHOICES: { key: NotifyFor; label: string; detail: string }[] = [
  { key: "people", label: "Smart", detail: "Only mail from people" },
  { key: "all", label: "All", detail: "Every new email" },
  { key: "priority", label: "Priority", detail: "Only Priority mail" },
  { key: "off", label: "Off", detail: "No new mail alerts" },
];

/** The app's preferences, and changing them: saved at once, and put back if saving fails. */
export function usePrefs() {
  const [prefs, setPrefs] = useState<Prefs | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });

  useEffect(() => {
    const load = () => void getPrefs().then(setPrefs, (error) => setStatus({ kind: "error", text: String(error) }));
    load();
    // Saved meanwhile in another window: this page's next change starts from that, not its old copy.
    return onSettingsChanged(load);
  }, []);

  async function change(patch: Partial<Prefs>) {
    if (!prefs) return;
    const before = prefs;
    setPrefs({ ...before, ...patch });
    try {
      setPrefs(await savePrefs({ ...before, ...patch }));
      setStatus({ kind: "idle" });
    } catch (error) {
      setPrefs(before);
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return { prefs, status, setStatus, change };
}

// ---- Home Screen ----

/** Seconds after midnight as an `<input type="time">` value. */
const timeValue = (at: number) =>
  `${String(Math.floor(at / 3600)).padStart(2, "0")}:${String(Math.floor((at % 3600) / 60)).padStart(2, "0")}`;

function HomeScreenPage({ settings, onChange }: { settings: HomeSettings; onChange: (settings: HomeSettings) => void }) {
  const set = (patch: Partial<HomeSettings>) => onChange({ ...settings, ...patch });
  const setTime = (index: number, patch: Partial<FocusTime>) =>
    set({ focusTimes: settings.focusTimes.map((f, i) => (i === index ? { ...f, ...patch } : f)) });
  const minutes = Math.round(settings.timeout / 60);
  /** The minutes field as typed; it saves once it holds 1 to 99. */
  const [typed, setTyped] = useState(String(minutes));
  useEffect(() => setTyped(String(minutes)), [minutes]);
  const on = settings.enabled;

  function typeMinutes(text: string) {
    setTyped(text);
    const n = Number(text);
    if (Number.isInteger(n) && n >= TIMEOUT_MIN && n <= TIMEOUT_MAX && n !== minutes) set({ timeout: n * 60 });
  }

  return (
    <>
      <Group>
        <Row
          label="Enable Home Screen"
          description="Between visits to your Inbox, a calm screen greets you with what came while you were away."
          htmlFor="home-enabled"
          hint={HINTS.home.enable}
        >
          <Switch id="home-enabled" on={on} onToggle={() => set({ enabled: !on })} />
        </Row>
        <div data-setting="Show Home Screen after" className="flex min-h-[52px] items-center gap-4 px-4 py-2.5">
          <div className="min-w-0 flex-1">
            <div className={`flex flex-wrap items-baseline gap-x-2 text-[13px] font-medium leading-8 ${on ? "" : "opacity-40"}`}>
              <label htmlFor="home-timeout-on">Show Home Screen after</label>
              <input
                type="number"
                min={TIMEOUT_MIN}
                max={TIMEOUT_MAX}
                value={typed}
                disabled={!on || !settings.timeoutEnabled}
                onChange={(e) => typeMinutes(e.target.value)}
                onBlur={() => setTyped(String(minutes))}
                aria-label="Minutes of inactivity"
                className="input input-sm h-8 w-16 rounded-lg border-hairline px-2 text-center text-[13px]"
              />
              <span>min inactivity</span>
              <span className="-ml-1 flex self-center">
                <Hint {...HINTS.home.timeout} about="Show Home Screen after" />
              </span>
            </div>
            <div className="text-xs leading-[18px] text-text-2">
              The Home Screen comes back when spark-rs has been in the background this long, except while you write or
              read an email.
            </div>
          </div>
          <Switch
            id="home-timeout-on"
            on={settings.timeoutEnabled}
            disabled={!on}
            onToggle={() => set({ timeoutEnabled: !settings.timeoutEnabled })}
          />
        </div>
      </Group>

      <Group
        title="Email Focus"
        note={
          on && settings.focusScheduleEnabled
            ? "Remind me sends a notification at that time, unless spark-rs is in front."
            : undefined
        }
      >
        <Row
          label="Set Email Focus Schedule"
          description="Choose the times you plan to check your email. In between, the Home Screen says when the next one is."
          htmlFor="home-schedule"
          hint={HINTS.home.schedule}
        >
          <Switch
            id="home-schedule"
            on={settings.focusScheduleEnabled}
            disabled={!on}
            onToggle={() => set({ focusScheduleEnabled: !settings.focusScheduleEnabled })}
          />
        </Row>
        {on &&
          settings.focusScheduleEnabled &&
          settings.focusTimes.map((f, i) => {
            const label = focusLabel(f.name);
            return (
              <div key={`${f.name}`} className="flex min-h-[52px] flex-wrap items-center gap-x-4 gap-y-2 px-4 py-2.5">
                <Switch id={`focus-${i}`} on={f.enabled} onToggle={() => setTime(i, { enabled: !f.enabled })} />
                <label htmlFor={`focus-${i}`} className="min-w-0 flex-1 truncate text-[13px] font-medium">
                  {label}
                </label>
                <input
                  type="time"
                  value={timeValue(f.at)}
                  disabled={!f.enabled}
                  onChange={(e) => {
                    const [h, m] = e.target.value.split(":").map(Number);
                    if (Number.isInteger(h) && Number.isInteger(m)) setTime(i, { at: h * 3600 + m * 60 });
                  }}
                  aria-label={`${label} time`}
                  className="input input-sm h-8 w-32 rounded-lg border-hairline text-[13px] disabled:opacity-40"
                />
                <label className={`flex items-center gap-1.5 text-[13px] ${f.enabled ? "" : "opacity-40"}`}>
                  <input
                    type="checkbox"
                    className="checkbox checkbox-xs rounded"
                    checked={f.remindMe}
                    disabled={!f.enabled}
                    onChange={() => setTime(i, { remindMe: !f.remindMe })}
                  />
                  Remind me
                </label>
                <button
                  className="btn btn-circle btn-ghost btn-sm text-text-2"
                  aria-label={`Delete ${label}`}
                  {...tipAttrs("Delete")}
                  onClick={() => set({ focusTimes: settings.focusTimes.filter((_, j) => j !== i) })}
                >
                  <Trash2 size={15} />
                </button>
              </div>
            );
          })}
      </Group>

      {on && settings.focusScheduleEnabled && (
        <div className="flex gap-2">
          <button className="btn btn-sm h-8 rounded-lg" onClick={() => set({ focusTimes: addFocusTime(settings.focusTimes) })}>
            <Plus size={14} /> Add Email Focus Time
          </button>
          <button
            className="btn btn-ghost btn-sm h-8 rounded-lg text-error"
            onClick={() => onChange({ ...HOME_DEFAULTS, filter: settings.filter })}
          >
            Reset Settings
          </button>
        </div>
      )}
    </>
  );
}

export function NotifyChoice({ notify, onNotify }: { notify: NotifyFor; onNotify: (notify: NotifyFor) => void }) {
  return (
    <div role="radiogroup" aria-label="Notify me about new mail" className="grid grid-cols-4 gap-3">
      {NOTIFY_CHOICES.map((c) => (
        <button
          key={c.key}
          role="radio"
          aria-checked={notify === c.key}
          onClick={() => onNotify(c.key)}
          className={`rounded-2xl border px-3.5 py-3 text-left ${
            notify === c.key
              ? "border-primary bg-primary/5 ring-1 ring-primary"
              : "border-hairline hover:border-splitter"
          }`}
        >
          <span className="block text-[13px] font-semibold leading-5">{c.label}</span>
          <span className="block text-xs leading-4 text-text-2">{c.detail}</span>
        </button>
      ))}
    </div>
  );
}

function NotificationsPage() {
  const { prefs, status, setStatus, change } = usePrefs();
  const accounts = useAccounts().filter((a) => !a.demo);

  async function test() {
    setStatus({ kind: "busy", what: "Sending…" });
    try {
      await testNotification();
      setStatus({ kind: "ok", text: "Sent to Windows. If no banner appears, check Notification Center and Do not disturb." });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  async function preview() {
    try {
      await previewMeetingPopup();
      setStatus({ kind: "idle" });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  if (!prefs) return <StatusLine status={status} />;
  const off = prefs.notify === "off";

  return (
    <>
      <section data-setting="Notify me about new mail" className="mb-7">
        <GroupTitle title="Notify me about new mail" hint={HINTS.notifications.newMail} />
        <NotifyChoice notify={prefs.notify} onNotify={(notify) => void change({ notify })} />
        <p className="mt-2 px-1 text-xs leading-[18px] text-text-2">
          Smart leaves out notifications and newsletters. Priority is mail from Priority senders and in Priority
          conversations. Mail waiting in New senders stays quiet unless it has a sign-in code and code alerts are on.
        </p>
      </section>

      <Group>
        <Row
          label="Notify while using spark-rs"
          description="Also show new mail, snooze and reminder notifications when the main window is in front."
          htmlFor="notify-in-front"
        >
          <Switch
            id="notify-in-front"
            on={prefs.notifyInFront}
            onToggle={() => void change({ notifyInFront: !prefs.notifyInFront })}
          />
        </Row>
        <Row
          label="Sound"
          description="Windows' New Mail sound for new mail, snoozes and reminders."
          htmlFor="notify-sound"
          hint={HINTS.notifications.sound}
        >
          <Switch id="notify-sound" on={prefs.sound} onToggle={() => void change({ sound: !prefs.sound })} />
        </Row>
        <Row
          label="Snoozed mail returns"
          description="A notification when snoozed mail comes back to the Inbox."
          htmlFor="snooze-alert"
          hint={HINTS.notifications.snoozed}
        >
          <Switch id="snooze-alert" on={prefs.snoozeAlert} onToggle={() => void change({ snoozeAlert: !prefs.snoozeAlert })} />
        </Row>
        <Row
          label="Sign-in codes"
          description="Emails with a one-time code notify from any sender, with a button that copies the code."
          htmlFor="code-alerts"
          hint={HINTS.notifications.signInCodes}
        >
          <Switch
            id="code-alerts"
            on={prefs.codeAlerts}
            disabled={off}
            onToggle={() => void change({ codeAlerts: !prefs.codeAlerts })}
          />
        </Row>
        <Row
          label="After copying a code"
          description="What copying a sign-in code, from a notification or the list, does to its email."
          htmlFor="after-code-copy"
          hint={HINTS.notifications.afterCode}
        >
          <select
            id="after-code-copy"
            value={prefs.afterCodeCopy}
            onChange={(e) => void change({ afterCodeCopy: e.target.value as AfterCodeCopy })}
            className="select select-sm h-8 w-40 rounded-lg border-hairline text-[13px]"
          >
            {AFTER_CODE_COPY_CHOICES.map((c) => (
              <option key={c.key} value={c.key}>
                {c.label}
              </option>
            ))}
          </select>
        </Row>
        <Row label="Test notification" description="Check how new mail will look and sound.">
          <button className="btn btn-sm h-8 rounded-lg" disabled={status.kind === "busy"} onClick={() => void test()}>
            Send test
          </button>
        </Row>
      </Group>

      <Group title="App icon badge" hint={accounts.length > 1 ? HINTS.notifications.badgeAccounts : undefined}>
        <Row
          label="Badge count"
          description="The number on spark-rs's taskbar button: unread conversations in the Inbox, or all of them."
          htmlFor="badge-count"
          hint={HINTS.notifications.badge}
        >
          <select
            id="badge-count"
            value={prefs.badge}
            onChange={(e) => void change({ badge: e.target.value as BadgeCount })}
            className="select select-sm h-8 w-40 rounded-lg border-hairline text-[13px]"
          >
            {BADGE_CHOICES.map((c) => (
              <option key={c.key} value={c.key}>
                {c.label}
              </option>
            ))}
          </select>
        </Row>
        {accounts.length > 1 &&
          accounts.map((a) => {
            const included = !prefs.badgeExcluded.includes(a.id);
            return (
              <Row key={a.id} label={a.label} description={a.email} htmlFor={`badge-${a.id}`}>
                <Switch
                  id={`badge-${a.id}`}
                  on={included}
                  disabled={prefs.badge === "off"}
                  onToggle={() =>
                    void change({
                      badgeExcluded: included
                        ? [...prefs.badgeExcluded, a.id]
                        : prefs.badgeExcluded.filter((id) => id !== a.id),
                    })
                  }
                />
              </Row>
            );
          })}
      </Group>

      <Group title="Calendar">
        <Row
          label="Event alerts"
          description="A notification at each event's alert time, as set in Outlook or Google Calendar, with Snooze. Clicking it opens the event."
          htmlFor="event-alerts"
          hint={HINTS.notifications.eventAlerts}
        >
          <Switch id="event-alerts" on={prefs.eventAlerts} onToggle={() => void change({ eventAlerts: !prefs.eventAlerts })} />
        </Row>
        <Row label="Default event duration" description="How long a new event lasts." htmlFor="event-minutes">
          <select
            id="event-minutes"
            value={prefs.eventMinutes}
            onChange={(e) => void change({ eventMinutes: Number(e.target.value) })}
            className="select select-sm h-8 w-44 rounded-lg border-hairline text-[13px]"
          >
            {DURATION_CHOICES.map((c) => (
              <option key={c.minutes} value={c.minutes}>
                {c.label}
              </option>
            ))}
          </select>
        </Row>
        <Row label="Default alert for new events" htmlFor="event-alert" hint={HINTS.notifications.eventAlert}>
          <select
            id="event-alert"
            value={prefs.eventAlert ?? "none"}
            onChange={(e) => void change({ eventAlert: e.target.value === "none" ? null : Number(e.target.value) })}
            className="select select-sm h-8 w-44 rounded-lg border-hairline text-[13px]"
          >
            {alertChoices(false, prefs.eventAlert).map((c) => (
              <option key={c.value ?? "none"} value={c.value ?? "none"}>
                {c.label}
              </option>
            ))}
          </select>
        </Row>
        <Row label="Default all-day event alert" htmlFor="all-day-alert" hint={HINTS.notifications.allDayAlert}>
          <select
            id="all-day-alert"
            value={prefs.allDayAlert ?? "none"}
            onChange={(e) => void change({ allDayAlert: e.target.value === "none" ? null : Number(e.target.value) })}
            className="select select-sm h-8 w-44 rounded-lg border-hairline text-[13px]"
          >
            {alertChoices(true, prefs.allDayAlert).map((c) => (
              <option key={c.value ?? "none"} value={c.value ?? "none"}>
                {c.label}
              </option>
            ))}
          </select>
        </Row>
      </Group>

      <Group title="Meeting pop-up">
        <Row
          label="Show meeting pop-up"
          description="A card over your other windows before each meeting, with the time left and a button to join the call."
          htmlFor="meeting-popup"
          hint={HINTS.notifications.meetingPopup}
        >
          <select
            id="meeting-popup"
            value={prefs.meetingPopup ? String(prefs.meetingPopupMinutes) : "off"}
            onChange={(e) =>
              void change(
                e.target.value === "off"
                  ? { meetingPopup: false }
                  : { meetingPopup: true, meetingPopupMinutes: Number(e.target.value) },
              )
            }
            className="select select-sm h-8 w-44 rounded-lg border-hairline text-[13px]"
          >
            {POPUP_CHOICES.map((c) => (
              <option key={c.key} value={c.key}>
                {c.label}
              </option>
            ))}
          </select>
        </Row>
        <Row
          label="Only meetings with others"
          description="Leaves out events with no one else and no call link, like focus time."
          htmlFor="meeting-popup-guests"
        >
          <Switch
            id="meeting-popup-guests"
            on={prefs.meetingPopupGuestsOnly}
            disabled={!prefs.meetingPopup}
            onToggle={() => void change({ meetingPopupGuestsOnly: !prefs.meetingPopupGuestsOnly })}
          />
        </Row>
        <Row label="Sound" description="A soft chime as each meeting pops up." htmlFor="meeting-popup-sound">
          <Switch
            id="meeting-popup-sound"
            on={prefs.meetingPopupSound}
            disabled={!prefs.meetingPopup}
            onToggle={() => void change({ meetingPopupSound: !prefs.meetingPopupSound })}
          />
        </Row>
        <Row label="Preview" description="Shows a sample meeting in the pop-up.">
          <button className="btn btn-sm h-8 rounded-lg" onClick={() => void preview()}>
            Show
          </button>
        </Row>
      </Group>

      <Group title="In the background">
        <Row
          label="Keep running when closed"
          description="Closing the window leaves spark-rs in the notification area, checking for mail. Quit from its icon there."
          htmlFor="keep-running"
          hint={HINTS.notifications.keepRunning}
        >
          <Switch
            id="keep-running"
            on={prefs.keepRunning}
            onToggle={() => void change({ keepRunning: !prefs.keepRunning })}
          />
        </Row>
        <Row
          label="Open at sign-in"
          description="Starts in the background when you sign in to Windows."
          htmlFor="open-at-login"
        >
          <Switch
            id="open-at-login"
            on={prefs.openAtLogin}
            onToggle={() => void change({ openAtLogin: !prefs.openAtLogin })}
          />
        </Row>
      </Group>

      <StatusLine status={status} />
    </>
  );
}

// ---- Composer ----

const UNDO_SEND_SECONDS = [5, 10, 15, 30, 60];

function ComposerPage() {
  const { prefs, status, change } = usePrefs();
  const replyInline = useReplyInline();
  const autocorrect = useAutocorrect();
  const accounts = useAccounts().filter((a) => !a.demo);
  const [mail, setMail] = useState<{ supported: boolean; default: boolean } | null>(null);
  const [mailStatus, setMailStatus] = useState<Status>({ kind: "idle" });
  useEffect(() => {
    const check = () => void mailApp().then(setMail, () => {});
    check();
    // Back from Windows' Default apps, it may be the default now.
    window.addEventListener("focus", check);
    return () => window.removeEventListener("focus", check);
  }, []);
  if (!prefs) return <StatusLine status={status} />;
  const setAuto = (field: "autoCc" | "autoBcc", account: number, value: string) => {
    const next = { ...prefs[field] };
    if (value.trim()) next[String(account)] = value.trim();
    else delete next[String(account)];
    if ((prefs[field][String(account)] ?? "") !== (next[String(account)] ?? "")) void change({ [field]: next });
  };
  return (
    <>
      <Group title="Writing">
        <Row
          label="Autocorrect"
          description="Use an offline English dictionary to correct spelling in the subject and message as you type. Press Backspace after a correction to keep your spelling."
          htmlFor="autocorrect"
          hint={HINTS.composer.autocorrect}
        >
          <Switch id="autocorrect" on={autocorrect} onToggle={() => saveAutocorrect(!autocorrect)} />
        </Row>
      </Group>
      <Group title="Replies">
        <Row
          label="Reply in the conversation"
          description="Reply, Reply all and Forward open under the conversation's last email. Off, they open in a floating window. Full screen works either way."
          htmlFor="reply-inline"
        >
          <Switch id="reply-inline" on={replyInline} onToggle={() => saveReplyInline(!replyInline)} />
        </Row>
      </Group>
      <Group title="Sending">
        <Row
          label="Undo Send"
          description="How long you have to take a message back after pressing Send."
          htmlFor="undo-send"
          hint={HINTS.composer.undoSend}
        >
          <select
            id="undo-send"
            value={prefs.undoSendSeconds}
            onChange={(e) => void change({ undoSendSeconds: Number(e.target.value) })}
            className="select select-sm h-8 w-40 rounded-lg border-hairline text-[13px]"
          >
            {UNDO_SEND_SECONDS.map((n) => (
              <option key={n} value={n}>
                {n} seconds
              </option>
            ))}
          </select>
        </Row>
        <Row
          label="Mark as Done after sending replies"
          description="Replies start with Send and Done on: the email you answer leaves the Inbox when you send."
          htmlFor="send-and-done"
          hint={HINTS.composer.sendAndDone}
        >
          <Switch id="send-and-done" on={prefs.sendAndDone} onToggle={() => void change({ sendAndDone: !prefs.sendAndDone })} />
        </Row>
        <Row
          label="Attachments with Replies"
          description="Whether a reply takes the files of the email you answer."
          htmlFor="reply-attachments"
          hint={HINTS.composer.replyAttachments}
        >
          <select
            id="reply-attachments"
            value={prefs.replyAttachments}
            onChange={(e) => void change({ replyAttachments: e.target.value as Prefs["replyAttachments"] })}
            className="select select-sm h-8 w-40 rounded-lg border-hairline text-[13px]"
          >
            <option value="never">Never include</option>
            <option value="ask">Ask Every Time</option>
            <option value="always">Always include</option>
          </select>
        </Row>
      </Group>
      {mail?.supported && (
        <Group
          title="Default email app"
          note="Windows asks you to choose spark-rs for email in its Default apps settings."
        >
          <Row
            label="Open email links in spark-rs"
            description="Email links (mailto:) start a new email here."
            hint={HINTS.composer.defaultApp}
          >
            {mail.default ? (
              <span className="flex items-center gap-1.5 text-[13px] text-success">
                <CircleCheck size={14} />
                Default
              </span>
            ) : (
              <button
                className="btn btn-sm"
                onClick={() =>
                  void makeDefaultMailApp().then(
                    () => setMailStatus({ kind: "idle" }),
                    (error) => setMailStatus({ kind: "error", text: String(error) }),
                  )
                }
              >
                Make Default
              </button>
            )}
          </Row>
          {mailStatus.kind !== "idle" && (
            <div className="px-4 py-2">
              <StatusLine status={mailStatus} />
            </div>
          )}
        </Group>
      )}
      {accounts.length > 0 && (
        <Group
          title="Automatic Cc and Bcc"
          note="Added to every new message, reply and forward from the account."
          hint={HINTS.composer.autoCc}
        >
          {accounts.map((a) => (
            <Row key={a.id} label={a.label} description={a.email}>
              <div className="flex flex-col gap-1.5">
                {(["autoCc", "autoBcc"] as const).map((field) => (
                  <input
                    key={`${field}-${prefs[field][String(a.id)] ?? ""}`}
                    aria-label={`${field === "autoCc" ? "Cc" : "Bcc"} for ${a.label}`}
                    placeholder={field === "autoCc" ? "Cc" : "Bcc"}
                    spellCheck={false}
                    defaultValue={prefs[field][String(a.id)] ?? ""}
                    onBlur={(e) => setAuto(field, a.id, e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
                    className={`${INPUT} h-8 w-56`}
                  />
                ))}
              </div>
            </Row>
          ))}
        </Group>
      )}
      <Group title="GIFs" note="The GIF button in the composer searches GIPHY with this key. Searches go straight to GIPHY.">
        <GifKeyRow />
      </Group>
      <Group title="Recipients">
        <Row
          label="Suggest recipients"
          description="Suggests people from your mail as you type in To, Cc and Bcc."
          htmlFor="suggest-recipients"
          hint={HINTS.composer.suggestRecipients}
        >
          <Switch
            id="suggest-recipients"
            on={prefs.suggestRecipients}
            onToggle={() => void change({ suggestRecipients: !prefs.suggestRecipients })}
          />
        </Row>
      </Group>
      <StatusLine status={status} />
    </>
  );
}

/** The GIPHY key: saved or not, never shown. */
function GifKeyRow() {
  const [hasKey, setHasKey] = useState<boolean | null>(null);
  const [replacing, setReplacing] = useState(false);
  const [draft, setDraft] = useState("");
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  useEffect(() => {
    const load = () => void hasGifKey().then(setHasKey, (error) => setStatus({ kind: "error", text: String(error) }));
    load();
    return onSettingsChanged(load);
  }, []);

  async function save(key: string) {
    try {
      setHasKey(await saveGifKey(key));
      setDraft("");
      setReplacing(false);
      setStatus({ kind: "idle" });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return (
    <>
      <Row
        label="GIPHY API key"
        htmlFor="gif-key"
        hint={HINTS.composer.gifKey}
        description={
          hasKey && !replacing ? `Saved in ${KEY_STORE}.` : `Free from developers.giphy.com. Stored in ${KEY_STORE}.`
        }
      >
        {hasKey === null ? null : !hasKey || replacing ? (
          <form
            className="flex items-center gap-1.5"
            onSubmit={(e) => {
              e.preventDefault();
              if (draft.trim()) void save(draft);
            }}
          >
            <input
              id="gif-key"
              type="password"
              autoComplete="off"
              spellCheck={false}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              className={`${INPUT} w-48`}
            />
            <button type="submit" className="btn btn-sm h-8 rounded-lg" disabled={!draft.trim()}>
              Save
            </button>
            {replacing && (
              <button
                type="button"
                className="btn btn-ghost btn-sm h-8 rounded-lg"
                onClick={() => {
                  setReplacing(false);
                  setDraft("");
                }}
              >
                Cancel
              </button>
            )}
          </form>
        ) : (
          <div className="flex items-center gap-1.5">
            <span className="flex h-8 items-center gap-1.5 rounded-lg bg-base-200 px-3 text-[13px] text-text-2">
              <KeyRound size={14} /> ••••••••••••
            </span>
            <button className="btn btn-sm h-8 rounded-lg" onClick={() => setReplacing(true)}>
              Replace
            </button>
            <button className="btn btn-ghost btn-sm h-8 rounded-lg text-error" onClick={() => void save("")}>
              Remove
            </button>
          </div>
        )}
      </Row>
      {status.kind !== "idle" && (
        <div className="px-4 py-2">
          <StatusLine status={status} />
        </div>
      )}
    </>
  );
}

// ---- Appearance ----

export const THEMES: { key: ThemePref; label: string; Icon: LucideIcon }[] = [
  { key: "system", label: "System", Icon: Monitor },
  { key: "light", label: "Light", Icon: Sun },
  { key: "dark", label: "Dark", Icon: Moon },
  { key: "terminal", label: "Terminal", Icon: SquareTerminal },
];

export function ThemeChoice({ theme, onTheme }: { theme: ThemePref; onTheme: (theme: ThemePref) => void }) {
  return (
    <div role="radiogroup" aria-label="Theme" className="grid grid-cols-4 gap-3">
      {THEMES.map(({ key, label, Icon }) => (
        <button
          key={key}
          role="radio"
          aria-checked={theme === key}
          onClick={() => onTheme(key)}
          className={`rounded-2xl border p-2 text-left ${
            theme === key ? "border-primary ring-1 ring-primary" : "border-hairline hover:border-splitter"
          }`}
        >
          <ThemePreview kind={key} />
          <span className="mt-2 flex items-center gap-1.5 px-1 text-[13px] font-medium">
            <Icon size={14} className="text-text-2" />
            {label}
          </span>
        </button>
      ))}
    </div>
  );
}

export function RowHeightRow() {
  const rowHeight = useRowHeight();
  return (
    <Row
      label="Row height"
      description="Compact rows leave out the line of preview, so more emails fit. A wide list shows it after the subject."
      htmlFor="row-height"
    >
      <select
        id="row-height"
        value={rowHeight}
        onChange={(e) => saveRowHeight(e.target.value as RowHeight)}
        className="select select-sm h-8 w-40 rounded-lg border-hairline text-[13px]"
      >
        <option value="comfortable">Comfortable</option>
        <option value="compact">Compact</option>
      </select>
    </Row>
  );
}

function AppearancePage({
  theme,
  onTheme,
  minimize,
  onMinimize,
  popOut,
  onPopOut,
}: {
  theme: ThemePref;
  onTheme: (theme: ThemePref) => void;
  minimize: boolean;
  onMinimize: (on: boolean) => void;
  popOut: boolean;
  onPopOut: (on: boolean) => void;
}) {
  const { prefs, change } = usePrefs();
  const remoteImages = useLoadRemoteImages();
  return (
    <>
      <section data-setting="Theme" className="mb-7">
        <h3 className="mb-2 px-1 text-[13px] font-semibold text-text-2">Theme</h3>
        <ThemeChoice theme={theme} onTheme={onTheme} />
      </section>

      {theme === "terminal" && <TerminalColors />}

      <Group title="Email list">
        <RowHeightRow />
      </Group>

      <Group title="Conversations">
        <Row
          label="Minimize old emails"
          description="Emails before the first new one in a conversation show as one line each. Click one to read it."
          htmlFor="minimize-old"
          hint={HINTS.appearance.minimize}
        >
          <Switch id="minimize-old" on={minimize} onToggle={() => onMinimize(!minimize)} />
        </Row>
        <Row
          label="Always open conversations in a new window"
          description="In the one-column layout, opening a conversation opens a window of its own. Ctrl+Alt+N does it for one."
          htmlFor="pop-out"
          hint={HINTS.appearance.popOut}
        >
          <Switch id="pop-out" on={popOut} onToggle={() => onPopOut(!popOut)} />
        </Row>
        <Row
          label="Load remote images"
          description="Senders may use remote images to track if you've opened their email. Tracking pixels stay blocked either way."
          htmlFor="remote-images"
          hint={HINTS.appearance.remoteImages}
        >
          <Switch id="remote-images" on={remoteImages} onToggle={() => saveLoadRemoteImages(!remoteImages)} />
        </Row>
        {prefs && (
          <Row
            label="Auto-download attachments"
            description="An email's files download as you open it, so they open at once. Off, they download when you open or save one."
            htmlFor="auto-download"
            hint={HINTS.appearance.autoDownload}
          >
            <Switch
              id="auto-download"
              on={prefs.autoDownloadAttachments}
              onToggle={() => void change({ autoDownloadAttachments: !prefs.autoDownloadAttachments })}
            />
          </Row>
        )}
      </Group>
    </>
  );
}

/** The cards whose name doesn't say which emails they hold. */
const CARD_HINTS: Partial<Record<CardKey, HintText>> = {
  priority: HINTS.inbox.priorityCard,
  pinned: HINTS.inbox.pinnedCard,
  people: HINTS.inbox.peopleCard,
  responses: HINTS.inbox.responsesCard,
  seen: HINTS.inbox.seenCard,
};

const CHECK_MAIL_CHOICES = [
  { seconds: 10, label: "Every 10 seconds" },
  { seconds: 30, label: "Every 30 seconds" },
  { seconds: 60, label: "Every minute" },
  { seconds: 120, label: "Every 2 minutes" },
  { seconds: 300, label: "Every 5 minutes" },
];

/** How often new mail is checked for, and the Inbox's cards: which show, and how many emails each shows. */
function InboxPage({ cards, onCards }: { cards: CardPrefs; onCards: (cards: CardPrefs) => void }) {
  // Priority's size is Settings → Priority's; People always shows.
  const sized = (key: CardKey) => key !== "priority";
  const { prefs, status, change } = usePrefs();
  return (
    <>
      {prefs && (
        <Group title="New mail">
          <Row
            label="Check for new mail"
            description="How often Microsoft 365 inboxes are checked. Gmail and IMAP inboxes get new mail as it arrives, and use this only when that connection drops."
            htmlFor="check-mail"
            hint={HINTS.inbox.checkMail}
          >
            <select
              id="check-mail"
              value={prefs.checkMailSeconds}
              onChange={(e) => void change({ checkMailSeconds: Number(e.target.value) })}
              className="select select-sm h-8 w-44 rounded-lg border-hairline text-[13px]"
            >
              {CHECK_MAIL_CHOICES.map((c) => (
                <option key={c.seconds} value={c.seconds}>
                  {c.label}
                </option>
              ))}
            </select>
          </Row>
        </Group>
      )}
      <StatusLine status={status} />

      <Group title="Unread cards" note="A card that's off gives its emails to People." hint={HINTS.inbox.cards}>
        {CARD_ORDER.map((key) => {
          const on = !cards.hidden.includes(key);
          return (
            <Row key={key} label={CARDS[key].label} htmlFor={`card-${key}`} hint={CARD_HINTS[key]}>
              <div className="flex items-center gap-2">
                {sized(key) && (
                  <select
                    aria-label={`Emails the ${CARDS[key].label} card shows`}
                    value={cards.rows[key] ?? CARD_LIMIT}
                    disabled={!on}
                    onChange={(e) => onCards({ ...cards, rows: { ...cards.rows, [key]: Number(e.target.value) } })}
                    className="select select-sm h-8 w-32 rounded-lg border-hairline text-[13px]"
                  >
                    {[3, 5, 10].map((n) => (
                      <option key={n} value={n}>
                        {n} emails
                      </option>
                    ))}
                  </select>
                )}
                {key !== "people" && (
                  <Switch
                    id={`card-${key}`}
                    on={on}
                    onToggle={() =>
                      onCards({
                        ...cards,
                        hidden: on ? [...cards.hidden, key] : cards.hidden.filter((k) => k !== key),
                      })
                    }
                  />
                )}
              </div>
            </Row>
          );
        })}
      </Group>

      <Group title="Starred folders">
        <Row
          label="Show starred folders' unread mail as cards"
          description="Each folder starred in the sidebar gets a card in the Inbox with its unread emails. Off, that mail stays in its folder."
          htmlFor="folder-cards"
          hint={HINTS.inbox.folderCards}
        >
          <Switch id="folder-cards" on={cards.folders} onToggle={() => onCards({ ...cards, folders: !cards.folders })} />
        </Row>
      </Group>
    </>
  );
}

/** A tiny sketch of the window: dark sidebar, list, reader. */
const EMAIL_STYLES: { key: EmailStyle; label: string }[] = [
  { key: "original", label: "As sent" },
  { key: "font", label: "Terminal font" },
  { key: "colors", label: "Font and colors" },
];

/** Settings → Appearance with the Terminal theme: its colors, and how emails show in it. */
function TerminalColors() {
  const prefs = useTerminalPrefs();
  const set = (change: Partial<TerminalPrefs>) => saveTerminal({ ...prefs, ...change });
  const swatches = (
    label: string,
    list: { label: string; hex: string }[],
    value: string,
    pick: (hex: string) => void,
  ) => (
    <div role="radiogroup" aria-label={label} className="flex flex-wrap items-center gap-1.5">
      {list.map(({ label: name, hex }) => (
        <button
          key={hex}
          role="radio"
          aria-checked={value.toLowerCase() === hex}
          aria-label={name}
          data-tip={name}
          onClick={() => pick(hex)}
          className={`size-6 rounded-full border ${
            value.toLowerCase() === hex ? "border-base-content ring-1 ring-base-content" : "border-hairline"
          }`}
          style={{ background: hex }}
        />
      ))}
      <label data-tip="Custom" className="relative grid size-6 cursor-pointer place-items-center border border-dashed border-splitter text-[11px] text-text-2">
        +
        <input
          type="color"
          aria-label={`Custom ${label.toLowerCase()}`}
          value={value}
          onChange={(e) => pick(e.target.value)}
          className="absolute inset-0 cursor-pointer opacity-0"
        />
      </label>
    </div>
  );
  return (
    <Group
      title="Terminal colors"
      note={
        <>
          Emails show differently only here: what's sent and kept stays as it was.{" "}
          <button className="text-primary hover:underline" onClick={() => saveTerminal(DEFAULT_TERMINAL)}>
            Reset to defaults
          </button>
        </>
      }
    >
      <Row label="Color" description="Prompts, buttons, highlights and borders.">
        {swatches("Color", ACCENTS, prefs.accent, (accent) => set({ accent }))}
      </Row>
      <Row label="Background">{swatches("Background", BACKGROUNDS, prefs.background, (background) => set({ background }))}</Row>
      <Row label="One-color text" description="All text in the color too, like an old monochrome screen." htmlFor="term-mono">
        <Switch id="term-mono" on={prefs.mono} onToggle={() => set({ mono: !prefs.mono })} />
      </Row>
      <Row
        label="Emails"
        description="Terminal font keeps each email's colors and layout. Font and colors also turns every email into terminal text, which can hide text set on a colored background."
      >
        <select
          aria-label="How emails show"
          value={prefs.email}
          onChange={(e) => set({ email: e.target.value as EmailStyle })}
          className="select select-sm h-8 w-44 rounded-lg border-hairline text-[13px]"
        >
          {EMAIL_STYLES.map(({ key, label }) => (
            <option key={key} value={key}>
              {label}
            </option>
          ))}
        </select>
      </Row>
    </Group>
  );
}

function ThemePreview({ kind }: { kind: ThemePref }) {
  const pane = (dark: boolean) => (
    <div className={`flex h-full ${dark ? "bg-[#1f2124]" : "bg-white"}`}>
      <div className="w-3 bg-[#282a2e]" />
      <div className={`w-2/5 space-y-1 border-r p-1.5 ${dark ? "border-white/10" : "border-black/5"}`}>
        {[0, 1, 2].map((i) => (
          <div key={i} className={`h-1.5 rounded-sm ${dark ? "bg-white/15" : "bg-black/10"}`} />
        ))}
      </div>
      <div className="flex-1 p-1.5">
        <div className={`h-6 rounded ${dark ? "bg-[#282a2e]" : "bg-[#f5f6f8]"}`} />
      </div>
    </div>
  );
  if (kind === "terminal") return <TerminalPreview />;
  return (
    <div className="h-[72px] overflow-hidden rounded-lg border border-hairline">
      {kind === "system" ? (
        <div className="grid h-full grid-cols-2">
          {pane(false)}
          {pane(true)}
        </div>
      ) : (
        pane(kind === "dark")
      )}
    </div>
  );
}

// ---- AI ----

// ---- Signatures ----

/**
 * Spark's signature settings: what each address starts new mail with, and
 * every signature, which opens in an editor.
 */
function SignaturesPage() {
  const [view, setView] = useState<SignaturesView | null>(null);
  const [editing, setEditing] = useState<{ id: number | null; html: string } | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const accounts = useAccounts();

  function load() {
    listSignatures().then(setView, (error) => setStatus({ kind: "error", text: String(error) }));
  }
  useEffect(load, []);

  if (editing) {
    return (
      <SignatureEditor
        id={editing.id}
        html={editing.html}
        onDone={() => {
          setEditing(null);
          load();
        }}
      />
    );
  }
  if (!view) return <StatusLine status={status} />;

  async function changeDefault(mailbox: string, signature: DefaultSignature) {
    if (!view) return;
    const before = view;
    setView({ ...view, defaults: view.defaults.map((d) => (d.mailbox === mailbox ? { ...d, signature } : d)) });
    try {
      await setDefaultSignature(mailbox, signature);
      setStatus({ kind: "idle" });
    } catch (error) {
      setView(before);
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return (
    <>
      <div className="mb-6 flex items-center gap-4">
        <p className="flex-1 text-xs leading-[18px] text-text-2">
          Your signature goes below what you write, above the email you're replying to. You can change, edit or hide it
          in each email.
        </p>
        <button
          data-setting="Create signature"
          className="btn btn-primary btn-sm gap-1.5"
          onClick={() => setEditing({ id: null, html: "" })}
        >
          <Plus size={14} />
          Create signature
        </button>
      </div>
      <Group
        title="Default signatures"
        note="Most recent is the signature last sent from that address."
        hint={HINTS.signatures.defaults}
      >
        {view.defaults.map((d) => (
          <Row
            key={d.mailbox}
            label={d.mailbox}
            description={accounts.find((a) => a.email.toLowerCase() === d.mailbox.toLowerCase())?.label}
          >
            <DefaultSignaturePicker
              mailbox={d.mailbox}
              value={d.signature}
              signatures={view.signatures}
              onChange={(next) => void changeDefault(d.mailbox, next)}
            />
          </Row>
        ))}
      </Group>
      {view.signatures.length > 0 && (
        <Group title="All signatures">
          {view.signatures.map((s, i) => {
            const more = s.text.split("\n").filter((line) => line.trim()).slice(1);
            return (
              <button
                key={s.id}
                aria-label={`Signature ${i + 1}: ${signatureLabel(s)}`}
                onClick={() => setEditing({ id: s.id, html: s.html })}
                className="flex min-h-[52px] w-full items-center gap-3 px-4 py-2.5 text-left first:rounded-t-2xl last:rounded-b-2xl hover:bg-base-content/5"
              >
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[13px] font-medium leading-5">{signatureLabel(s)}</span>
                  {more.length > 0 && (
                    <span className="block truncate text-xs leading-[18px] text-text-2">{more.join(" · ")}</span>
                  )}
                </span>
                <ChevronRight size={16} className="shrink-0 text-text-3" />
              </button>
            );
          })}
        </Group>
      )}
      <StatusLine status={status} />
    </>
  );
}

function defaultLabel(value: DefaultSignature, signatures: Signature[]) {
  if (value.type === "none") return "No signature";
  const chosen = value.type === "custom" ? signatures.find((s) => s.id === value.id) : undefined;
  return chosen ? signatureLabel(chosen) : "Most recent";
}

function DefaultSignaturePicker({
  mailbox,
  value,
  signatures,
  onChange,
}: {
  mailbox: string;
  value: DefaultSignature;
  signatures: Signature[];
  onChange: (value: DefaultSignature) => void;
}) {
  return (
    <Dropdown
      align="end"
      width="w-60"
      trigger={({ toggle, open }) => (
        <button
          className={`flex h-8 max-w-48 items-center gap-1.5 rounded-lg border border-hairline px-2.5 text-[13px] hover:bg-base-content/5 ${
            open ? "bg-base-content/5" : ""
          }`}
          aria-label={`Default signature for ${mailbox}`}
          aria-haspopup="menu"
          aria-expanded={open}
          onClick={toggle}
        >
          <span className="truncate">{defaultLabel(value, signatures)}</span>
          <ChevronsUpDown size={12} className="shrink-0 text-text-2" />
        </button>
      )}
    >
      <MenuItem label="Most recent" checked={value.type === "mostRecent"} onSelect={() => onChange({ type: "mostRecent" })} />
      <MenuItem label="No signature" checked={value.type === "none"} onSelect={() => onChange({ type: "none" })} />
      {signatures.length > 0 && <li role="separator" className="my-0.5 h-px bg-hairline" />}
      {signatures.map((s) => (
        <MenuItem
          key={s.id}
          label={signatureLabel(s)}
          checked={value.type === "custom" && value.id === s.id}
          onSelect={() => onChange({ type: "custom", id: s.id })}
        />
      ))}
    </Dropdown>
  );
}

/** What a typed link means: a web address, or an email address to write to. */
function linkUrl(typed: string) {
  const url = typed.trim();
  if (!url) return null;
  if (/^(https?:|mailto:|tel:)/i.test(url)) return url;
  if (/^[^\s@/]+@[^\s@/]+\.[^\s@/]+$/.test(url)) return `mailto:${url}`;
  return `https://${url}`;
}

/** Creating or editing a signature: rich text, or its HTML. */
function SignatureEditor({ id, html: initial, onDone }: { id: number | null; html: string; onDone: () => void }) {
  const [html, setHtml] = useState(initial);
  const [source, setSource] = useState(false);
  const [link, setLink] = useState<string | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const frame = useRef<SignatureFrameHandle>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const busy = status.kind === "busy";

  async function save() {
    setStatus({ kind: "busy", what: "Saving…" });
    try {
      await saveSignature(id, html);
      onDone();
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  async function remove() {
    if (id === null) return onDone();
    try {
      await deleteSignature(id);
      onDone();
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  async function addImage(file: File) {
    try {
      const { resized } = await frame.current!.insertImage(file);
      setStatus(resized ? { kind: "ok", text: "The image was made smaller to fit in a signature." } : { kind: "idle" });
    } catch (error) {
      setStatus({ kind: "error", text: error instanceof Error ? error.message : String(error) });
    }
  }

  function addLink(e: FormEvent) {
    e.preventDefault();
    const url = linkUrl(link ?? "");
    if (url) frame.current?.link(url);
    setLink(null);
  }

  const tool = (label: string, keys: string | undefined, onClick: () => void, icon: ReactNode) => (
    <button
      className="btn btn-ghost btn-xs btn-square h-7 w-7 text-text-2 hover:text-base-content"
      {...tipAttrs(keys ? { label, keys } : label)}
      aria-label={label}
      // Keeps the selection in the editor.
      onMouseDown={(e) => e.preventDefault()}
      onClick={onClick}
    >
      {icon}
    </button>
  );

  return (
    <>
      <button className="btn btn-ghost btn-sm -ml-2 mb-2 gap-1 text-text-2" onClick={onDone}>
        <ArrowLeft size={14} />
        Signatures
      </button>
      <h3 className="mb-3 px-1 text-[15px] font-semibold">{id === null ? "Create signature" : "Edit signature"}</h3>
      <div className="overflow-hidden rounded-2xl border border-hairline">
        <div role="toolbar" aria-label="Formatting" className="flex h-10 items-center gap-0.5 border-b border-hairline px-2">
          {!source && (
            <>
              {tool("Bold", "Ctrl+B", () => frame.current?.exec("bold"), <Bold size={15} />)}
              {tool("Italic", "Ctrl+I", () => frame.current?.exec("italic"), <Italic size={15} />)}
              {tool("Underline", "Ctrl+U", () => frame.current?.exec("underline"), <Underline size={15} />)}
              {tool("Add link", undefined, () => setLink(""), <Link size={15} />)}
              {tool("Add image", undefined, () => fileRef.current?.click(), <ImagePlus size={15} />)}
              {tool("Reset fonts", undefined, () => frame.current?.resetFonts(), <RemoveFormatting size={15} />)}
            </>
          )}
          <button
            className={`btn btn-ghost btn-xs ml-auto h-7 gap-1 px-2 font-medium ${source ? "bg-primary/10 text-primary" : "text-text-2"}`}
            aria-pressed={source}
            data-tip="Edit the HTML"
            onClick={() => {
              setLink(null);
              setSource((on) => !on);
            }}
          >
            <Code size={14} />
            HTML
          </button>
        </div>
        {link !== null && !source && (
          <form onSubmit={addLink} className="flex items-center gap-2 border-b border-hairline px-3 py-2">
            <input
              autoFocus
              aria-label="Link address"
              className={`${INPUT} flex-1`}
              placeholder="https://example.com or name@example.com"
              value={link}
              onChange={(e) => setLink(e.target.value)}
              onKeyDown={(e) => {
                if (e.key !== "Escape") return;
                e.preventDefault();
                e.stopPropagation();
                setLink(null);
              }}
            />
            <button type="submit" className="btn btn-primary btn-sm" disabled={!link.trim()}>
              Add link
            </button>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setLink(null)}>
              Cancel
            </button>
          </form>
        )}
        <div className="p-3">
          {source ? (
            <textarea
              aria-label="Signature HTML"
              spellCheck={false}
              className="block h-56 w-full resize-y rounded-lg bg-base-200 p-2 font-mono text-xs leading-5 outline-none"
              value={html}
              onChange={(e) => setHtml(e.target.value)}
            />
          ) : (
            <SignatureFrame
              ref={frame}
              html={html}
              onInput={setHtml}
              placeholder="Enter a text for signature…"
              minHeight={140}
              onError={(text) => setStatus({ kind: "error", text })}
            />
          )}
        </div>
      </div>
      <input
        ref={fileRef}
        type="file"
        accept="image/png,image/jpeg,image/gif,image/webp"
        hidden
        onChange={(e) => {
          const file = e.target.files?.[0];
          e.target.value = "";
          if (file) void addImage(file);
        }}
      />
      <div className="mt-4 flex flex-wrap items-center gap-2">
        <StatusLine status={status} />
        <div className="ml-auto flex gap-2">
          {id !== null && (
            <button className="btn btn-ghost btn-sm gap-1.5 text-error" disabled={busy} onClick={() => void remove()}>
              <Trash2 size={14} />
              Delete
            </button>
          )}
          <button className="btn btn-ghost btn-sm" onClick={onDone}>
            Cancel
          </button>
          <button className="btn btn-primary btn-sm px-5" disabled={busy || !html.trim()} onClick={() => void save()}>
            Save
          </button>
        </div>
      </div>
    </>
  );
}

export type Status =
  | { kind: "idle" }
  | { kind: "busy"; what: string }
  | { kind: "ok"; text: string }
  | { kind: "error"; text: string };

function AiPage() {
  const [saved, setSaved] = useState<AiSettings | null | undefined>(undefined);
  const [preset, setPreset] = useState<Preset>("anthropic");
  const [form, setForm] = useState<ProviderConfig>(presetDefaults("anthropic"));
  const [keyDraft, setKeyDraft] = useState("");
  const [replacingKey, setReplacingKey] = useState(false);
  /** What the provider listed; `null` until it has answered. */
  const [models, setModels] = useState<string[] | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  /** Each provider's last form this session, so switching back restores it. */
  const remembered = useRef<Partial<Record<Preset, ProviderConfig>>>({});
  const savedNow = useRef(saved);
  savedNow.current = saved;

  useEffect(() => {
    const load = (first: boolean) =>
      void getAiSettings().then(
        (view) => {
          // Saved meanwhile in another window: this page shows that, so its next save starts
          // from it rather than putting its old copy back. Another setting changing leaves
          // its fields as they are.
          if (!first && JSON.stringify(view) === JSON.stringify(savedNow.current)) return;
          if (!first && view?.preset !== savedNow.current?.preset) setModels(null);
          setSaved(view);
          if (view) {
            setPreset(view.preset);
            setForm(view.config);
            remembered.current[view.preset] = view.config;
          }
        },
        (error) => {
          if (!first) return;
          setSaved(null);
          setStatus({ kind: "error", text: String(error) });
        },
      );
    load(true);
    return onSettingsChanged(() => load(false));
  }, []);

  const hasKey = saved?.preset === preset && saved.hasKey;
  const keyOptional = preset === "custom";
  const showKeyInput = !hasKey || replacingKey;

  async function save(next: { preset?: Preset; config?: ProviderConfig; apiKey?: string }) {
    const p = next.preset ?? preset;
    const config = next.config ?? form;
    try {
      const view = await saveAiSettings(p, config, next.apiKey);
      setSaved(view);
      setForm(view.config);
      remembered.current[p] = view.config;
      setStatus((s) => (s.kind === "error" ? { kind: "idle" } : s));
      return view;
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
      return null;
    }
  }

  function choosePreset(p: Preset) {
    if (p === preset) return;
    remembered.current[preset] = form;
    const config = remembered.current[p] ?? presetDefaults(p);
    setPreset(p);
    setForm(config);
    setModels(null);
    setKeyDraft("");
    setReplacingKey(false);
    setStatus({ kind: "idle" });
    void save({ preset: p, config });
  }

  /** Fields save when they lose focus, if they changed. */
  function commit(patch: Partial<ProviderConfig>) {
    const config = { ...form, ...patch };
    if (saved && saved.preset === preset && JSON.stringify(saved.config) === JSON.stringify(config)) return;
    void save({ config });
  }

  async function saveKey(key: string) {
    const view = await save({ apiKey: key });
    if (view) {
      setKeyDraft("");
      setReplacingKey(false);
    }
  }

  async function test() {
    // Save first, so a just-edited field can't race its own blur save.
    const typedKey = keyDraft.trim() ? keyDraft : undefined;
    if (!(await save({ apiKey: typedKey }))) return;
    if (typedKey) {
      setKeyDraft("");
      setReplacingKey(false);
    }
    setStatus({ kind: "busy", what: "Connecting…" });
    try {
      const ids = await testAiConnection();
      setModels(ids);
      setStatus({
        kind: "ok",
        text: `Connected to ${host(form.baseUrl)}. ${ids.length} ${ids.length === 1 ? "model" : "models"} available.`,
      });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  async function loadModels() {
    setStatus({ kind: "busy", what: "Loading models…" });
    try {
      const ids = await listAiModels();
      setModels(ids);
      setStatus({ kind: "ok", text: `${ids.length} ${ids.length === 1 ? "model" : "models"} available.` });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  if (saved === undefined) {
    return <LoaderCircle size={18} className="animate-spin text-text-2" />;
  }

  // The provider's own list once it has answered; the models we know until then.
  const suggestions = models ?? KNOWN_MODELS[preset];

  return (
    <>
      <p className="mb-6 text-[13px] leading-5 text-text-2">
        AI features such as +AI Summary run on your own provider and API key. Nothing goes through spark-rs's
        servers, because there aren't any.
      </p>

      <section data-setting="Provider" className="mb-7">
        <GroupTitle title="Provider" hint={HINTS.ai.provider} />
        <div role="radiogroup" aria-label="Provider" className="grid grid-cols-3 gap-3">
          {PRESETS.map((p) => (
            <button
              key={p.key}
              role="radio"
              aria-checked={preset === p.key}
              onClick={() => choosePreset(p.key)}
              className={`rounded-2xl border px-3.5 py-3 text-left ${
                preset === p.key ? "border-primary bg-primary/5 ring-1 ring-primary" : "border-hairline hover:border-splitter"
              }`}
            >
              <span className="block text-[13px] font-semibold leading-5">{p.label}</span>
              <span className="block text-xs leading-4 text-text-2">{p.detail}</span>
            </button>
          ))}
        </div>
      </section>

      <Group
        title="Connection"
        note={
          preset === "custom"
            ? "Works with any server that speaks the OpenAI Chat Completions API: OpenRouter, Ollama (http://localhost:11434/v1), LM Studio (http://localhost:1234/v1), vLLM."
            : preset === "anthropic"
              ? "On Anthropic's API, a request the model declines is retried once on Anthropic's recommended fallback model."
              : undefined
        }
      >
        <Row
          label="API key"
          htmlFor="ai-key"
          hint={HINTS.ai.apiKey}
          description={
            hasKey && !replacingKey
              ? `Saved in ${KEY_STORE}.`
              : `${keyOptional ? "Optional for local servers. " : ""}Stored in ${KEY_STORE}, never in a settings file.`
          }
        >
          {showKeyInput ? (
            <form
              className="flex items-center gap-1.5"
              onSubmit={(e) => {
                e.preventDefault();
                if (keyDraft.trim()) void saveKey(keyDraft);
              }}
            >
              <input
                id="ai-key"
                type="password"
                autoComplete="off"
                spellCheck={false}
                placeholder={preset === "anthropic" ? "sk-ant-…" : preset === "openai" ? "sk-…" : "Optional"}
                value={keyDraft}
                onChange={(e) => setKeyDraft(e.target.value)}
                className={`${INPUT} w-48`}
              />
              <button type="submit" className="btn btn-sm h-8 rounded-lg" disabled={!keyDraft.trim()}>
                Save
              </button>
              {replacingKey && (
                <button
                  type="button"
                  className="btn btn-ghost btn-sm h-8 rounded-lg"
                  onClick={() => {
                    setReplacingKey(false);
                    setKeyDraft("");
                  }}
                >
                  Cancel
                </button>
              )}
            </form>
          ) : (
            <div className="flex items-center gap-1.5">
              <span className="flex h-8 items-center gap-1.5 rounded-lg bg-base-200 px-3 text-[13px] text-text-2">
                <KeyRound size={14} /> ••••••••••••
              </span>
              <button className="btn btn-sm h-8 rounded-lg" onClick={() => setReplacingKey(true)}>
                Replace
              </button>
              <button
                className="btn btn-ghost btn-sm h-8 rounded-lg text-error"
                onClick={() => void saveKey("")}
              >
                Remove
              </button>
            </div>
          )}
        </Row>
        <Row
          label="Base URL"
          htmlFor="ai-url"
          hint={HINTS.ai.baseUrl}
          description={preset === "custom" ? "Usually ends in /v1." : "Change only for a proxy or gateway."}
        >
          <input
            id="ai-url"
            spellCheck={false}
            placeholder={preset === "custom" ? "http://localhost:11434/v1" : presetDefaults(preset).baseUrl}
            value={form.baseUrl}
            onChange={(e) => setForm({ ...form, baseUrl: e.target.value })}
            onBlur={() => commit({})}
            onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
            className={INPUT}
          />
        </Row>
        <Row
          label="Model"
          htmlFor="ai-model"
          description={preset === "anthropic" ? "Claude Opus 5.5 by default." : undefined}
          hint={HINTS.ai.model}
        >
          <div className="flex items-center gap-1.5">
            <ModelPicker
              id="ai-model"
              value={form.model}
              options={suggestions}
              loading={status.kind === "busy"}
              placeholder={preset === "custom" ? "e.g. llama3.3" : "e.g. gpt-5.5"}
              onChange={(model) => setForm({ ...form, model })}
              onPick={(model) => {
                setForm({ ...form, model });
                commit({ model });
              }}
              onCommit={() => commit({})}
              onOpen={() => {
                if (models === null && (hasKey || keyOptional) && status.kind !== "busy") void loadModels();
              }}
            />
            <button
              className="btn btn-ghost btn-sm btn-square h-8 rounded-lg text-text-2"
              data-tip="Load the provider's models"
              aria-label="Load the provider's models"
              disabled={status.kind === "busy"}
              onClick={() => void loadModels()}
            >
              <RefreshCw size={15} />
            </button>
          </div>
        </Row>
        {preset === "anthropic" && (
          <Row
            label="Effort"
            htmlFor="ai-effort"
            description="How much the model thinks before answering. Higher is slower and costs more."
            hint={HINTS.ai.effort}
          >
            <select
              id="ai-effort"
              value={form.effort ?? "medium"}
              onChange={(e) => {
                const effort = e.target.value as Effort;
                setForm({ ...form, effort });
                commit({ effort });
              }}
              className="select select-sm h-8 w-40 rounded-lg border-hairline text-[13px]"
            >
              {EFFORTS.map((e) => (
                <option key={e.key} value={e.key}>
                  {e.label}
                </option>
              ))}
            </select>
          </Row>
        )}
      </Group>

      <div data-setting="Test connection" className="mb-8 flex flex-wrap items-center gap-3">
        <button className="btn btn-primary btn-sm h-8 rounded-lg px-4" disabled={status.kind === "busy"} onClick={() => void test()}>
          {status.kind === "busy" && <LoaderCircle size={14} className="animate-spin" />}
          Test connection
        </button>
        <Hint {...HINTS.ai.test} about="Test connection" />
        <StatusLine status={status} />
      </div>

      <Group title="Privacy">
        <p className="px-4 py-3 text-xs leading-[18px] text-text-2">
          When you use an AI feature, what it works on is sent to {presetLabel(preset)}
          {form.baseUrl ? ` (${host(form.baseUrl)})` : ""} and handled under that provider's terms: an email's sender,
          date, subject and text, in the composer your request, your draft and your name for the sign-off, and in the AI
          Assistant the files you attach and the attachments it opens to answer you. Nothing is sent in the background
          unless you turn on Inbox Automation, which sends new mail to label it and draft replies. Check your employer's
          policy before using AI on work mail.
        </p>
      </Group>
    </>
  );
}

export function StatusLine({ status }: { status: Status }) {
  if (status.kind === "idle") return null;
  if (status.kind === "busy") return <span className="text-xs text-text-2">{status.what}</span>;
  const ok = status.kind === "ok";
  const Icon = ok ? CircleCheck : CircleAlert;
  return (
    <span role="status" className={`flex min-w-0 flex-1 items-start gap-1.5 text-xs leading-[18px] ${ok ? "text-success" : "text-error"}`}>
      <Icon size={14} className="mt-0.5 shrink-0" />
      <span className="select-text">{status.text}</span>
    </span>
  );
}

function host(url: string) {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

function TerminalPreview() {
  const { accent, background, mono } = useTerminalPrefs();
  return (
    <div
      className="h-[72px] overflow-hidden rounded-lg border border-hairline p-1.5 font-mono text-[8px] leading-[10px]"
      style={{ background, color: accent }}
    >
      <div>$ spark inbox</div>
      <div style={{ color: mono ? accent : "#cccccc" }}>&gt; 3 new</div>
      <div style={{ opacity: 0.7 }}>&gt; 1 pinned</div>
      <div>
        ${" "}
        <span className="inline-block h-[8px] w-[5px] animate-pulse align-middle" style={{ background: accent }} />
      </div>
    </div>
  );
}
