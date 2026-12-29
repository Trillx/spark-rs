import { ArrowLeft, Check, LoaderCircle, Plus } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import icon from "../../src-tauri/icons/128x128.png";
import {
  KEY_STORE,
  PRESETS,
  getAiSettings,
  presetDefaults,
  presetLabel,
  saveAiSettings,
  testAiConnection,
  type AiSettings,
  type Preset,
} from "../ai";
import { openExternal } from "../api";
import { useAccounts } from "../lib/accounts";
import { CHOICES, previousStep, type SetupState, type SetupStep } from "../lib/firstRun";
import type { HomeSettings } from "../lib/homeScreen";
import { shortcutLabel, type ActionId } from "../lib/shortcuts";
import type { ThemePref } from "../lib/theme";
import type { GatekeeperMode } from "../types";
import ModelPicker from "./ModelPicker";
import {
  ACCESS,
  AccessPicker,
  AccountForm,
  AccountRow,
  AgentCommands,
  GatekeeperChoice,
  Group,
  INPUT,
  NotifyChoice,
  ProviderCards,
  Row,
  RowHeightRow,
  StatusLine,
  Switch,
  ThemeChoice,
  useAgents,
  useNow,
  usePrefs,
  type Provider,
  type Status,
} from "./Settings";
import { CaptionButtons, DragStrip } from "./WindowChrome";

interface Props {
  state: SetupState;
  onStep: (step: SetupStep) => void;
  onNext: () => void;
  /** From the welcome: leaves the setup for the demo mailbox. */
  onExplore: () => void;
  /** After an add, rename or remove; resolves once the accounts are loaded again. */
  onAccountsChanged: () => Promise<void>;
  theme: ThemePref;
  onTheme: (theme: ThemePref) => void;
  gatekeeper: GatekeeperMode;
  onGatekeeper: (mode: GatekeeperMode) => void;
  home: HomeSettings;
  onHome: (settings: HomeSettings) => void;
}

/**
 * The first-run setup: fills the window in place of the mail, one step at a time. Which step shows is
 * App's (lib/firstRun.ts). Its choices are Settings' own controls, so they apply as they're made and
 * leaving a step as it is skips it.
 */
export default function FirstRunSetup(props: Props) {
  const step = props.state.step;
  return (
    <main aria-label="First-run setup" className="relative flex min-w-0 flex-1 flex-col bg-base-200">
      <DragStrip />
      <CaptionButtons />
      <div className="flex min-h-0 flex-1 overflow-y-auto px-6 pb-6 pt-10">
        <div className="m-auto w-full max-w-[640px] rounded-2xl border border-hairline bg-base-100 px-8 py-7 shadow-popup">
          {step === "welcome" && <Welcome {...props} />}
          {step === "accounts" && <Accounts {...props} />}
          {step === "look" && (
            <Step {...props} title="Choose your look" text="It changes as you click, so try them.">
              <ThemeChoice theme={props.theme} onTheme={props.onTheme} />
              <div className="mt-5">
                <Group>
                  <RowHeightRow />
                </Group>
              </div>
            </Step>
          )}
          {step === "senders" && (
            <Step
              {...props}
              title="Who gets into your Inbox?"
              text="The first time someone writes to you, you can accept or block them. People you've written to and colleagues at your work domain get through without asking."
            >
              <GatekeeperChoice mode={props.gatekeeper} onMode={props.onGatekeeper} />
            </Step>
          )}
          {step === "alerts" && <Alerts {...props} />}
          {step === "ai" && <Ai {...props} />}
          {step === "agents" && <Agents {...props} />}
          {step === "done" && <Done {...props} />}
        </div>
      </div>
    </main>
  );
}

/** A step's title, which takes the focus as the step opens, so it's read out and Tab goes on from there. */
function Title({ children, focus = true }: { children: ReactNode; focus?: boolean }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (focus) ref.current?.focus();
  }, []);
  return (
    <h1 ref={ref} tabIndex={-1} className="text-[22px] font-semibold leading-8 outline-none!">
      {children}
    </h1>
  );
}

const PRIMARY = "btn btn-primary btn-sm h-9 min-w-24 rounded-lg px-5";

