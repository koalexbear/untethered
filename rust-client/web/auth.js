// The worker owns the SDK session and receives the same-origin callback.
// Each request uses its own channel, keyed by OAuth state or an SSO nonce.
const active = new Map();

export function browser_redirect() {
    return new URL("./auth-callback.html", globalThis.location.href).href;
}

export function sso_nonce() {
    return globalThis.crypto.randomUUID();
}

export function await_browser_login(url, state) {
    return new Promise((resolve, reject) => {
        const channel = new BroadcastChannel("untethered-auth:" + state);
        const finish = (result) => {
            clearTimeout(timer);
            channel.close();
            active.delete(state);
            globalThis.postMessage({browserLogin: {state}});
            if (typeof result === "string") resolve(result);
            else reject(new Error("Browser sign-in cancelled"));
        };
        const timer = setTimeout(() => finish(null), 15 * 60 * 1000);
        active.set(state, () => finish(null));
        channel.onmessage = ({data}) => {
            if (typeof data === "string") finish(data);
        };
        globalThis.postMessage({browserLogin: {url, state}});
    });
}

export function cancel_browser_login(state) {
    active.get(state)?.();
}

// Called only for messages received directly from this tab's engine worker.
export function show_browser_login(data) {
    const dialog = document.getElementById("browser-login");
    if (!dialog || typeof data.state !== "string") return;
    if (!data.url) {
        if (dialog.dataset.state === data.state) dialog.close();
        return;
    }
    const url = new URL(data.url);
    if (url.protocol !== "https:" && url.protocol !== "http:") return;
    const link = dialog.querySelector("a");
    dialog.dataset.state = data.state;
    link.href = url.href;
    link.onclick = () => dialog.close();
    if (!dialog.open) dialog.show();
}
