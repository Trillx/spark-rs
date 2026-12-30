import { useEffect, useRef, useState, type FormEvent } from "react";
import { ChevronLeft, LoaderCircle } from "lucide-react";
import {
  addConnection,
  changeConnection,
  getConnection,
  listConnections,
  openExternal,
  readConnectionTools,
  removeConnection,
  signInToConnection,
} from "../api";
import type { ConnectionChange, ConnectionSummary, ConnectionTool, ConnectionView, ToolRule } from "../types";
import { HINTS } from "../lib/settingsHints";
import { ConfirmDialog, PromptDialog } from "./Dialog";
import { useServer } from "./ServerPage";
import { Group, INPUT, Row, StatusLine, TextLink, type Status } from "./Settings";

const BUTTON = "btn btn-sm h-8 rounded-lg";
const SELECT = "select select-sm h-8 rounded-lg border-hairline text-[13px]";
/** Tools of a kind that show before the user looks for one. */
const MANY = 12;
/** How often it's asked whether the user has signed in, in the browser. */
const LOOK_MS = 1_500;

const RULES: Record<ToolRule, string> = { allow: "Goes ahead", ask: "Asks me first", off: "Can't" };

function stateOf({ signedOut, problem, tools, on }: ConnectionSummary): string {
  if (signedOut) return "Sign in to use it";
  if (problem) return problem;
  const count = `${tools} ${tools === 1 ? "tool" : "tools"}`;
  return on === tools ? count : `${on} of ${count} on`;
}

/** Settings → Connections: the other apps the AI Assistant can use. They're the server's, so the phone has the same ones. */
export default function ConnectionsPage({ onOpenServer }: { onOpenServer: () => void }) {
  const [server] = useServer();
  const [open, setOpen] = useState<number | null>(null);
  if (!server) return null;
  const paired = server.address !== null && server.is !== "removed";
  if (paired && open !== null) return <Connection id={open} onBack={() => setOpen(null)} />;
  return (
    <>
      <p className="mb-6 text-[13px] leading-5 text-text-2">
        Let the AI Assistant look things up in your other apps, and change things there when you approve it. Get an
        email about a job, say, and ask it to find out more.
      </p>
      {paired ? (
        <Apps onOpen={setOpen} />
      ) : (
        <Group
          title="Your server"
          note="An app you connect is there on your phone and on every computer that's connected to your server."
        >
          <Row
            label="It needs your server"
            description="Your server holds the sign-ins to your apps, encrypted. Connect this computer to it first."
          >
            <button className={`${BUTTON} btn-primary`} onClick={onOpenServer}>
              Open Your server
            </button>
          </Row>
        </Group>
      )}
    </>
  );
}

