import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Label } from "./types";

// Mirrors src-tauri/src/labels.rs and the store's labels.rs: the user's own
// labels. An email can have several, beside its one Auto-Label. Gmail keeps
// them as labels and Outlook as categories.

/** What the user chooses about a label. */
export type LabelDraft = Omit<Label, "id">;

const DESKTOP_ONLY = "Labels work in the desktop app, once you've added an account.";

/** In the order the user made them. */
export function listLabels(): Promise<Label[]> {
  if (isTauri()) return invoke("list_labels");
  return Promise.resolve([]);
}

/** Creates a label (`id` null) or changes one. A name that's taken is refused. */
export function saveLabel(id: number | null, label: LabelDraft): Promise<Label> {
  if (isTauri()) return invoke("save_label", { id, label });
  return Promise.reject(DESKTOP_ONLY);
}

/** Deletes a label, and takes it off its mail. */
export function deleteLabel(id: number): Promise<void> {
  if (isTauri()) return invoke("delete_label", { id });
  return Promise.reject(DESKTOP_ONLY);
}

/** Puts a label on these emails, or takes it off. Taken off by hand, AI doesn't put it back. */
export function labelMessages(messages: number[], label: number, on: boolean): Promise<void> {
  if (isTauri()) return invoke("label_messages", { messages, label, on });
  return Promise.reject(DESKTOP_ONLY);
}
