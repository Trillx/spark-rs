// Choices that come up from the bottom of the screen.
import { dot, el, holdKeys, icon } from "./common.js";

let open;

/** Closes the sheet that's open, as if nothing was chosen. */
export const closeSheet = () => open?.close();

/**
 * Asks to choose one of `items` ({ label, value, icon, detail, danger, on, types };
 * with an `href`, one is a link to another site),
 * or, with `field`, to fill in an input, which `done` confirms. Resolves to
 * the value, or to `undefined` if it's closed. Over the items, the user can
 * turn `check` ({ label, on, color }), or each of several, on or off, which
 * says so in it, and tells its `turned`.
 */
export function sheet(title, items, { note, field, done, check } = {}) {
  closeSheet();
  const dialog = el("dialog", "asks");
  const heading = el("h2", "", title);
  heading.id = "sheet-title";
  heading.tabIndex = -1;
  dialog.setAttribute("aria-labelledby", heading.id);
  const list = el("div", "choices");
  let chosen;
  const choose = (value) => {
    chosen = value;
    dialog.close();
  };
  for (const one of [check ?? []].flat()) {
    const button = el("button", "choice", one.color && dot(one.color), el("span", "name", one.label), el("span", "switch"));
    button.role = "switch";
    button.ariaChecked = String(one.on);
    button.addEventListener("click", () => {
      button.ariaChecked = String((one.on = !one.on));
      one.turned?.();
    });
    list.append(button);
  }
  for (const item of items.filter(Boolean)) {
    const button = el(
      item.href ? "a" : "button",
      item.danger ? "choice danger" : "choice",
      item.icon && icon(item.icon),
      el("span", "name", item.label),
      item.detail && el("span", "quiet", item.detail),
      item.on && icon("done", "On"),
    );
    if (item.indent) button.style.paddingLeft = `${16 + 20 * item.indent}px`;
    button.disabled = !!item.off;
    if (item.href) Object.assign(button, { href: item.href, target: "_blank", rel: "noopener noreferrer" });
    button.addEventListener("click", () => {
      choose(item.value);
      if (item.types) holdKeys();
    });
    list.append(button);
  }
  if (field) {
    const input = Object.assign(el("input"), { ...field, label: undefined, required: true });
    input.ariaLabel = field.label;
    const form = el("form", "", input, el("button", "primary", done));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      choose(input.value);
    });
    list.append(form);
  }
  dialog.append(el("span", "grip"), heading, note ? el("p", "quiet", note) : "", list);
  dialog.addEventListener("click", (e) => e.target === dialog && dialog.close());
  dragAway(dialog, list);
  document.body.append(dialog);
  dialog.showModal();
  // Not the first choice, which would look chosen.
  (list.querySelector("input") ?? heading).focus();
  open = dialog;
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => {
      if (open === dialog) open = undefined;
      dialog.remove();
      resolve(chosen);
    });
  });
}

/** Lets a finger pull the sheet down to close it. */
function dragAway(dialog, list) {
  let from;
  dialog.addEventListener(
    "touchstart",
    ({ touches }) => (from = list.scrollTop > 0 ? undefined : touches[0].clientY),
    { passive: true },
  );
  dialog.addEventListener(
    "touchmove",
    (e) => {
      const by = e.touches[0].clientY - from;
      if (!(by > 0)) return;
      if (e.cancelable) e.preventDefault();
      dialog.style.transform = `translateY(${by}px)`;
    },
    { passive: false },
  );
  dialog.addEventListener("touchend", (e) => {
    if (e.changedTouches[0].clientY - from > 90) dialog.close();
    else dialog.style.transform = "";
  });
}
