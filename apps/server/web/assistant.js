// The AI Assistant: a chat about the user's mail. The server asks the AI
// provider and writes the answer, which goes on while the phone is asleep;
// here it's shown as it comes.
import { AnswerView, forgetEmails } from "./answer.js";
import { $, acts, ask, el, icon, lines, problem, server, size, still, tell, upload, when } from "./common.js";
import { leave, rowGestures } from "./gestures.js";
import { bodyOf, conversationOf, fileButton } from "./reader.js";
import { sheet } from "./sheet.js";

/** What opens the assistant, by its address in the app: with an email's id, it's about that email. */
export const ASSISTANT = /^assistant(?:-(\d+))?$/;

/** The chat that's open: its id on the server, once it has one, and the email it began about. */
let chat = { id: undefined, about: undefined };
/** The email that's asked about, with its subject. */
let about;
/** The answer being written. */
let working;

const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;

// ---- which chat ----

const KEPT = "chat";
/** The tab goes on with a chat this long after its last question. */
const GOES_ON_MS = 60 * 60 * 1000;

const remember = () => localStorage.setItem(KEPT, JSON.stringify({ id: chat.id, at: Date.now() }));

function remembered() {
  try {
    const { id, at } = JSON.parse(localStorage.getItem(KEPT));
    return Date.now() - at < GOES_ON_MS ? id : undefined;
  } catch {
    return undefined;
  }
}

/** Has the assistant open with chat `id`, as its notification does. */
export function pickChat(id) {
  if (chat.id !== id) {
    working?.drop();
    working = undefined;
    chat = { id: undefined, about: undefined };
  }
  localStorage.setItem(KEPT, JSON.stringify({ id, at: Date.now() }));
}

/**
 * Shows the assistant for `address`: the chat there was, or a new one about
 * another email. Going `way` "back" to it, it's where it was left.
 */
export async function openAssistant(address, way) {
  const id = Number(ASSISTANT.exec(address)[1]) || undefined;
  about = id && { id, subject: "" };
  showAbout();
  if (id && chat.about !== id) newChat();
  else if (!chat.id && !working) {
    const last = !id && remembered();
    if (last) await openChat(last).catch(() => newChat());
    else newChat();
  } else if (way !== "back" || pinsLater) pin("instant");
  if (!id) return;
  try {
    const { subject, emails: all } = await conversationOf(id);
    const files = await Promise.all(
      all.map(async (e) => (await bodyOf(e.id)).files.map((file, index) => ({ ...file, email: e.id, index }))),
    ).catch(() => []);
    if (about?.id !== id) return;
    about = { id, subject: subject || "No subject", files: files.flat() };
    showAbout();
    if (!$("chat").querySelector(".question")) greet();
  } catch (error) {
    problem(error);
  }
}

function showAbout() {
  $("asker-about").hidden = !about;
  $("asker-about").lastElementChild.textContent = about?.subject || "This email";
}

function newChat() {
  working?.drop();
  working = undefined;
  chat = { id: undefined, about: about?.id };
  forgetEmails();
  localStorage.removeItem(KEPT);
  $("chat").replaceChildren();
  files = [];
  showFiles();
  showWorking();
  greet();
}

const answerView = (answer, live) =>
  new AnswerView(answer, {
    live,
    ask: send,
    decide: (card, approve) => ask("POST", `/api/chats/${chat.id}/card`, { card, approve }),
    grew,
  });

/** Shows saved chat `id`, and the rest of its answer as it's written. */
async function openChat(id) {
  const { entries } = await ask("GET", `/api/chats/${id}`);
  working?.drop();
  working = undefined;
  chat = { id, about: about?.id };
  forgetEmails();
  remember();
  const last = entries.at(-1)?.answer;
  const shown = entries.map(({ role, text, files: sent, answer }) =>
    role === "user" ? { box: question(text, sent) } : answerView(answer, answer === last && answer.status === "working"),
  );
  $("chat").replaceChildren(...shown.map(({ box }) => box));
  if (last?.status === "working") {
    working = shown.at(-1);
    follow(working, id, entries.length);
  }
  showWorking();
  pin("instant");
}