function Apps({ onOpen }: { onOpen: (id: number) => void }) {
  /** Null while they load. */
  const [apps, setApps] = useState<ConnectionSummary[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  async function load() {
    try {
      setApps(await listConnections());
      setProblem(null);
    } catch (error) {
      setProblem(String(error));
    }
  }
  useReload(load);

  if (problem) return <CouldNotLoad problem={problem} onRetry={load} />;
  if (!apps) return <Loading />;
  return (
    <>
      {apps.length > 0 && (
        <Group title="Your apps">
          {apps.map((app) => (
            <Row
              key={app.id}
              label={app.name}
              description={<span className={app.signedOut || app.problem ? "text-error" : ""}>{stateOf(app)}</span>}
            >
              <button className={BUTTON} aria-label={`Open ${app.name}`} onClick={() => onOpen(app.id)}>
                Open
              </button>
            </Row>
          ))}
        </Group>
      )}
      <ConnectForm onAdded={() => void load()} onConnected={onOpen} />
    </>
  );
}

function ConnectForm({ onAdded, onConnected }: { onAdded: () => void; onConnected: (id: number) => void }) {
  const [url, setUrl] = useState("");
  const [key, setKey] = useState("");
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [signIn, setSignIn] = useState<SignIn | null>(null);

  async function connect(event: FormEvent) {
    event.preventDefault();
    if (!url.trim()) return setStatus({ kind: "error", text: "Enter the app's address." });
    setStatus({ kind: "busy", what: "Connecting…" });
    try {
      const { id, signIn: page } = await addConnection(url, key);
      setStatus({ kind: "idle" });
      setKey("");
      if (!page) return onConnected(id);
      onAdded();
      setSignIn({ id, page });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  if (signIn) {
    return (
      <Group title="Connect an app">
        <SigningIn
          signIn={signIn}
          onDone={() => onConnected(signIn.id)}
          onCancel={() => {
            setSignIn(null);
            setUrl("");
          }}
        />
      </Group>
    );
  }
  return (
    <form onSubmit={(event) => void connect(event)}>
      <fieldset disabled={status.kind === "busy"}>
        <Group
          title="Connect an app"
          note="Connect only apps you trust. What the assistant finds in them goes to your AI provider, like your emails, and it may send an app what it needs to look something up."
        >
          <Row
            label="The app's MCP address"
            htmlFor="connection-url"
            hint={HINTS.connections.address}
            description="Any app with an MCP server on the web works."
          >
            <input
              id="connection-url"
              autoComplete="off"
              spellCheck={false}
              placeholder="https://example.com/mcp"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              className={INPUT}
            />
          </Row>
          <Row label="API key, if it gave you one" htmlFor="connection-key" description="Without one you sign in on the app's own page.">
            <input
              id="connection-key"
              type="password"
              autoComplete="off"
              placeholder="Leave empty to sign in"
              value={key}
              onChange={(e) => setKey(e.target.value)}
              className={INPUT}
            />
          </Row>
        </Group>
      </fieldset>
      <div className="flex items-center gap-3">
        <button className={`${BUTTON} btn-primary`} disabled={status.kind === "busy"}>
          Connect
        </button>
        <StatusLine status={status} />
      </div>
    </form>
  );
}

/** A sign-in under way on the app's own `page`. */
interface SignIn {
  id: number;
  page: string;
}

/** Opens the app's page in the browser, and waits until the server says the user signed in there. */
function SigningIn({ signIn, onDone, onCancel }: { signIn: SignIn; onDone: () => void; onCancel: () => void }) {
  const { id, page } = signIn;
  const [problem, setProblem] = useState<string | null>(null);
  const done = useRef(onDone);
  done.current = onDone;

  const openPage = () => void openExternal(page).catch((error) => setProblem(String(error)));
  useEffect(() => {
    openPage();
    let timer: number;
    let live = true;
    const look = async () => {
      // One that fails is tried again: the sign-in goes on meanwhile.
      const app = await getConnection(id).catch(() => null);
      if (!live) return;
      if (app && !app.signedOut) done.current();
      else timer = window.setTimeout(look, LOOK_MS);
    };
    timer = window.setTimeout(look, LOOK_MS);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [id, page]);

  return (
    <Row
      label="Sign in in your browser"
      description={
        problem ? (
          <span className="text-error">{problem}</span>
        ) : (
          <span role="status">Waiting for you to sign in at {new URL(page).host}…</span>
        )
      }
    >
      <button className={BUTTON} onClick={openPage}>
        Open it again
      </button>
      <button className={`${BUTTON} btn-ghost text-text-2`} onClick={onCancel}>
        Cancel
      </button>
    </Row>
  );
}

/** One of them: what the assistant may do there, and its tools. */
function Connection({ id, onBack }: { id: number; onBack: () => void }) {
  const [app, setApp] = useState<ConnectionView | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [signIn, setSignIn] = useState<SignIn | null>(null);
  const [asking, setAsking] = useState<"name" | "key" | "remove" | null>(null);

  async function load() {
    try {
      setApp(await getConnection(id));
      setProblem(null);
    } catch (error) {
      setProblem(String(error));
    }
  }
  useReload(load);

  /** Changes something there. What's shown is what the server then has. */
  async function change(changes: ConnectionChange) {
    setApp(await changeConnection(id, changes));
    setStatus({ kind: "idle" });
  }
  const set = (changes: ConnectionChange) =>
    void change(changes).catch((error) => setStatus({ kind: "error", text: String(error) }));

  async function readAgain() {
    setStatus({ kind: "busy", what: "Asking the app…" });
    try {
      setApp(await readConnectionTools(id));
      setStatus({ kind: "ok", text: "Up to date." });
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
      void load();
    }
  }

  async function begin(key: string) {
    const { signIn: page } = await signInToConnection(id, key);
    if (page) setSignIn({ id, page });
    else await load();
  }

  const back = (
    <button className="btn btn-ghost btn-sm -ml-3 mb-3 h-8 gap-1 rounded-lg text-text-2" onClick={onBack}>
      <ChevronLeft size={16} />
      All connections
    </button>
  );
  if (!app) {
    return (
      <>
        {back}
        {problem ? <CouldNotLoad problem={problem} onRetry={load} /> : <Loading />}
      </>
    );
  }

  return (
    <>
      {back}
      <h3 className="text-base font-semibold">{app.name}</h3>
      <p className={`mb-6 text-[13px] leading-5 ${app.problem && !app.signedOut ? "text-error" : "text-text-2"}`}>
        {app.signedOut ? app.address : (app.problem ?? `Connected at ${app.address}. ${stateOf(app)}.`)}
      </p>
      {app.signedOut && (
        <Group>
          {signIn ? (
            <SigningIn
              signIn={signIn}
              onDone={() => {
                setSignIn(null);
                void load();
              }}
              onCancel={() => setSignIn(null)}
            />
          ) : (
            <Row
              label="Sign in"
              description={<span className="text-error">It wants you to sign in before the assistant can use it.</span>}
            >
              <button
                className={`${BUTTON} btn-primary`}
                onClick={() =>
                  app.pasted
                    ? setAsking("key")
                    : void begin("").catch((error) => setStatus({ kind: "error", text: String(error) }))
                }
              >
                {app.pasted ? "Paste a new key" : "Sign in"}
              </button>
            </Row>
          )}
        </Group>
      )}
      {(app.list.length > 0 || !app.signedOut) && (
        <Group title="What it may do">
          <Row label="To look something up, the assistant" htmlFor="connection-lookups" hint={HINTS.connections.lookups}>
            <select
              id="connection-lookups"
              value={app.lookups}
              onChange={(e) => set({ lookups: e.target.value as ToolRule })}
              className={`${SELECT} w-40`}
            >
              {(["allow", "ask", "off"] as const).map((rule) => (
                <option key={rule} value={rule}>
                  {RULES[rule]}
                </option>
              ))}
            </select>
          </Row>
          <Row label="To change something, it" htmlFor="connection-changes" hint={HINTS.connections.changes}>
            <select
              id="connection-changes"
              value={app.changes}
              onChange={(e) => set({ changes: e.target.value as ToolRule })}
              className={`${SELECT} w-40`}
            >
              {(["ask", "off"] as const).map((rule) => (
                <option key={rule} value={rule}>
                  {RULES[rule]}
                </option>
              ))}
            </select>
          </Row>
        </Group>
      )}
      <Group title="This connection">
        <Row label="Name" description="You can call it by this name when you ask the assistant.">
          <button className={BUTTON} onClick={() => setAsking("name")}>
            Rename
          </button>
        </Row>
        {!app.signedOut && (
          <Row label="Tools" description="They're read again by themselves a few times a day.">
            <button className={BUTTON} disabled={status.kind === "busy"} onClick={() => void readAgain()}>
              Check for new tools
            </button>
          </Row>
        )}
        <Row label="Disconnect" description="On all your devices. Nothing changes in the app itself.">
          <button className={BUTTON} onClick={() => setAsking("remove")}>
            Disconnect
          </button>
        </Row>
      </Group>
      {status.kind !== "idle" && (
        <div className="-mt-3 mb-6 flex px-1">
          <StatusLine status={status} />
        </div>
      )}
      {(app.list.length > 0 || !app.signedOut) && <Tools app={app} onRule={(name, rule) => set({ tool: { name, rule } })} />}

      {asking === "name" && (
        <PromptDialog
          title={`Rename ${app.name}`}
          initial={app.name}
          confirmLabel="Rename"
          onSubmit={(name) => change({ name })}
          onClose={() => setAsking(null)}
        />
      )}
      {asking === "key" && <KeyDialog onSubmit={begin} onClose={() => setAsking(null)} />}
      {asking === "remove" && (
        <ConfirmDialog
          title={`Disconnect ${app.name}?`}
          message="The assistant can't use it anymore, on any of your devices. Nothing changes in the app itself."
          confirmLabel="Disconnect"
          onConfirm={async () => {
            await removeConnection(id);
            onBack();
          }}
          onClose={() => setAsking(null)}
        />
      )}
    </>
  );
}

function KeyDialog({ onSubmit, onClose }: { onSubmit: (key: string) => Promise<void>; onClose: () => void }) {
  return (
    <PromptDialog
      title="Paste a new key"
      label="The app doesn't take the one it has anymore."
      secret
      confirmLabel="Use it"
      onSubmit={onSubmit}
      onClose={onClose}
    />
  );
}

function Tools({ app, onRule }: { app: ConnectionView; onRule: (name: string, rule: ToolRule | null) => void }) {
  const [query, setQuery] = useState("");
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = app.list.filter((tool) => {
    const text = `${tool.title} ${tool.name} ${tool.does}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
  return (
    <>
      {app.list.length > MANY && (
        <input
          type="search"
          aria-label="Find a tool"
          placeholder="Find a tool"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          className={`${INPUT} mb-5 w-full`}
        />
      )}
      <ToolGroup
        title="Looks things up"
        kind={app.lookups}
        tools={found.filter((t) => t.looks)}
        all={words.length > 0}
        onRule={onRule}
      />
      <ToolGroup
        title="Makes changes"
        kind={app.changes}
        tools={found.filter((t) => !t.looks)}
        all={words.length > 0}
        onRule={onRule}
      />
      {found.length === 0 && (
        <p className="px-1 text-[13px] text-text-2">{words.length > 0 ? "No tool fits that." : "It has no tools."}</p>
      )}
    </>
  );
}

function ToolGroup({
  title,
  kind,
  tools,
  all,
  onRule,
}: {
  title: string;
  /** What goes for those without a rule of their own. */
  kind: ToolRule;
  tools: ConnectionTool[];
  /** Shows them all, however many there are. */
  all: boolean;
  onRule: (name: string, rule: ToolRule | null) => void;
}) {
  const [more, setMore] = useState(false);
  if (tools.length === 0) return null;
  const shown = all || more ? tools : tools.slice(0, MANY);
  return (
    <section className="mb-7">
      <h3 className="mb-2 px-1 text-[13px] font-semibold text-text-2">{title}</h3>
      <ul className="divide-y divide-hairline rounded-2xl border border-hairline">
        {shown.map((tool) => (
          <li key={tool.name} className="flex min-h-[52px] items-center gap-4 px-4 py-2">
            <div className="min-w-0 flex-1">
              <div className="truncate text-[13px] font-medium leading-5">{tool.title}</div>
              <div className="line-clamp-2 text-xs leading-[18px] text-text-2">{tool.does}</div>
            </div>
            <select
              aria-label={`What the assistant may do with ${tool.title}`}
              value={tool.rule ?? "same"}
              onChange={(e) => onRule(tool.name, e.target.value === "same" ? null : (e.target.value as ToolRule))}
              className={`${SELECT} w-44 shrink-0 ${tool.rule === null ? "text-text-2" : ""}`}
            >
              <option value="same">As above: {RULES[kind].toLowerCase()}</option>
              {(["allow", "ask", "off"] as const).map((rule) => (
                <option key={rule} value={rule}>
                  {RULES[rule]}
                </option>
              ))}
            </select>
          </li>
        ))}
      </ul>
      {shown.length < tools.length && (
        <p className="mt-2 px-1 text-xs">
          <TextLink onClick={() => setMore(true)}>Show all {tools.length}</TextLink>
        </p>
      )}
    </section>
  );
}

function Loading() {
  return <LoaderCircle size={18} className="animate-spin text-text-2" />;
}

function CouldNotLoad({ problem, onRetry }: { problem: string; onRetry: () => Promise<void> }) {
  return (
    <div className="flex items-center gap-3">
      <button className={BUTTON} onClick={() => void onRetry()}>
        Try again
      </button>
      <StatusLine status={{ kind: "error", text: problem }} />
    </div>
  );
}

/** Runs `load` now and when the user comes back to the window: the phone may have changed something meanwhile. */
function useReload(load: () => Promise<void>) {
  const latest = useRef(load);
  latest.current = load;
  useEffect(() => {
    const now = () => void latest.current();
    now();
    window.addEventListener("focus", now);
    return () => window.removeEventListener("focus", now);
  }, []);
}
