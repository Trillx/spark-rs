import { useEffect, useMemo, useState } from "react";
import { listFolders, onFoldersChanged } from "../api";
import { listLabels, onLabelsChanged } from "../labels";
import type { AutoLabel, FolderView, Label } from "../types";
import { useAccounts } from "./accounts";
import { AUTO_LABELS } from "./autoLabels";
import type { RuleNames } from "./rules";
import { folderPath } from "./sidebar";

/** The accounts, folders and labels rules name, kept up to date, and how to call them. */
export function useRuleWorld() {
  const accounts = useAccounts();
  const [folders, setFolders] = useState<FolderView[] | null>(null);
  const [labels, setLabels] = useState<Label[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const failed = (what: string) => (e: unknown) => live && setError(`Couldn't load your ${what}: ${String(e)}`);
    const loadFolders = () => void listFolders().then((list) => live && setFolders(list), failed("folders"));
    const loadLabels = () => void listLabels().then((list) => live && setLabels(list), failed("labels"));
    loadFolders();
    loadLabels();
    const stops = [onFoldersChanged(loadFolders), onLabelsChanged(loadLabels)];
    return () => {
      live = false;
      for (const stop of stops) stop();
    };
  }, []);

  const names: RuleNames = useMemo(
    () => ({
      account: (id) => accounts.find((a) => a.id === id)?.label,
      folder: (id) => {
        const folder = folders?.find((f) => f.id === id);
        return folder && { path: folderPath(folder, folders!), account: folder.account };
      },
      label: (value) =>
        value.startsWith("auto:")
          ? AUTO_LABELS[value.slice(5) as AutoLabel]?.name
          : labels?.find((l) => `label:${l.id}` === value)?.name,
    }),
    [accounts, folders, labels],
  );

  return {
    accounts,
    folders,
    labels,
    names,
    error,
    /** One just made here, listed without waiting for the event. */
    folderMade: (made: FolderView) => setFolders((list) => [...(list ?? []).filter((f) => f.id !== made.id), made]),
    labelMade: (made: Label) => setLabels((list) => [...(list ?? []).filter((l) => l.id !== made.id), made]),
  };
}

export type LoadedWorld = ReturnType<typeof useRuleWorld>;
