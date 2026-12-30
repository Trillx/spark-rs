import { useEffect, useState, type FormEvent } from "react";
import { connectServer, disconnectServer, findServers, getServer, onServerChanged, openExternal, retryServer } from "../api";
import type { ServerView } from "../types";
import { formatAgo } from "../lib/format";
import { HINTS } from "../lib/settingsHints";
import { Group, INPUT, Row, StatusLine, TextLink, useNow, type Status } from "./Settings";

const HELP_URL = "https://git.cafe/michael/spark-rs#your-phone";

/** The user's server, as the connection to it stands. */
export function useServer() {
  const [server, setServer] = useState<ServerView | null>(null);
  useEffect(() => {
    const load = () => void getServer().then(setServer);
    load();
    // Again once it listens: it may have connected meanwhile.
    return onServerChanged(load, load);
  }, []);
  return [server, setServer] as const;
}

/** Settings → Your server: connects this computer to the user's own spark-server, which has their phone. */
export default function ServerPage() {
  const [server, setServer] = useServer();
  if (!server) return null;
  return (
    <>
      <p className="mb-6 text-[13px] leading-5 text-text-2">
        Your server is a computer of yours that's always on and puts your mail on your phone. Connect this computer to
        it, and what you do on one shows on the other. Your mail still comes straight from your mail provider, so
        spark-rs works here when the server is off.
      </p>
      {server.address !== null && server.is !== "removed" ? (
        <Connected server={server} onChange={setServer} />
      ) : (
        <Connect server={server} onChange={setServer} />
      )}
    </>
  );
}

function Connected({ server, onChange }: { server: ServerView; onChange: (server: ServerView) => void }) {
  const [asking, setAsking] = useState(false);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const now = useNow(30_000);
  const failing = server.is === "failing";

  async function disconnect() {
    setStatus({ kind: "busy", what: "Disconnecting…" });
    try {
      onChange(await disconnectServer());
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return (
    <>
      <Group
        title="Connection"
        hint={HINTS.server.shared}
        note="Snoozes, Set Aside, Priority, muted conversations, reminders, accepted and blocked senders, templates and signatures are the same on both. The apps in Connections are the server's, so both have them. Rules, labels, emails waiting to be sent and AI settings stay on each."
      >
        <Row
          label={server.address!}
          description={
            <span role="status">
              {server.is === "connected" && <span className="text-success">Connected</span>}
              {server.is === "connecting" && "Connecting…"}
              {failing && <span className="text-error">{server.problem}</span>}
              {failing && server.last !== null && ` Last connected ${formatAgo(server.last, now)}.`}
            </span>
          }
        >
          {failing && (
            <button className="btn btn-sm h-8 rounded-lg" onClick={() => void retryServer()}>
              Try again
            </button>
          )}
          {!asking && (
            <button className="btn btn-sm h-8 rounded-lg" onClick={() => setAsking(true)}>
              Disconnect
            </button>
          )}
        </Row>
        {asking && (
          <div className="flex items-center gap-2 px-4 py-3">
            <p className="flex-1 text-xs leading-[18px] text-text-2">
              Your mail and everything on this computer stay. What you change from then on stays on one side.
            </p>
            <button className="btn btn-ghost btn-sm h-8 rounded-lg text-text-2" onClick={() => setAsking(false)}>
              Cancel
            </button>
            <button
              className="btn btn-error btn-sm h-8 rounded-lg"
              disabled={status.kind === "busy"}
              onClick={() => void disconnect()}
            >
              Disconnect
            </button>
          </div>
        )}
      </Group>
      <StatusLine status={status} />
    </>
  );
}

function Connect({ server, onChange }: { server: ServerView; onChange: (server: ServerView) => void }) {
  const [address, setAddress] = useState(server.address ?? "");
  const [code, setCode] = useState("");
  /** Null while it looks for them. */
  const [found, setFound] = useState<string[] | null>(null);
  const [status, setStatus] = useState<Status>(
    server.problem ? { kind: "error", text: server.problem } : { kind: "idle" },
  );
  const busy = status.kind === "busy";

  useEffect(() => {
    let live = true;
    void findServers().then(
      (servers) => {
        if (!live) return;
        setFound(servers);
        // Unless the user typed one meanwhile.
        if (servers.length > 0) setAddress((typed) => typed || servers[0]);
      },
      () => live && setFound([]),
    );
    return () => {
      live = false;
    };
  }, []);

  async function connect(event: FormEvent) {
    event.preventDefault();
    if (!address.trim() || !code.trim()) {
      return setStatus({ kind: "error", text: "Enter your server's address and a pairing code." });
    }
    setStatus({ kind: "busy", what: "Connecting…" });
    try {
      onChange(await connectServer(address, code));
    } catch (error) {
      setStatus({ kind: "error", text: String(error) });
    }
  }

  return (
    <form onSubmit={(event) => void connect(event)}>
      <fieldset disabled={busy}>
        <Group
          title="Connect to your server"
          hint={HINTS.server.shared}
          note={
            <>
              No server yet?{" "}
              <TextLink onClick={() => void openExternal(HELP_URL)}>How to set one up</TextLink>
            </>
          }
        >
          <Row
            label="Server address"
            htmlFor="server-address"
            description={
              found === null
                ? "Looking for it with Tailscale…"
                : found.includes(address)
                  ? "Found with Tailscale."
                  : "It's next to the code on your phone."
            }
          >
            <input
              id="server-address"
              autoComplete="off"
              spellCheck={false}
              placeholder="server.tail1234.ts.net"
              list="servers-found"
              value={address}
              onChange={(e) => setAddress(e.target.value)}
              className={INPUT}
            />
            <datalist id="servers-found">
              {found?.map((one) => <option key={one} value={one} />)}
            </datalist>
          </Row>
          <Row
            label="Pairing code"
            htmlFor="server-code"
            hint={HINTS.server.code}
            description="On your phone: spark-rs, Settings, Connect another device."
          >
            <input
              id="server-code"
              autoComplete="off"
              spellCheck={false}
              placeholder="XXXX-XXXX"
              value={code}
              onChange={(e) => setCode(e.target.value.toUpperCase())}
              className={INPUT}
            />
          </Row>
        </Group>
      </fieldset>
      <div className="flex items-center gap-3">
        <button className="btn btn-primary btn-sm h-8 rounded-lg" disabled={busy}>
          Connect
        </button>
        <StatusLine status={status} />
      </div>
    </form>
  );
}
