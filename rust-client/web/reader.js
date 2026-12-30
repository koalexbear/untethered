// The engine worker imports the module too. Touch the DOM only on the page.
const el = name => document.getElementById("reader-" + name);
let dispatch, state, moveToChat = false;
let previousRoomList, previousMessages, previousVerification;

export async function fallbackFont(file) {
    const response = await fetch(new URL("web-fonts/" + file, document.baseURI));
    if (!response.ok) throw new Error("Unable to load fallback font");
    return new Uint8Array(await response.arrayBuffer());
}

export function active() {
    return document.getElementById("reader")?.classList.contains("active") ?? false;
}

function enable(on) {
    const reader = document.getElementById("reader");
    if (active() === on) return;
    reader.classList.toggle("active", on);
    if (on) dispatch("activate");
    el("open").setAttribute("aria-expanded", String(on));
    const canvas = document.querySelector("canvas");
    if (canvas) {
        canvas.inert = on;
        if (!on) canvas.focus();
    }
}

export function installReader(send) {
    dispatch = (action, data = {}) => send(JSON.stringify({action, ...data}));
    el("open").onclick = () => {
        enable(true);
        (el("login").hidden ? el("query") : el("server")).focus();
    };
    const reader = document.getElementById("reader");
    reader.addEventListener("focusin", () => { if (!active()) enable(true); });
    // The canvas takes every key, Tab included. Hear this one before it does,
    // so the keyboard can always get back here.
    document.addEventListener("keydown", event => {
        if (event.key !== "F6" || active() || document.querySelector("dialog:modal")) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        el("open").focus();
    }, true);
    reader.addEventListener("keydown", event => event.stopPropagation());
    el("close").onclick = () => enable(false);
    el("signin").onclick = () => dispatch("signin");
    el("preview").onclick = () => dispatch("preview");
    el("server").oninput = () => dispatch("server", {value: el("server").value});
    el("sso").onclick = () => dispatch("browser");
    el("cancel").onclick = () => dispatch("cancel");
    el("login").onsubmit = event => {
        event.preventDefault();
        dispatch("login", {server: el("server").value, user: el("user").value, password: el("password").value});
        el("password").value = "";
    };
    el("logout").onclick = () => {
        if (confirm("Sign out of Yapwing on this device?")) dispatch("logout", {account: state.account});
    };
    el("query").oninput = filterRooms;
    el("back").onclick = () => { moveToChat = true; dispatch("back", destination()); };
    el("more").onclick = () => dispatch("more", destination());
    el("read").onclick = () => dispatch("read", {...destination(), event: state.read});
    el("compose").onclick = () => el("body").focus();
    el("body").oninput = () => dispatch("draft", {...destination(), value: el("body").value});
    el("send").onsubmit = event => {
        event.preventDefault();
        dispatch("send", {...destination(), value: el("body").value});
    };
}

function destination() {
    return {account: state.account, room: state.room, thread: state.thread};
}

function filterRooms() {
    const query = el("query").value.toLocaleLowerCase();
    for (const row of el("rooms").children) row.hidden = !row.textContent.toLocaleLowerCase().includes(query);
}

function actionButton(label, click) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.onclick = click;
    return button;
}

// Keep existing nodes and keyboard focus on sync. In particular a live
// message must not cause a screen reader to announce the whole log again.
function reconcile(list, items, make) {
    const keys = items.map(item => JSON.stringify(item));
    const kept = new Set(keys);
    // Take stale rows out first. Moving the rows after one would announce
    // them again and drop the focus from them.
    for (const row of Array.from(list.children)) if (!kept.has(row.dataset.key)) row.remove();
    const old = new Map(Array.from(list.children, node => [node.dataset.key, node]));
    let cursor = list.firstChild;
    for (const [at, item] of items.entries()) {
        const key = keys[at];
        let row = old.get(key);
        if (!row) {
            row = make(item);
            row.dataset.key = key;
        }
        old.delete(key);
        if (row !== cursor) list.insertBefore(row, cursor);
        cursor = row.nextSibling;
    }
    while (cursor) {
        const next = cursor.nextSibling;
        cursor.remove();
        cursor = next;
    }
}

