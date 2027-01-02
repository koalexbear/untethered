// Open-tab alerts use the engine's decrypted events and Matrix push rules.
let openRoom, deliveryFailed;
let pendingRoom;
export function install_alerts(open, failed) {
    openRoom = open; deliveryFailed = failed;
    const clicked = (room, token, event) => {
        const state = saved();
        if (!state?.enabled || state.token !== token || typeof room !== "string") return;
        const target = typeof event === "string" && event.startsWith("$") ? event : undefined;
        pendingRoom = {user: state.user, room, event: target};
        openRoom(state.user, room, target);
    };
    navigator.serviceWorker?.addEventListener("message", e => {
        if (e.source?.scriptURL === new URL("push-worker.js", document.baseURI).href)
            clicked(e.data?.pushRoom, e.data?.token, e.data?.pushEvent);
    });
    const params = new URLSearchParams(location.hash.slice(1));
    if (params.has("pushRoom")) {
        history.replaceState(null, "", location.pathname + location.search);
        clicked(params.get("pushRoom"), params.get("token"), params.get("pushEvent"));
    }
}
export function permission() {
    return window.isSecureContext && typeof window.Notification === "function"
        ? Notification.permission : "unavailable";
}
export function request() {
    return permission() === "default" ? Notification.requestPermission() : Promise.resolve(permission());
}
export function show(user, room, event, title, body, silent) {
    const notify = () => {
        const n = new Notification(title, {body, silent, tag: `untethered:${user}:${event}`});
        n.onerror = () => deliveryFailed?.();
        n.onclick = () => {
            window.focus();
            openRoom?.(user, room, event);
            n.close();
        };
    };
    const state = saved();
    if (!state?.enabled || state.user !== user) return notify();
    const epoch = generation;
    (async () => {
        const cache = await caches.open(storageKey());
        const recent = await (await cache.match(new URL("push-recent", scope())))?.json();
        if (generation === epoch && !(recent?.token === state.token && recent.ids.includes(event))) notify();
    })().catch(() => deliveryFailed?.());
}

// An incoming call, until the returned notice is closed.
export function ring(user, room, event, title, body) {
    const n = new Notification(title, {body, silent: true, requireInteraction: true, tag: `untethered-ring:${event}`});
    n.onclick = () => {
        window.focus();
        openRoom?.(user, room, undefined);
        n.close();
    };
    return n;
}

const appId = "io.github.koalexbear.untethered.web";
function scope() { return new URL("./", document.baseURI).href; }
function storageKey() { return "untethered-push:" + scope(); }
function saved() {
    try { return JSON.parse(localStorage.getItem(storageKey())); } catch { return null; }
}
function config() {
    const meta = name => document.querySelector(`meta[name="untethered-push-${name}"]`)?.content.trim();
    const url = meta("url"), key = meta("key");
    if (!url || !key || !globalThis.PushManager || !navigator.serviceWorker || !navigator.locks) return null;
    try {
        const endpoint = new URL(url);
        const bytes = Uint8Array.from(atob(key.replace(/-/g, "+").replace(/_/g, "/")), c => c.charCodeAt(0));
        const local = ["127.0.0.1", "[::1]", "localhost"].includes(endpoint.hostname);
        if ((endpoint.protocol === "https:" || (local && endpoint.protocol === "http:")) &&
            !endpoint.username && !endpoint.password && endpoint.pathname === "/_matrix/push/v1/notify" &&
            bytes.length === 65 && bytes[0] === 4)
            return {url, bytes};
    } catch {}
    return null;
}
export function push_available() { return !!config(); }
export function push_enabled(user) {
    const state = saved();
    return !!state?.enabled && state.user === user;
}
export function push_owner() { return saved()?.user; }
export function pending_push_room(user) {
    return pendingRoom?.user === user ? pendingRoom.room : undefined;
}
export function pending_push_event(user) {
    return pendingRoom?.user === user ? pendingRoom.event : undefined;
}
export function opened_push_room() { pendingRoom = null; }

// Browser subscription operations and homeserver writes are serialized across
// tabs. The worker's binding is the local delivery gate, including for pushes
// already in flight when notifications are disabled.
async function disconnect(state, register) {
    const cache = await caches.open(storageKey());
    await cache.delete(new URL("push-binding", scope()).href);
    await cache.delete(new URL("push-recent", scope()).href);
    const reg = await navigator.serviceWorker.getRegistration(scope());
    if (reg?.scope === scope()) {
        const sub = await reg.pushManager.getSubscription();
        if (sub) await sub.unsubscribe();
        for (const n of await reg.getNotifications()) n.close();
    }
    if (state && register) await register(JSON.stringify({app_id: appId, pushkey: state.pushkey, kind: null}));
    localStorage.removeItem(storageKey());
}

let generation = 0;
export function forget_push() {
    generation++;
    pendingRoom = null;
    if (saved() && navigator.locks)
        navigator.locks.request(storageKey(), () => disconnect(null, null)).catch(() => {});
}

export async function configure_push(user, enable, register) {
    const epoch = generation;
    await navigator.locks.request(storageKey(), async () => {
        if (epoch !== generation) throw new Error("Session changed");
        let state = saved();
        if (!enable || (state && (state.user !== user || !state.enabled))) {
            if (state) localStorage.setItem(storageKey(), JSON.stringify({...state, enabled: false}));
            await disconnect(state, state?.user === user ? register : null);
            if (!enable) return;
            state = null;
        }
        const cfg = config();
        if (!cfg || permission() !== "granted") throw new Error("Push unavailable");
        await navigator.serviceWorker.register(new URL("push-worker.js", scope()), {scope: scope()});
        const reg = await navigator.serviceWorker.ready;
        let sub = await reg.pushManager.getSubscription();
        const oldKey = sub && new Uint8Array(sub.options.applicationServerKey);
        if (oldKey && (oldKey.length !== cfg.bytes.length || !cfg.bytes.every((v, i) => oldKey[i] === v))) {
            await disconnect(state, register);
            state = null;
            sub = null;
        }
        sub ??= await reg.pushManager.subscribe({userVisibleOnly: true, applicationServerKey: cfg.bytes});
        const {endpoint, keys} = sub.toJSON();
        const token = state?.enabled ? state.token : crypto.randomUUID();
        if (epoch !== generation) { await sub.unsubscribe(); throw new Error("Session changed"); }
        if (state && state.pushkey !== keys.p256dh) {
            await register(JSON.stringify({kind: null, app_id: appId, pushkey: state.pushkey}));
        }
        // Journal the new key before the network write. A tab closed between
        // Matrix accepting it and local activation can remove it on restart.
        if (!state?.enabled || state.pushkey !== keys.p256dh) {
            localStorage.setItem(storageKey(), JSON.stringify({user, token, pushkey: keys.p256dh, enabled: false}));
        }
        await register(JSON.stringify({
            kind: "http", app_id: appId, app_display_name: "Yapwing", device_display_name: "Web browser",
            append: true, lang: navigator.language, pushkey: keys.p256dh,
            data: {url: cfg.url, format: "event_id_only", endpoint, auth: keys.auth,
                events_only: true, default_payload: {untethered_token: token}},
        }));
        if (epoch !== generation) { await sub.unsubscribe(); throw new Error("Session changed"); }
        const next = {user, token, enabled: true, pushkey: keys.p256dh};
        const cache = await caches.open(storageKey());
        await cache.put(new URL("push-binding", scope()).href, new Response(JSON.stringify({user, token})));
        localStorage.setItem(storageKey(), JSON.stringify(next));
    });
}