const listed = (names) => new Intl.ListFormat(undefined, { type: "conjunction" }).format(names);

/** What a new chat shows. */
function greet() {
  const ideas = about
    ? [
        "Summarize this email",
        "Draft a reply to this email",
        about.files?.length ? "Summarize the attachments" : "What do I need to do about this email?",
        ...server.apps.slice(0, 2).map((app) => `Find out more about this in ${app}`),
      ]
    : ["Find emails waiting for my reply", "Summarize my unread emails", "What's on my calendar today?"];
  const hints = ideas.map((idea) => {
    const hint = el("button", "hint", idea);
    hint.addEventListener("click", () => send(idea));
    return hint;
  });
  const hello = el(
    "div",
    "hello",
    el("span", "orb", icon("assistant")),
    el("h2", "", about ? "Ask about this email" : "Ask about your mail"),
    el(
      "p",
      "quiet",
      `I can find things in your mail and calendar${server.apps.length ? ` and in ${listed(server.apps)}` : ""}, sort your inbox and write drafts.`,
    ),
    ...hints,
  );
  $("chat").replaceChildren(hello);
  grew();
  if (!about) showRecent(hello).catch(() => {});
}

/** The chats to go on with, under what a new one shows. */
async function showRecent(hello) {
  const chats = (await ask("GET", "/api/chats")).slice(0, 3);
  if (!chats.length || !hello.isConnected) return;
  const rows = chats.map(({ id, title, updated }) => {
    const row = el("button", "choice", icon("history"), el("span", "name", title), el("time", "", when(updated)));
    acts(row, "click", () => openChat(id));
    return row;
  });
  hello.append(el("h3", "", "Go on with"), el("div", "card recent", ...rows));
}

// ---- asking ----

async function send(text) {
  text = text.trim();
  if (working || (!text && !files.length)) return;
  problem();
  if (uploads.size) {
    $("ask").disabled = true;
    await Promise.allSettled(uploads);
    if (working) return;
  }
  if (files.some((file) => file.failed)) {
    showWorking();
    return problem(new Error("A file didn't upload. Tap it to try again, or remove it."));
  }
  const sent = files;
  for (const notice of $("chat").querySelectorAll(".hello, .setup")) notice.remove();
  const asked = question(text, sent);
  const view = (working = answerView({ blocks: [], steps: [], emails: [], status: "working" }, true));
  $("chat").append(asked, view.box);
  files = [];
  showFiles();
  $("question").value = "";
  grow();
  $("question").blur();
  showWorking();
  pin("smooth");
  const entries = $("chat").children.length;
  try {
    const { id } = await ask("POST", "/api/chats", {
      chat: chat.id,
      text,
      files: sent.map(({ kind, path, name, email, index }) =>
        kind === "email" ? { kind, email, index } : { kind: "upload", path, name },
      ),
      email: about?.id,
      zone,
    });
    if (working !== view) return;
    chat.id = id;
    remember();
    follow(view, id, entries);
  } catch (error) {
    if (working !== view) return;
    working = undefined;
    // As it was, to be sent again.
    view.drop();
    asked.remove();
    view.box.remove();
    files = sent;
    showFiles();
    if (!$("chat").hasChildNodes()) greet();
    $("question").value = text;
    grow();
    showWorking();
    if (error.status === 409) notSetUp(error.message);
    else problem(error);
  }
}

/** Says what's missing for the assistant to work, over the question that waits. */
function notSetUp(why) {
  const go = el("a", "", "Open Settings");
  go.href = "#settings-ai";
  $("chat").querySelector(".setup")?.remove();
  $("chat").append(el("div", "card setup", el("strong", "", "Set up AI first"), el("p", "quiet", why), go));
  $("chat").lastChild.scrollIntoView({ block: "nearest" });
}

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
/** Ends the connection an answer comes over, for a new one. */
let ends;

