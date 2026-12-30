// A field for people: who a message is to, or an event is with.
import { entryFor, isAddress, parseEntry, splitAddresses } from "./addresses.js";
import { ask, avatar, el, problem } from "./common.js";
import { sheet } from "./sheet.js";

/**
 * A field of people in `row`: those chosen, each on a chip, and one being
 * typed. `changed` hears of each change, `next` of Enter with nothing typed,
 * and `others` has the fields someone can be moved to instead.
 */
export class People {
  constructor(row, label, { changed, next, others = () => [] }) {
    Object.assign(this, { row, label, changed, next, others });
    this.entries = [];
    this.input = Object.assign(el("input"), {
      type: "text",
      inputMode: "email",
      enterKeyHint: "next",
      autocomplete: "off",
      autocapitalize: "off",
      spellcheck: false,
      ariaLabel: label,
    });
    this.input.setAttribute("autocorrect", "off");
    this.chips = el("div", "chips", this.input);
    this.row.append(el("span", "quiet", label), this.chips);
    this.row.addEventListener("click", (e) => e.target === this.row || e.target === this.chips ? this.input.focus() : 0);
    this.input.addEventListener("input", () => this.typed());
    this.input.addEventListener("keydown", (e) => this.key(e));
    this.input.addEventListener("focus", () => suggest(this));
    // Not at once: it may be a tap on a suggestion.
    this.input.addEventListener("blur", () => {
      this.leaving = setTimeout(() => {
        this.commit();
        hideSuggestions(this);
      }, 200);
    });
  }

  get text() {
    return [...this.entries, this.input.value.trim()].filter(Boolean).join(", ");
  }

  set(text) {
    this.entries = splitAddresses(text ?? "");
    this.input.value = "";
    this.draw();
    if (this.entries.length) this.row.hidden = false;
  }

  draw() {
    const chip = (entry, i) => {
      const { name, address } = parseEntry(entry);
      const made = el("button", isAddress(address) ? "person" : "person bad", name || address);
      made.type = "button";
      made.addEventListener("click", () => this.ask(i).catch(problem));
      return made;
    };
    this.chips.replaceChildren(...this.entries.map(chip), this.input);
  }

  /** What to do with the one that was tapped. */
  async ask(i) {
    const entry = this.entries[i];
    const { name, address } = parseEntry(entry);
    const chosen = await sheet(
      name || address,
      [
        ...this.others().map((field) => ({ label: `Move to ${field.label}`, value: field, icon: "people" })),
        { label: "Edit", value: "edit", icon: "compose" },
        { label: "Remove", value: "remove", icon: "close", danger: true },
      ],
      { note: name && address },
    );
    if (!chosen) return;
    this.entries.splice(i, 1);
    this.draw();
    if (chosen === "edit") {
      this.commit();
      this.input.value = address;
      this.input.focus();
    } else if (chosen !== "remove") {
      chosen.row.hidden = false;
      chosen.add(entry);
    }
    this.changed();
  }

  add(...entries) {
    const has = new Set(this.entries.map((e) => parseEntry(e).address.toLowerCase()));
    this.entries.push(...entries.filter((e) => !has.has(parseEntry(e).address.toLowerCase())));
    this.draw();
    this.changed();
  }

  /** What's typed is an entry of its own from here on. */
  commit() {
    const typed = splitAddresses(this.input.value);
    this.input.value = "";
    if (typed.length) this.add(...typed);
  }

  typed() {
    const { value } = this.input;
    // A space ends an address as a comma does; in a name it doesn't.
    if (/[,;\n]/.test(value) || (/\s$/.test(value) && isAddress(value.trim()))) {
      this.commit();
      this.input.focus();
    }
    this.changed();
    suggest(this);
  }

  key(e) {
    if (e.key === "Backspace" && !this.input.value && this.entries.length) {
      this.entries.pop();
      this.draw();
      this.input.focus();
      this.changed();
    }
    if (e.key !== "Enter") return;
    e.preventDefault();
    this.enter();
  }

  async enter() {
    const typed = this.input.value.trim();
    if (!typed) return void this.next();
    if (!isAddress(typed)) {
      // The people for all that's typed, not for a letter less.
      await coming;
      if (this.input.value.trim() !== typed) return;
    }
    const first = suggestedFor === this && suggested[0];
    if (first && !isAddress(typed)) this.choose(first);
    else this.commit();
    suggest(this);
  }

  choose(person) {
    clearTimeout(this.leaving);
    this.input.value = "";
    this.add(entryFor(person));
    this.input.focus();
  }
}

/** The people offered for the field being typed in, under it. */
const box = el("div");
box.id = "suggestions";
let suggested = [];
let suggestedFor;
let asking = 0;
/** The latest ones asked for. */
let coming;

const suggest = (field) => (coming = offer(field));

async function offer(field) {
  const turn = ++asking;
  const q = field.input.value.trim();
  if (!q && field.entries.length) return hideSuggestions();
  const found = await ask("GET", `/api/people?q=${encodeURIComponent(q)}`).catch(() => []);
  if (turn !== asking || document.activeElement !== field.input) return;
  const has = new Set(
    [field, ...field.others()].flatMap((f) => f.entries.map((e) => parseEntry(e).address.toLowerCase())),
  );
  suggested = found.filter(({ address }) => !has.has(address.toLowerCase())).slice(0, 6);
  suggestedFor = field;
  const rows = suggested.map((person) => {
    const { name, address } = person;
    const names = el("span", "name", el("strong", "", name || address), name && el("span", "quiet", address));
    const made = el("button", "choice", avatar(name || address, address.toLowerCase()), names);
    made.type = "button";
    // The field keeps the keyboard.
    made.addEventListener("pointerdown", (e) => e.preventDefault());
    made.addEventListener("mousedown", (e) => e.preventDefault());
    made.addEventListener("click", () => {
      field.choose(person);
      suggest(field);
    });
    return made;
  });
  box.replaceChildren(...rows);
  box.hidden = !rows.length;
  field.row.after(box);
}

export function hideSuggestions(field) {
  if (field && field !== suggestedFor) return;
  asking++;
  suggested = [];
  box.hidden = true;
}
