import { useState } from "react";
import type { AccountId, FolderView } from "../types";
import { useAccounts } from "../lib/accounts";
import { PromptDialog } from "./Dialog";

/** Asks for a new folder's name and, with several accounts, which one it goes in. A subfolder goes in its parent's. */
export default function NewFolderDialog({
  account: initial,
  parent,
  onCreate,
  onClose,
}: {
  /** The account chosen at first. */
  account?: AccountId;
  parent?: FolderView;
  onCreate: (account: AccountId, name: string) => Promise<void>;
  onClose: () => void;
}) {
  const accounts = useAccounts();
  const [chosen, setChosen] = useState(initial);
  const account = accounts.find((a) => a.id === (parent?.account ?? chosen)) ?? accounts[0];
  const several = accounts.length > 1;
  return (
    <PromptDialog
      title={parent ? "New Subfolder" : "New Folder"}
      label={
        parent
          ? `In ${parent.name}${several && account ? ` (${account.label})` : ""}`
          : several
            ? undefined
            : `In ${account?.label ?? "your account"}`
      }
      placeholder="Folder name"
      confirmLabel="Create"
      onSubmit={(name) => (account ? onCreate(account.id, name) : Promise.reject("Add an account first."))}
      onClose={onClose}
    >
      {!parent && several && (
        <label className="mt-3 flex items-center gap-3 text-[13px] text-text-2">
          Account
          <select
            className="select select-sm h-8 min-h-8 min-w-0 flex-1 rounded-lg border-hairline text-[13px] text-base-content"
            value={account?.id}
            onChange={(e) => setChosen(Number(e.target.value))}
          >
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.label === a.email ? a.label : `${a.label} (${a.email})`}
              </option>
            ))}
          </select>
        </label>
      )}
    </PromptDialog>
  );
}
