// Settings → AI: the provider the assistant asks, and the user's key for it.
// The server keeps the key and never says it again.
import { $, acts, ask, el, problem } from "./common.js";
import { sheet } from "./sheet.js";

/** Where each one's keys come from, and what they look like. */
const KEYS = {
  anthropic: { page: "console.anthropic.com/settings/keys", hint: "sk-ant-…" },
  openai: { page: "platform.openai.com/api-keys", hint: "sk-…" },
  custom: { hint: "Leave it empty if there is none" },
};

/** The settings as the server has them. */
let saved;
/** The models the provider has, once it said. */
let models = [];

export async function showProvider() {
  // Not while it's being filled in.
  if ($("ai").contains(document.activeElement)) return;
  saved = await ask("GET", "/api/ai");
  $("ai-preset").value = saved.preset;
  show();
  if (!saved.missing) loadModels().catch(() => {});
}

/** Shows the form for the provider that's chosen, which may not be saved yet. */
function show() {
  const preset = $("ai-preset").value;
  const { page, hint } = KEYS[preset];
  const current = preset === saved.preset;
  const hasKey = saved.keys[preset];
  $("ai-state").textContent = saved.missing ? "Not set up yet." : `On, with ${saved.model}.`;
  $("ai-url-row").hidden = preset !== "custom";
  $("ai-url").value = current && preset === "custom" ? saved.baseUrl : "";
  $("ai-key").value = "";
  $("ai-key").placeholder = hasKey ? "Saved on your server" : hint;
  const link = page && Object.assign(el("a", "", page.split("/")[0]), { href: `https://${page}`, target: "_blank", rel: "noreferrer" });
  $("ai-where").replaceChildren(...(link ? ["Get one at ", link, "."] : []));
  $("ai-where").hidden = !link || hasKey;
  const usable = current && (hasKey || preset === "custom") && !!saved.baseUrl;
  $("ai-more").hidden = !usable;
  $("ai-forget").hidden = !hasKey;
  $("ai-effort-row").hidden = preset !== "anthropic";
  $("ai-effort").value = saved.effort ?? "medium";
  showModels();
}

const OTHER = "other…";

function showModels() {
  const all = [...new Set([saved.model, ...models])].filter(Boolean);
  $("ai-model").replaceChildren(
    ...(saved.model ? [] : [new Option("Choose one", "")]),
    ...all.map((model) => new Option(model, model)),
    new Option("Another one…", OTHER),
  );
  $("ai-model").value = saved.model;
}

/** Asks the provider for its models, which it answers only to a key that works. */
async function loadModels() {
  const { preset } = saved;
  const found = await ask("GET", "/api/ai/models");
  if (saved.preset !== preset) return;
  models = found;
  showModels();
}

/** Saves the settings with `changes` made to them. */
async function save(changes) {
  const { preset, baseUrl, model, effort } = saved;
  saved = await ask("PUT", "/api/ai", { preset, baseUrl, model, effort, ...changes });
  $("ai-preset").value = saved.preset;
  show();
}

$("ai-preset").addEventListener("change", () => saved && show());
acts($("ai-form"), "submit", async () => {
  const preset = $("ai-preset").value;
  const key = $("ai-key").value.trim();
  if (!key && preset !== "custom" && !saved.keys[preset]) {
    $("ai-key").focus();
    throw new Error("Paste your API key first.");
  }
  const same = preset === saved.preset;
  if (!same) models = [];
  await save({
    preset,
    baseUrl: preset === "custom" ? $("ai-url").value : same ? saved.baseUrl : "",
    model: same ? saved.model : "",
    key: key || undefined,
  });
  document.activeElement?.blur();
  $("ai-state").textContent = "Trying it…";
  try {
    await loadModels();
    $("ai-state").textContent = saved.model ? `It works. On, with ${saved.model}.` : "It works. Now choose a model.";
  } catch (error) {
    $("ai-state").textContent = "Saved, but it doesn't work yet.";
    throw error;
  }
});
$("ai-model").addEventListener("change", async () => {
  let model = $("ai-model").value;
  $("ai-model").value = saved.model;
  try {
    if (model === OTHER) {
      const field = { type: "text", autocapitalize: "off", label: "The model's name", placeholder: "Its name" };
      model = (await sheet("Another model", [], { field, done: "Use it" }))?.trim();
    }
    if (model) await save({ model });
  } catch (error) {
    problem(error);
  }
});
$("ai-effort").addEventListener("change", () => save({ effort: $("ai-effort").value }).catch(problem));
acts($("ai-forget"), "click", async () => {
  const sure = await sheet("Remove the key from your server?", [
    { label: "Remove it", value: true, icon: "delete", danger: true },
  ]);
  if (sure) await save({ key: "" });
});
