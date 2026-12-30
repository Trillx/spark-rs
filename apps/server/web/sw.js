// Shows notifications while the app is closed, and opens the app from its own
// copy when the server can't be reached.
const SHELL = "shell-14";
const FILES = [
  "/",
  "/app.js",
  "/common.js",
  "/gestures.js",
  "/sheet.js",
  "/later.js",
  "/actions.js",
  "/list.js",
  "/brief.js",
  "/reader.js",
  "/addresses.js",
  "/compose.js",
  "/polish.js",
  "/outbox.js",
  "/reminders.js",
  "/quiet.js",
  "/markdown.js",
  "/assistant.js",
  "/answer.js",
  "/words.js",
  "/provider.js",
  "/connections.js",
  "/invite.js",
  "/calendar.js",
  "/dates.js",
  "/event.js",
  "/plan.js",
  "/people.js",
  "/senders.js",
  "/templates.js",
  "/body.js",
  "/dark.js",
  "/app.css",
  "/app.webmanifest",
  "/icon.png",
];

addEventListener("install", (event) => {
  event.waitUntil(caches.open(SHELL).then((cache) => cache.addAll(FILES)).then(() => skipWaiting()));
});

addEventListener("activate", (event) => {
  const old = (names) => names.filter((name) => name !== SHELL).map((name) => caches.delete(name));
  event.waitUntil(Promise.all([clients.claim(), caches.keys().then((names) => Promise.all(old(names)))]));
});

addEventListener("fetch", (event) => {
  const { pathname } = new URL(event.request.url);
  if (event.request.method !== "GET" || !FILES.includes(pathname)) return;
  event.respondWith(
    fetch(event.request)
      .then(async (response) => {
        if (response.ok) await (await caches.open(SHELL)).put(pathname, response.clone());
        return response;
      })
      .catch(async () => (await caches.match(pathname)) ?? Response.error()),
  );
});

addEventListener("push", (event) => {
  const note = event.data.json();
  event.waitUntil(
    Promise.all([
      registration.showNotification(note.title, { body: note.body, tag: note.tag, icon: "/icon.png" }),
      typeof note.badge === "number" && navigator.setAppBadge?.(note.badge),
      // An app that's open shows the new mail.
      clients.matchAll({ type: "window" }).then((apps) => apps.forEach((app) => app.postMessage({}))),
    ]),
  );
});

// Opens what a notification is about.
addEventListener("notificationclick", (event) => {
  const { tag } = event.notification;
  const open = /^(?:(?:mail|draft|event)-\d+|scheduled|chat-\w+)$/.test(tag) ? `#${tag}` : "#";
  event.notification.close();
  event.waitUntil(
    clients.matchAll({ type: "window" }).then(([app]) => {
      if (!app) return clients.openWindow(`/${open}`);
      app.postMessage({ open });
      return app.focus();
    }),
  );
});
