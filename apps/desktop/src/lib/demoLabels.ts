import { editBrowserMail } from "../api";
import type { LabelDraft } from "../labels";
import type { Label } from "../types";
import { AUTO_LABELS } from "./autoLabels";
import { nameProblem, withLabel } from "./userLabels";

// The user's labels in a plain browser (`npm run dev`), kept in memory: a few
// to start with, on some of the demo mail, so the UI can be seen without
// building the app. Loaded only there, by labels.ts and api.ts.

let labels: Label[] = [
  { id: 1, name: "PO", color: "#3d8bff", description: "Purchase orders and invoices from customers", ai: true },
  { id: 2, name: "Family", color: "#ff6bc6", description: "", ai: false },
  { id: 3, name: "Needs a decision", color: "#f5c400", description: "", ai: false },
];
let lastId = 3;

/** Demo emails by label. The Q4 roadmap's are on different emails of its conversation. */
const SEEDED: Record<number, number[]> = { 1: [5, 1, 23], 2: [4, 2, 1], 3: [3, 1, 5, 15] };
for (const [id, on] of Object.entries(SEEDED)) put(on, Number(id), true);

function put(messages: number[], label: number, on: boolean) {
  editBrowserMail((m) => (messages.includes(m.id) ? { ...m, labels: withLabel(m.labels, label, on) } : m));
}

export const listLabels = (): Label[] => structuredClone(labels);

export function saveLabel(id: number | null, draft: LabelDraft): Label {
  const problem = nameProblem(draft.name, labels, Object.values(AUTO_LABELS).map((l) => l.name), id);
  if (problem) throw problem;
  if (id !== null && !labels.some((l) => l.id === id)) throw "That label is gone.";
  const saved = { ...draft, name: draft.name.trim(), id: id ?? ++lastId };
  labels = id === null ? [...labels, saved] : labels.map((l) => (l.id === id ? saved : l));
  return { ...saved };
}

export function deleteLabel(id: number) {
  labels = labels.filter((l) => l.id !== id);
  editBrowserMail((m) => (m.labels?.includes(id) ? { ...m, labels: withLabel(m.labels, id, false) } : m));
}

export function labelMessages(messages: number[], label: number, on: boolean) {
  put(messages, label, on);
}