/** One of the choices: Back, where it is among them, and the way on. */
function Step({
  state,
  onStep,
  onNext,
  title,
  text,
  skip = false,
  children,
}: Pick<Props, "state" | "onStep" | "onNext"> & {
  title: string;
  text: string;
  /** Nothing was set up here, so going on is skipping it. */
  skip?: boolean;
  children: ReactNode;
}) {
  const step = state.step!;
  const at = CHOICES.indexOf(step as (typeof CHOICES)[number]);
  const back = previousStep(step);
  return (
    <>
      <Title>{title}</Title>
      <p className="mb-5 mt-1 text-[13px] leading-5 text-text-2">{text}</p>
      {children}
      <footer className="mt-6 flex items-center gap-2">
        {back && (
          <button className="btn btn-ghost btn-sm h-9 rounded-lg" onClick={() => onStep(back)}>
            <ArrowLeft size={15} /> Back
          </button>
        )}
        <span className="ml-1 text-xs text-text-2">
          {at + 1} of {CHOICES.length}
        </span>
        <span className="flex-1" />
        {at < CHOICES.length - 1 && (
          <button className="btn btn-ghost btn-sm h-9 rounded-lg text-text-2" onClick={() => onStep("done")}>
            Skip the rest
          </button>
        )}
        <button className={skip ? "btn btn-sm h-9 min-w-24 rounded-lg px-5" : PRIMARY} onClick={onNext}>
          {skip ? "Not now" : "Next"}
        </button>
      </footer>
    </>
  );
}

const PROVIDER_TITLES: Record<Provider, string> = {
  gmail: "Add your Gmail account",
  microsoft: "Add your Microsoft 365 account",
  imap: "Add your account",
};

/** The form for the account being added, closed once the new account shows. */
function Adding({
  provider,
  onAccountsChanged,
  onClose,
}: Pick<Props, "onAccountsChanged"> & { provider: Provider; onClose: () => void }) {
  return (
    <>
      {/* The form focuses its first field. */}
      <Title focus={false}>{PROVIDER_TITLES[provider]}</Title>
      <div className="-mb-5 mt-3">
        <AccountForm provider={provider} onAdded={() => void onAccountsChanged().then(onClose)} onCancel={onClose} />
      </div>
    </>
  );
}

function Welcome({ onAccountsChanged, onExplore }: Props) {
  const [adding, setAdding] = useState<Provider | null>(null);
  if (adding) return <Adding provider={adding} onAccountsChanged={onAccountsChanged} onClose={() => setAdding(null)} />;
  return (
    <>
      <img src={icon} alt="" width={64} height={64} className="mb-4" />
      <Title>Welcome to spark-rs</Title>
      <p className="mb-6 mt-1 text-[13px] leading-5 text-text-2">
        Add an email account to start. Your mail is kept on this computer, and your sign-in in {KEY_STORE}.
      </p>
      <ProviderCards onPick={setAdding} />
      <div className="mt-6 flex flex-wrap items-center gap-x-2 gap-y-1 border-t border-hairline pt-5 text-[13px] text-text-2">
        Just looking?
        <button className="font-medium text-primary hover:underline" onClick={onExplore}>
          Explore with sample mail
        </button>
      </div>
    </>
  );
}

function Accounts({ state, onNext, onAccountsChanged }: Props) {
  const accounts = useAccounts().filter((a) => !a.demo);
  const [adding, setAdding] = useState<Provider | "choose" | null>(null);
  const now = useNow(30_000);
  if (adding !== null && adding !== "choose") {
    return <Adding provider={adding} onAccountsChanged={onAccountsChanged} onClose={() => setAdding(null)} />;
  }
  return (
    <>
      <Title>{accounts.length === 1 ? "Your account is ready" : "Your accounts are ready"}</Title>
      <p className="mb-5 mt-1 text-[13px] leading-5 text-text-2">
        Mail comes in while you go on. You can add more accounts now, or any time in Settings.
      </p>
      <Group>
        {accounts.map((a) => (
          <AccountRow key={a.id} account={a} now={now} onChanged={() => void onAccountsChanged()} />
        ))}
      </Group>
      {adding === "choose" && <ProviderCards onPick={setAdding} />}
      <footer className="mt-6 flex items-center gap-2">
        {adding === null ? (
          <button className="btn btn-sm h-9 rounded-lg" onClick={() => setAdding("choose")}>
            <Plus size={15} /> Add another account
          </button>
        ) : (
          <button className="btn btn-ghost btn-sm h-9 rounded-lg" onClick={() => setAdding(null)}>
            Cancel
          </button>
        )}
        <button className={`${PRIMARY} ml-auto`} onClick={onNext}>
          {state.chosen ? "Open Inbox" : "Next"}
        </button>
      </footer>
    </>
  );
}