/** Shows the answer in chat `id` as it's written, until it's done. The phone may sleep meanwhile. */
async function follow(view, id, entries) {
  let missed = 0;
  let slept = false;
  while (view === working) {
    // Asleep, the phone gets a notification instead.
    if (document.hidden) {
      await new Promise((seen) => document.addEventListener("visibilitychange", seen, { once: true }));
      slept = true;
      continue;
    }
    ends = new AbortController();
    try {
      for await (const { entries: many, answer, text } of lines(`/api/chats/${id}/live`, ends)) {
        if (view !== working) return;
        // Asked on, from another device.
        if (answer && many !== entries) return void (await openChat(id));
        missed = 0;
        if (answer && answer.status !== "working") working = undefined;
        if (answer) view.update(answer, slept);
        else view.more(text);
        slept = false;
        if (!working) return showWorking();
      }
    } catch (error) {
      if (view !== working) return;
      if (error.status) {
        working = undefined;
        view.update({ ...view.answer, status: "failed", message: error.message });
        return showWorking();
      }
      if (++missed > 2) view.waits("Can't reach your server. Trying again");
    }
    // It ended early: the server was restarted, or the connection was lost.
    if (view === working) await pause(Math.min(500 * missed + 100, 4_000));
  }
}
document.addEventListener("visibilitychange", () => {
  // A request from before the phone slept may never end.
  ends?.abort();
  if (document.hidden && working && chat.id) tell(`/api/chats/${chat.id}/away`);
});

$("asker").addEventListener("submit", (e) => {
  e.preventDefault();
  send($("question").value);
});
acts($("stop"), "click", () => working && chat.id && ask("POST", `/api/chats/${chat.id}/stop`));
$("question").addEventListener("input", () => {
  grow();
  showWorking();
});
$("question").addEventListener("keydown", (e) => {
  // On phones Enter starts a line, as there's a button to send.
  if (e.key !== "Enter" || e.shiftKey || e.isComposing || matchMedia("(pointer: coarse)").matches) return;
  e.preventDefault();
  send($("question").value);
});

function grow() {
  const box = $("question");
  box.style.height = "auto";
  box.style.height = `${Math.min(box.scrollHeight, 132)}px`;
}

/** Shows Stop while an answer is written, else Send. */
function showWorking() {
  $("stop").hidden = !working;
  $("ask").hidden = !!working;
  $("ask").disabled = !$("question").value.trim() && !files.length;
  $("chat-new").disabled = !$("chat").querySelector(".question");
}

// ---- where the page is ----

// A question goes to the top of the page, and its answer comes in under it
// without anything moving, so it can be read from the start. What's further
// down than the page shows is a tap on the arrow away, which then keeps up.

const page = document.documentElement;
/** Room over the question at the top, and under the end of the chat. */
const OVER = 4;
const UNDER = 12;
/** Whether the page keeps up with the end of the answer. */
let keepsUp = false;
/** The last question goes to the top once the chat is on the page. */
let pinsLater = false;

const isOpen = () => !$("assistant").hidden;
const asked = () => [...$("chat").querySelectorAll(".question")].at(-1);
const top = () => document.querySelector("header").getBoundingClientRect().bottom;
/** How far the end of the chat is under what shows of the page. */
function under() {
  const end = $("chat").lastElementChild?.lastElementChild ?? $("chat").lastElementChild;
  return end ? end.getBoundingClientRect().bottom + UNDER - $("asker").getBoundingClientRect().top : 0;
}

/** Has the last question at the top of the page, with room under it for its answer. */
function pin(behavior) {
  keepsUp = false;
  const question = asked();
  pinsLater = !!question && !isOpen();
  if (!question || pinsLater) return;
  for (const says of $("chat").querySelectorAll(".says")) says.style.minHeight = "";
  makeRoom();
  scrollTo({ top: scrollY + question.getBoundingClientRect().top - top() - OVER, behavior: still() ? "instant" : behavior });
  grew();
}

