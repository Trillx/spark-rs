import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Label } from "./types";

// Mirrors src-tauri/src/labels.rs and the store's labels.rs: the user's own
// labels. An email can have several, beside its one Auto-Label. Gmail keeps
// them as labels and Outlook as categories.

/** What the user chooses about a label. */
export type LabelDraft = Omit<Label, "id">;

/** In a plain browser (`npm run dev`), labels kept in memory on the demo mail. Never loaded in the app. */
const demo = () => import("./lib/demoLabels");

/** In the order the user made them. */
export function listLabels(): Promise<Label[]> {
  if (isTauri()) return invoke("list_labels");
  return demo().then((d) => d.listLabels());
}

/** Creates a label (`id` null) or changes one. A name that's taken is refused. */
export function saveLabel(id: number | null, label: LabelDraft): Promise<Label> {
  if (isTauri()) return invoke("save_label", { id, label });
  return demo().then((d) => d.saveLabel(id, label));
}

/** Deletes a label, and takes it off its mail. */
export function deleteLabel(id: number): Promise<void> {
  if (isTauri()) return invoke("delete_label", { id });
  return demo().then((d) => d.deleteLabel(id));
}

/** Puts a label on these emails, or takes it off. Taken off by hand, AI doesn't put it back. */
export function labelMessages(messages: number[], label: number, on: boolean): Promise<void> {
  if (isTauri()) return invoke("label_messages", { messages, label, on });
  return demo().then((d) => d.labelMessages(messages, label, on));
}

/** The labels themselves changed, here or in another window or on a server: read `listLabels` again. */
export function onLabelsChanged(handler: () => void): () => void {
  if (!isTauri()) return () => {};
  const stop = listen("labels-changed", handler);
  return () => void stop.then((unlisten) => unlisten());
}