function Alerts({ home, onHome, ...props }: Props) {
  const { prefs, status, change } = usePrefs();
  return (
    <Step
      {...props}
      title="When should mail interrupt you?"
      text="Choose which new mail shows a notification. Smart leaves out newsletters and automatic mail."
    >
      {prefs && <NotifyChoice notify={prefs.notify} onNotify={(notify) => void change({ notify })} />}
      <StatusLine status={status} />
      <div className="mt-5">
        <Group>
          <Row
            label="Home Screen"
            description="Between visits to your Inbox, a calm screen shows what came while you were away."
            htmlFor="setup-home"
          >
            <Switch id="setup-home" on={home.enabled} onToggle={() => onHome({ ...home, enabled: !home.enabled })} />
          </Row>
        </Group>
      </div>
    </Step>
  );
}

/** Where each provider hands out keys. */
const KEY_PAGES: Partial<Record<Preset, { url: string; label: string }>> = {
  anthropic: { url: "https://console.anthropic.com/settings/keys", label: "console.anthropic.com" },
  openai: { url: "https://platform.openai.com/api-keys", label: "platform.openai.com" },
};

/** Whether +AI has all it needs to run. */
const aiReady = (s: AiSettings | null | undefined) =>
  !!s && (s.hasKey || s.preset === "custom") && s.config.baseUrl !== "" && s.config.model !== "";

