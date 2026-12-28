import { useSyncExternalStore } from "react";
import { deleteLabel, listLabels, onLabelsChanged, saveLabel, type LabelDraft } from "../labels";
import type { Label } from "../types";
import { nextColor } from "./userLabels";

// The user's labels, for every component that shows them (rows, the open
// conversation, the sidebar, the picker, Settings). Read once per window,
// when the first of them shows, and again whenever they change.

/** Undefined until they've been read. */
let labels: Label[] | undefined;
let started = false;
/** Counts reads, so one answered late doesn't replace a newer one. */
let reads = 0;
const listeners = new Set<() => void>();
const NONE: Label[] = [];

function show(next: Label[]) {
  // The same list when nothing changed, so rows don't render again.
  if (labels && JSON.stringify(labels) === JSON.stringify(next)) return;
  labels = next;
  for (const listener of listeners) listener();
}

/** Reads the labels again. A read that fails leaves the ones shown. */
export function reloadLabels(): Promise<void> {
  const read = ++reads;
  return listLabels().then(
    (list) => {
      if (read === reads) show(list);
    },
    () => {},
  );
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (!started) {
    started = true;
    onLabelsChanged(() => void reloadLabels());
    void reloadLabels();
  }
  return () => void listeners.delete(listener);
}

/** The user's labels, in the order they were made. */
export function useLabels(): Label[] {
  return useSyncExternalStore(subscribe, () => labels ?? NONE);
}

/** Whether they've been read: until then, a label that isn't listed may only not be here yet. */
export function useLabelsLoaded(): boolean {
  return useSyncExternalStore(subscribe, () => labels !== undefined);
}

/** Makes a label, in the next unused color unless `draft` has one. Rejects if the name is taken. */
export async function createLabel(draft: Partial<LabelDraft> & { name: string }): Promise<Label> {
  const label = await saveLabel(null, {
    color: nextColor(labels ?? NONE),
    description: "",
    ai: false,
    ...draft,
    name: draft.name.trim(),
  });
  await reloadLabels();
  return label;
}

/** Changes part of a label. */
export async function changeLabel(label: Label, change: Partial<LabelDraft>): Promise<void> {
  const { id, ...draft } = label;
  await saveLabel(id, { ...draft, ...change });
  await reloadLabels();
}

/** Deletes a label; its mail stays. */
export async function removeLabel(id: number): Promise<void> {
  await deleteLabel(id);
  await reloadLabels();
}