/** Makes the last answer tall enough for its question to be at the top. */
function makeRoom() {
  const answer = $("chat").lastElementChild;
  const question = asked();
  if (!question || !answer?.matches(".says")) return;
  answer.style.minHeight = "";
  const at = scrollY + question.getBoundingClientRect().top - top() - OVER;
  const lacks = at + page.clientHeight - page.scrollHeight;
  if (lacks > 0) answer.style.minHeight = `${answer.offsetHeight + lacks}px`;
}

/** There may be more of the chat than there was. */
function grew() {
  if (!isOpen()) return;
  const more = under();
  $("to-end").hidden = keepsUp || more < 40;
  if (keepsUp && more > 0) scrollBy(0, Math.ceil(more * 0.2));
}

$("to-end").addEventListener("click", () => {
  scrollBy({ top: under(), behavior: still() ? "instant" : "smooth" });
  // Once it's there.
  if (working) setTimeout(() => (keepsUp = !!working), 400);
});
for (const event of ["touchmove", "wheel"]) addEventListener(event, () => (keepsUp = false), { passive: true });
addEventListener("scroll", grew, { passive: true });

new ResizeObserver(() => {
  page.style.setProperty("--asker", `${$("asker").offsetHeight}px`);
  grew();
}).observe($("asker"));
// The keyboard comes and goes, and the phone is turned.
visualViewport?.addEventListener("resize", () => isOpen() && requestAnimationFrame(() => (makeRoom(), grew())));

// A finger on the chat puts the keyboard away.
$("chat").addEventListener("touchmove", () => $("question").blur(), { passive: true });

// ---- what was asked ----

function question(text, sent = []) {
  const chips = (sent ?? []).map(({ name, email, index, mime, size: bytes, picture }) => {
    if (email !== undefined) return fileButton(email, { name, mime, size: bytes }, index);
    const shown = picture && Object.assign(el("img"), { src: picture, alt: "" });
    return el("span", "file", shown || icon("clip"), el("span", "name", name));
  });
  return el("div", "question", ...chips, text && el("p", "", text));
}

// ---- files to ask about ----

let files = [];
let uploads = new Set();
/** Pictures bigger than this go smaller, as the models see no more of them. */
const PICTURE_BYTES = 1_500_000;
const PICTURE_EDGE = 2_000;
const MAX_BYTES = 40 * 1024 * 1024;

/** A photo as the server can read it: iPhones have kinds of their own. */
async function fitting(file) {
  const plain = /^image\/(?:jpeg|png|gif|webp)$/.test(file.type);
  if (!file.type.startsWith("image/") || (plain && file.size <= PICTURE_BYTES)) return file;
  try {
    const picture = await createImageBitmap(file);
    const by = Math.min(1, PICTURE_EDGE / Math.max(picture.width, picture.height));
    const canvas = Object.assign(el("canvas"), {
      width: Math.round(picture.width * by),
      height: Math.round(picture.height * by),
    });
    canvas.getContext("2d").drawImage(picture, 0, 0, canvas.width, canvas.height);
    picture.close();
    const smaller = await new Promise((done) => canvas.toBlob(done, "image/jpeg", 0.85));
    return smaller ? new File([smaller], file.name.replace(/\.[^.]*$/, "") + ".jpg", { type: smaller.type }) : file;
  } catch {
    // The server says it if it can't read it.
    return file;
  }
}

function attach(chosen) {
  for (const data of chosen) {
    if (data.size > MAX_BYTES) {
      problem(new Error(`${data.name} is too big. The assistant reads files up to 40 MB.`));
      continue;
    }
    const file = { kind: "upload", name: data.name || "Photo.jpg", size: data.size, data };
    if (data.type.startsWith("image/")) file.picture = URL.createObjectURL(data);
    files.push(file);
    bring(file);
  }
  showFiles();
}

/** Takes a file to the server. */
function bring(file) {
  file.failed = false;
  const going = fitting(file.data)
    .then((fits) => {
      file.name = fits.name || file.name;
      return upload(fits, (done) => file.note?.(`${Math.round(done * 100)}%`));
    })
    .then(
      (path) => {
        file.path = path;
        file.note?.(size(file.size));
      },
      (error) => {
        file.failed = true;
        file.note?.("Tap to try again");
        if (files.includes(file)) problem(error);
      },
    );
  uploads.add(going);
  going.finally(() => uploads.delete(going));
}