// Another device can ask to be verified at any time.
function renderVerification(prompt) {
    const next = JSON.stringify(prompt ?? null);
    if (next === previousVerification) return;
    previousVerification = next;
    const answers = el("verify-answers");
    const focused = answers.contains(document.activeElement);
    el("verify").hidden = !prompt;
    el("verify-title").textContent = prompt?.title ?? "";
    el("verify-body").textContent = prompt?.body ?? "";
    answers.replaceChildren(...(prompt?.answers ?? []).map(([label, answer]) =>
        actionButton(label, () => dispatch("verify", {answer}))));
    // The buttons change at each step. Keep someone answering in the prompt,
    // but on its heading: Enter pressed twice mustn't answer the next step.
    if (focused) el(prompt ? "verify-title" : "close").focus();
}

export function renderReader(json) {
    if (!dispatch) return;
    const next = JSON.parse(json);
    const changed = !state || state.account !== next.account || state.room !== next.room || state.thread !== next.thread;
    const screenChanged = state?.screen !== next.screen;
    state = next;
    el("login").hidden = state.screen !== "login";
    el("home").hidden = state.screen !== "chat";
    if (el("status").textContent !== state.status) el("status").textContent = state.status;
    renderVerification(state.verification);
    if (screenChanged || changed) {
        el("password").value = "";
        el("body").value = "";
        if (screenChanged) el("query").value = "";
        if (state.screen !== "login") el("user").value = "";
    }
    if (state.screen !== "chat") {
        el("messages").replaceChildren();
        el("rooms").replaceChildren();
        previousRoomList = previousMessages = undefined;
        if (state.screen === "login") {
            el("sso").hidden = !state.browser;
            el("cancel").hidden = !state.waiting;
            el("submit").disabled = state.busy;
            if (document.activeElement !== el("server")) el("server").value = state.server;
            if (screenChanged && active()) el("server").focus();
        }
        return;
    }
    el("signin").hidden = !!state.account;
    el("logout").hidden = !state.account;
    const rooms = JSON.stringify(state.rooms);
    if (rooms !== previousRoomList) {
        reconcile(el("rooms"), state.rooms, ([room, title]) => {
            const row = document.createElement("li");
            row.append(actionButton(title, () => {
                moveToChat = true;
                dispatch("open", {account: state.account, room});
            }));
            return row;
        });
        previousRoomList = rooms;
        filterRooms();
    }
    for (let i = 0; i < state.rooms.length; i++) {
        el("rooms").children[i].firstChild.setAttribute("aria-current", String(state.rooms[i][0] === state.room));
    }
    el("chat").hidden = !state.room;
    const label = (state.thread ? "Thread in " : "") + state.title;
    el("heading").textContent = label;
    el("back").hidden = !state.thread;
    el("read").hidden = !state.read;
    el("read").textContent = state.thread ? "Mark thread read" : "Mark room read";
    el("more").hidden = !state.more;
    const messages = JSON.stringify(state.messages);
    if (messages !== previousMessages || changed) {
        if (changed) el("messages").replaceChildren();
        reconcile(el("messages"), state.messages, ([id, sender, body, time, replies, notice, sending]) => {
            const li = document.createElement("li");
            const author = document.createElement("strong");
            author.textContent = sender;
            const sent = " · " + new Date(time).toLocaleString();
            // The app's own words come before the text, or before the name
            // when nothing else is left: no sender can write there.
            if (notice) li.append(body + " · ", author, sent);
            else li.append(author, sent + (sending ? " · " + sending : "") + "\n" + body);
            if (replies) li.append(document.createElement("br"), actionButton(`Open thread · ${replies} replies`, () => {
                moveToChat = true;
                dispatch("thread", {...destination(), root: id});
            }));
            return li;
        });
        previousMessages = messages;
    }
    el("destination").textContent = state.thread ? "Reply in thread" : "Message " + state.title;
    el("send").hidden = el("compose").hidden = !state.writable;
    el("send").querySelector("button").disabled = state.busy;
    // Rust keeps a thread reply's text until it's sent, and takes no more.
    const unlocked = el("body").readOnly && !state.sending;
    el("body").readOnly = state.sending;
    // A sync update can race a keystroke on its way to Rust.
    if (changed || unlocked || document.activeElement !== el("body")) {
        if (el("body").value !== state.draft) el("body").value = state.draft;
    }
    if (active() && (moveToChat || screenChanged)) {
        (state.room ? el("heading") : el("query")).focus();
    }
    moveToChat = false;
}
