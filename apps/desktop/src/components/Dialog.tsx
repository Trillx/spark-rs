import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import type { Untrusted } from "../types";

// Small modal dialogs: asking for a name, or confirming something that can't
// be undone. A failed action shows its error in the dialog and keeps it open.

function Shell({ label, onClose, children }: { label: string; onClose: () => void; children: ReactNode }) {
  useEffect(() => {
    // Capture phase, so Esc closes the dialog and nothing behind it.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      onClose();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);
  return (
    <div className="fixed inset-0 z-[2950] grid place-items-center bg-black/30" onMouseDown={onClose}>
      <div
        role="dialog"
        aria-modal
        aria-label={label}
        className="w-[380px] max-w-[calc(100vw-32px)] rounded-2xl bg-base-100 p-5 text-base-content shadow-popup"
        onMouseDown={(e) => e.stopPropagation()}
      >
        {children}
      </div>
    </div>
  );
}

function useAction(onClose: () => void) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function run(action: () => Promise<void> | void) {
    setBusy(true);
    setError(null);
    try {
      await action();
      onClose();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }
  return { busy, error, run };
}

export function PromptDialog({
  title,
  label,
  initial = "",
  placeholder,
  secret = false,
  confirmLabel,
  children,
  onSubmit,
  onClose,
}: {
  title: string;
  /** Says what the field is for, under the title. */
  label?: string;
  initial?: string;
  placeholder?: string;
  /** Hides what's typed. */
  secret?: boolean;
  confirmLabel: string;
  /** More to choose or read, under the field. */
  children?: ReactNode;
  onSubmit: (value: string) => Promise<void> | void;
  onClose: () => void;
}) {
  const [value, setValue] = useState(initial);
  const input = useRef<HTMLInputElement>(null);
  const { busy, error, run } = useAction(onClose);
  useEffect(() => input.current?.select(), []);

  function submit(e: FormEvent) {
    e.preventDefault();
    if (value.trim()) void run(() => onSubmit(value.trim()));
  }

  return (
    <Shell label={title} onClose={onClose}>
      <form onSubmit={submit}>
        <h2 className="text-base font-semibold">{title}</h2>
        {label && <p className="mt-1 text-[13px] text-text-2">{label}</p>}
        <input
          ref={input}
          type={secret ? "password" : "text"}
          className="input input-sm mt-4 w-full"
          value={value}
          placeholder={placeholder}
          spellCheck={false}
          onChange={(e) => setValue(e.target.value)}
        />
        {children}
        {error && <p className="mt-2 text-[13px] text-error">{error}</p>}
        <div className="mt-5 flex justify-end gap-2">
          <button type="button" className="btn btn-ghost btn-sm" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn btn-primary btn-sm" disabled={busy || !value.trim()}>
            {busy && <span className="loading loading-spinner loading-xs" />}
            {confirmLabel}
          </button>
        </div>
      </form>
    </Shell>
  );
}

export function ConfirmDialog({
  title,
  message,
  confirmLabel,
  cancelLabel = "Cancel",
  danger = true,
  onConfirm,
  onClose,
}: {
  title: string;
  message: string;
  confirmLabel: string;
  /** The other button, which only closes it. */
  cancelLabel?: string;
  /** Red for what can't be undone; off for a plain "are you sure". */
  danger?: boolean;
  onConfirm: () => Promise<void> | void;
  onClose: () => void;
}) {
  const { busy, error, run } = useAction(onClose);
  return (
    <Shell label={title} onClose={onClose}>
      <h2 className="text-base font-semibold">{title}</h2>
      <p className="mt-2 text-[13px] text-text-2">{message}</p>
      {error && <p className="mt-2 text-[13px] text-error">{error}</p>}
      <div className="mt-5 flex justify-end gap-2">
        <button className="btn btn-ghost btn-sm" onClick={onClose}>
          {cancelLabel}
        </button>
        <button
          className={`btn btn-sm ${danger ? "btn-error" : "btn-primary"}`}
          disabled={busy}
          onClick={() => void run(onConfirm)}
          autoFocus
        >
          {busy && <span className="loading loading-spinner loading-xs" />}
          {confirmLabel}
        </button>
      </div>
    </Shell>
  );
}

/**
 * A question with a few answers, as Spark asks before changing a repeating event or closing an
 * edited one. Each button closes it and gives its answer; Esc or a click outside gives none.
 */
export function ChoiceDialog<T>({
  title,
  message,
  choices,
  onChoose,
}: {
  title: string;
  message: string;
  /** Left to right; the `primary` one has focus, and `danger` is red. */
  choices: { label: string; value: T; primary?: boolean; danger?: boolean }[];
  /** Null when it's closed without an answer. */
  onChoose: (value: T | null) => void;
}) {
  return (
    <Shell label={title} onClose={() => onChoose(null)}>
      <h2 className="text-base font-semibold">{title}</h2>
      <p className="mt-2 text-[13px] text-text-2">{message}</p>
      <div className="mt-5 flex flex-wrap justify-end gap-2">
        {choices.map((c) => (
          <button
            key={c.label}
            className={`btn btn-sm ${c.danger ? "btn-error" : c.primary ? "btn-primary" : "btn-ghost"}`}
            autoFocus={c.primary}
            onClick={() => onChoose(c.value)}
          >
            {c.label}
          </button>
        ))}
      </div>
    </Shell>
  );
}

/** A day and time to pick, in the future: Snooze's custom date. Starts at `initial` (Unix ms). */
export function DateTimeDialog({
  title,
  confirmLabel,
  initial,
  after,
  onSubmit,
  onClose,
}: {
  title: string;
  confirmLabel: string;
  initial: number;
  /** When the email goes out, for a time that has to come after it. */
  after?: number;
  onSubmit: (at: number) => Promise<void> | void;
  onClose: () => void;
}) {
  const [value, setValue] = useState(() => localInput(initial));
  const { busy, error, run } = useAction(onClose);
  const at = value ? new Date(value).getTime() : NaN;
  const early = after !== undefined && at <= after;
  const valid = Number.isFinite(at) && at > Date.now() && !early;

  function submit(e: FormEvent) {
    e.preventDefault();
    if (valid) void run(() => onSubmit(at));
  }

  return (
    <Shell label={title} onClose={onClose}>
      <form onSubmit={submit}>
        <h2 className="text-base font-semibold">{title}</h2>
        <input
          type="datetime-local"
          autoFocus
          className="input input-sm mt-4 w-full"
          value={value}
          min={localInput(Date.now())}
          onChange={(e) => setValue(e.target.value)}
        />
        {value && !valid && <p className="mt-2 text-[13px] text-error">{early ? "Pick a time after the email is sent." : "Pick a time in the future."}</p>}
        {error && <p className="mt-2 text-[13px] text-error">{error}</p>}
        <div className="mt-5 flex justify-end gap-2">
          <button type="button" className="btn btn-ghost btn-sm" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn btn-primary btn-sm" disabled={busy || !valid}>
            {busy && <span className="loading loading-spinner loading-xs" />}
            {confirmLabel}
          </button>
        </div>
      </form>
    </Shell>
  );
}

/** Unix ms as a `datetime-local` value, in local time to the minute. */
function localInput(t: number) {
  const d = new Date(t);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/**
 * Spark's "Security certificate issue": a server showed a certificate the
 * system doesn't trust. Trusting it trusts that exact certificate, by its
 * fingerprint, which the user can compare with what the server's admin gives.
 */
export function CertificateDialog({
  certificate,
  onTrust,
  onClose,
}: {
  certificate: Untrusted;
  onTrust: () => Promise<void> | void;
  onClose: () => void;
}) {
  const { busy, error, run } = useAction(onClose);
  const server = certificate.service === "smtp" ? "sending server" : "mail server";
  return (
    <Shell label="Security certificate issue" onClose={onClose}>
      <h2 className="text-base font-semibold">Security certificate issue</h2>
      <p className="mt-2 text-[13px] text-text-2">
        The security certificate of the {server} {certificate.host} isn't trusted: {certificate.reason}. Someone
        could be reading your mail on its way. Trust it only if you know this server uses a certificate of its own.
      </p>
      <p className="mt-3 text-[11px] font-medium uppercase tracking-wide text-text-3">SHA-256 fingerprint</p>
      <p className="mt-1 select-text break-all font-mono text-[11px] leading-4 text-text-2">{certificate.fingerprint}</p>
      {error && <p className="mt-2 text-[13px] text-error">{error}</p>}
      <div className="mt-5 flex justify-end gap-2">
        <button className="btn btn-ghost btn-sm" onClick={onClose} autoFocus>
          Cancel
        </button>
        <button className="btn btn-primary btn-sm" disabled={busy} onClick={() => void run(onTrust)}>
          {busy && <span className="loading loading-spinner loading-xs" />}
          Trust Certificate
        </button>
      </div>
    </Shell>
  );
}
