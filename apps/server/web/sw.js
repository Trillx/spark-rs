// Shows notifications while the app is closed, and opens the app from its own
// copy when the server can't be reached.
const SHELL = "shell-1";
const FILES = ["/", "/app.js", "/app.css", "/app.webmanifest", "/icon.png"];

addEventListener("install", (event) => {
  event.waitUntil(caches.open(SHELL).then((cache) => cache.addAll(FILES)).then(() => skipWaiting()));
});

addEventListener("activate", (event) => {
  event.waitUntil(clients.claim());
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
    registration.showNotification(note.title, { body: note.body, tag: note.tag, icon: "/icon.png" }),
  );
});

addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil(
    clients
      .matchAll({ type: "window" })
      .then(([open]) => (open ? open.focus() : clients.openWindow("/"))),
  );
});
