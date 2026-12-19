// No Matrix token, message content or room keys in this worker. The gateway
// sends event IDs after the homeserver evaluates the account's push rules.
const scope = self.registration.scope;
const binding = new URL("push-binding", scope).href;
const cacheName = "untethered-push:" + scope;
async function current() {
    const cache = await caches.open(cacheName);
    return (await cache.match(binding))?.json();
}
// A reconnecting page can receive the same event from sync immediately
// after a push opens it. Keep only recent IDs, never message content.
async function remember(state, event) {
    const cache = await caches.open(cacheName);
    const recent = new URL("push-recent", scope).href;
    const previous = await (await cache.match(recent))?.json();
    const ids = previous?.token === state.token ? previous.ids : [];
    if (ids.includes(event)) return false;
    await cache.put(recent, new Response(JSON.stringify({token: state.token, ids: [...ids.slice(-63), event]})));
    return true;
}
async function windows() {
    const pages = await clients.matchAll({type: "window", includeUncontrolled: true});
    return pages.filter(page => {
        const url = new URL(page.url);
        return url.origin + url.pathname === scope || url.origin + url.pathname === scope + "index.html";
    });
}
self.addEventListener("activate", e => e.waitUntil(clients.claim()));
self.addEventListener("push", e => {
    e.waitUntil(navigator.locks.request(cacheName, async () => {
        const state = await current();
        if (!state || !e.data) return;
        const payload = e.data.json();
        const {room_id: room, event_id: event} = payload;
        if (state.token !== payload.untethered_token || typeof room !== "string" ||
            !room.startsWith("!") || typeof event !== "string" || !event.startsWith("$")) return;
        // An open client already evaluates rules against decrypted messages.
        if ((await windows()).length) return;
        if (!await remember(state, event)) return;
        await self.registration.showNotification("Yapwing", {
            body: "New activity in a room", tag: `untethered:${state.user}:${event}`,
            data: {token: state.token, room, event},
        });
    }));
});
self.addEventListener("notificationclick", e => {
    const target = e.notification.data;
    e.notification.close();
    e.waitUntil((async () => {
        const state = await current();
        if (!target || !state || target.token !== state.token) return;
        const click = {pushRoom: target.room, token: state.token};
        // Existing notifications may predate event-specific navigation.
        if (target.event) click.pushEvent = target.event;
        const [page] = await windows();
        if (page) {
            await page.focus();
            page.postMessage(click);
        } else {
            const url = new URL(scope);
            url.hash = new URLSearchParams(click);
            await clients.openWindow(url.href);
        }
    })());
});