function showFiles() {
  $("asker-files").replaceChildren(
    ...files.map((file) => {
      const note = el("span", "quiet", file.path || file.kind === "email" ? size(file.size) : "0%");
      file.note = (text) => (note.textContent = text);
      if (file.failed) file.note("Tap to try again");
      const picture = file.picture && Object.assign(el("img"), { src: file.picture, alt: "" });
      const remove = el("button", "", icon("close"));
      remove.type = "button";
      remove.ariaLabel = `Remove ${file.name}`;
      remove.addEventListener("click", (e) => {
        e.stopPropagation();
        files = files.filter((other) => other !== file);
        showFiles();
      });
      const row = el("div", "file", picture || icon("clip"), el("span", "name", file.name), note, remove);
      row.addEventListener("click", () => file.failed && bring(file));
      return row;
    }),
  );
  $("asker-files").hidden = !files.length;
  showWorking();
}

acts($("asker-attach"), "click", async () => {
  const there = (about?.files ?? []).filter((f) => !files.some((had) => had.email === f.email && had.index === f.index));
  if (!there.length) return $("asker-pick").click();
  const chosen = await sheet("Ask about a file", [
    ...there.map((file) => ({ label: file.name || "Attachment", value: file, icon: "clip", detail: size(file.size) })),
    { label: "Another file or photo", value: "pick", icon: "camera" },
  ]);
  if (chosen === "pick") return $("asker-pick").click();
  if (!chosen) return;
  const { name, size: bytes, mime, email, index } = chosen;
  files.push({ kind: "email", name: name || "Attachment", size: bytes, mime, email, index });
  showFiles();
});
$("asker-pick").addEventListener("change", () => {
  attach($("asker-pick").files);
  $("asker-pick").value = "";
});
$("question").addEventListener("paste", (e) => {
  if (!e.clipboardData.files.length || e.clipboardData.getData("text/plain")) return;
  e.preventDefault();
  attach(e.clipboardData.files);
});

// ---- the chats there were ----

$("chat-new").addEventListener("click", () => {
  newChat();
  scrollTo(0, 0);
});

/** Goes back to the assistant, from the list of chats. */
let back;
export const onChat = (go) => (back = go);

export async function showChats() {
  const chats = await ask("GET", "/api/chats");
  if (!chats.length) {
    return $("chats").replaceChildren(el("div", "empty", icon("history"), el("p", "", "No chats yet")));
  }
  const slots = chats.map(({ id, title, updated }) => {
    const remove = el("button", "remove", icon("delete"));
    remove.ariaLabel = `Delete “${title}”`;
    const row = el("button", "mail", el("span", "said", el("span", "subject", title), el("span", "snippet", when(updated))));
    const slot = el("div", "slot", row, remove);
    slot.dataset.chat = id;
    acts(row, "click", async () => {
      await openChat(id);
      back();
    });
    acts(remove, "click", async () => {
      const sure = await sheet("Delete this chat?", [{ label: "Delete it", value: true, icon: "delete", danger: true }], { note: title });
      if (sure) await forget(slot);
    });
    return slot;
  });
  $("chats").replaceChildren(el("div", "card rows", ...slots));
}

async function forget(slot, side) {
  const { chat: id } = slot.dataset;
  await ask("DELETE", `/api/chats/${id}`);
  if (chat.id === id) newChat();
  await leave(slot, side);
  slot.remove();
  if (!$("chats").querySelector(".slot")) await showChats();
}

rowGestures($("chats"), {
  offers: () => [{ name: "delete", label: "Delete", icon: "delete" }],
  act: async (slot, action, side) => {
    try {
      await forget(slot, side);
      return true;
    } catch (error) {
      problem(error);
      return false;
    }
  },
  held: (slot) => slot.querySelector(".remove").click(),
});