function Ai(props: Props) {
  /** As stored; undefined until it's loaded. */
  const [saved, setSaved] = useState<AiSettings | null | undefined>(undefined);
  const [preset, setPreset] = useState<Preset>("anthropic");
  const [key, setKey] = useState("");
  const [url, setUrl] = useState("");
  const [model, setModel] = useState(presetDefaults("anthropic").model);
  /** What the provider listed; null until it has answered with this key. */
  const [models, setModels] = useState<string[] | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const busy = status.kind === "busy";

  useEffect(() => {
    void getAiSettings().then(
      (view) => {
        setSaved(view);
        if (!view) return;
        setPreset(view.preset);
        setModel(view.config.model);
        if (view.preset === "custom") setUrl(view.config.baseUrl);
      },
      (error) => {
        setSaved(null);
        setStatus({ kind: "error", text: String(error) });
      },
    );
  }, []);

  function choose(next: Preset) {
    if (next === preset) return;
    setPreset(next);
    setKey("");
    setModels(null);
    setModel(saved?.preset === next ? saved.config.model : presetDefaults(next).model);
    setStatus({ kind: "idle" });
  }

  const config = (model: string) => {
    const base = saved?.preset === preset ? saved.config : presetDefaults(preset);
    return { ...base, model, ...(preset === "custom" ? { baseUrl: url.trim() } : {}) };
  };

  async function connect() {
    setStatus({ kind: "busy", what: "Connecting…" });
    setModels(null);
    try {
      setSaved(await saveAiSettings(preset, config(model), key.trim() || undefined));
      setModels(await testAiConnection());
      setKey("");
      setStatus({ kind: "ok", text: `Connected to ${presetLabel(preset)}.` });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  async function saveModel(next: string) {
    if (next.trim() === saved?.config.model) return;
    try {
      setSaved(await saveAiSettings(preset, config(next)));
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  const current = saved?.preset === preset ? saved : null;
  const ready = aiReady(current);
  // A key that was just refused is stored, but it isn't set up.
  const works = ready && status.kind !== "error";
  const keyPage = KEY_PAGES[preset];
  return (
    <Step
      {...props}
      skip={!works}
      title="Use AI with your own key"
      text="AI can summarize email, help you write, and answer questions about your mail. It runs on your own account with a provider, who bills you for it."
    >
      <div role="radiogroup" aria-label="Provider" className="mb-5 grid grid-cols-3 gap-3">
        {PRESETS.map((p) => (
          <button
            key={p.key}
            role="radio"
            aria-checked={preset === p.key}
            disabled={busy}
            onClick={() => choose(p.key)}
            className={`rounded-2xl border px-3.5 py-3 text-left ${
              preset === p.key ? "border-primary bg-primary/5 ring-1 ring-primary" : "border-hairline hover:border-splitter"
            }`}
          >
            <span className="block text-[13px] font-semibold leading-5">{p.label}</span>
            <span className="block text-xs leading-4 text-text-2">{p.detail}</span>
          </button>
        ))}
      </div>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void connect();
        }}
      >
        <Group
          note={
            <>
              {keyPage && (
                <>
                  Get a key at{" "}
                  <button type="button" className="text-primary hover:underline" onClick={() => void openExternal(keyPage.url)}>
                    {keyPage.label}
                  </button>
                  .{" "}
                </>
              )}
              When you use AI, the email it works on is sent to {preset === "custom" ? "your server" : presetLabel(preset)}.
              Nothing is sent in the background unless you turn on Inbox Automation. Check your employer's policy before
              using AI on work mail.
            </>
          }
        >
          {preset === "custom" && (
            <Row label="Base URL" htmlFor="setup-ai-url" description="Any OpenAI-compatible server. Usually ends in /v1.">
              <input
                id="setup-ai-url"
                spellCheck={false}
                autoComplete="off"
                placeholder="http://localhost:11434/v1"
                value={url}
                readOnly={busy}
                onChange={(e) => setUrl(e.target.value)}
                className={INPUT}
              />
            </Row>
          )}
          <Row
            label="API key"
            htmlFor="setup-ai-key"
            description={
              current?.hasKey
                ? `Saved in ${KEY_STORE}. Type a new one to replace it.`
                : `${preset === "custom" ? "Optional for local servers. " : ""}Stored in ${KEY_STORE}.`
            }
          >
            <input
              id="setup-ai-key"
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder={current?.hasKey ? "••••••••••••" : preset === "anthropic" ? "sk-ant-…" : preset === "openai" ? "sk-…" : "Optional"}
              value={key}
              readOnly={busy}
              onChange={(e) => setKey(e.target.value)}
              className={INPUT}
            />
          </Row>
          {models && (
            <Row label="Model" htmlFor="setup-ai-model" description={ready ? undefined : "Choose one to finish."}>
              <ModelPicker
                id="setup-ai-model"
                className="w-64"
                value={model}
                options={models}
                loading={false}
                placeholder="Choose a model"
                onChange={setModel}
                onPick={(next) => {
                  setModel(next);
                  void saveModel(next);
                }}
                onCommit={() => void saveModel(model)}
                onOpen={() => {}}
              />
            </Row>
          )}
        </Group>
        <div className="flex items-center gap-3">
          <button
            type="submit"
            className={works ? "btn btn-sm h-9 rounded-lg px-4" : PRIMARY}
            disabled={busy || saved === undefined || (preset === "custom" ? !url.trim() : !key.trim() && !current?.hasKey)}
          >
            {busy && <LoaderCircle size={14} className="animate-spin" />}
            Connect
          </button>
          <StatusLine status={status} />
        </div>
      </form>
    </Step>
  );
}

function Agents(props: Props) {
  const { view, status, change } = useAgents();
  const allowed = view?.accounts.some((a) => a.access !== "none") ?? false;
  return (
    <Step
      {...props}
      skip={!allowed}
      title="Let AI agents work with your mail?"
      text="Agents on this computer, such as Claude Code and Codex, can read and sort your mail through spark-rs. They see nothing unless you allow it here."
    >
      {view && view.accounts.length > 0 && (
        <Group note="Emails can contain text written to trick an agent. Allow sending only if you trust the agents you use.">
          {view.accounts.map((a) => (
            <Row key={a.id} label={a.email} description={ACCESS.find((x) => x.key === a.access)?.detail}>
              <AccessPicker
                access={a.access}
                label={`What agents can do in ${a.email}`}
                onChange={(access) => void change(a.id, access)}
              />
            </Row>
          ))}
        </Group>
      )}
      {allowed && view?.cli && (
        <Group title="Connect an agent" note="Run the command in a terminal, then start a new session in that agent.">
          <AgentCommands cli={view.cli} />
        </Group>
      )}
      <StatusLine status={status} />
    </Step>
  );
}

const KEYS: { action: ActionId; label: string }[] = [
  { action: "command", label: "Find anything the app can do" },
  { action: "done", label: "Done: out of the Inbox, kept in the archive" },
  { action: "snooze", label: "Snooze until later" },
  { action: "shortcuts", label: "All the keyboard shortcuts" },
];

function Done({ onNext }: Props) {
  return (
    <>
      <span className="mb-4 grid size-14 place-items-center rounded-full bg-primary/10 text-primary">
        <Check size={28} />
      </span>
      <Title>You're all set</Title>
      <p className="mb-5 mt-1 text-[13px] leading-5 text-text-2">
        You can change all of this in Settings ({shortcutLabel("settings")}). A few keys worth knowing:
      </p>
      <dl className="divide-y divide-hairline rounded-2xl border border-hairline">
        {KEYS.map(({ action, label }) => (
          <div key={action} className="flex min-h-11 items-center gap-4 px-4">
            <dt className="flex-1 text-[13px]">{label}</dt>
            <dd>
              <kbd className="kbd kbd-sm font-sans text-xs">{shortcutLabel(action)}</kbd>
            </dd>
          </div>
        ))}
      </dl>
      <footer className="mt-6 flex">
        <button className={`${PRIMARY} ml-auto`} onClick={onNext}>
          Open Inbox
        </button>
      </footer>
    </>
  );
}
