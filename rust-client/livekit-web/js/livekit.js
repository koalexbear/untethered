// The browser half of livekit-web: LiveKit's own browser library behind the
// few calls src/ makes. The library and its encryption worker are loaded from
// beside the page when a call starts, not with the page.
let library;
function client() {
    library ??= import(new URL("livekit-client.js", document.baseURI).href)
        .catch(error => { library = undefined; throw error; });
    return library;
}
export async function load() { await client(); }

// Every sender's keys for one call, as MatrixRTC hands them out: raw bytes
// that the cryptor stretches with HKDF. A call's rooms share them.
export class Keys {
    constructor(ratchetWindow, ring) {
        this.options = {ratchetWindowSize: ratchetWindow, keyringSize: ring};
        this.held = new Map();
        this.current = new Map();
        this.rooms = new Set();
    }
    set(identity, index, bytes) {
        const material = crypto.subtle.importKey("raw", bytes, "HKDF", false, ["deriveBits", "deriveKey"]);
        let keys = this.held.get(identity);
        if (!keys) this.held.set(identity, keys = new Map());
        keys.delete(index);
        keys.set(index, material);
        this.current.set(identity, index);
        for (const room of this.rooms) room.give(identity, index, material);
    }
    // Encrypt with a key `identity` already has.
    select(identity, index) {
        const material = this.held.get(identity)?.get(index);
        if (!material) return false;
        if (this.current.get(identity) !== index) {
            this.held.get(identity).delete(index);
            this.held.get(identity).set(index, material);
            this.current.set(identity, index);
            for (const room of this.rooms) room.give(identity, index, material);
        }
        return true;
    }
    selected(identity) { return this.current.get(identity) ?? -1; }
}

// LiveKit takes the newest key it's given as the sender's current one, so
// they go in the order they came in, each once the browser has imported it.
function provider(lk, keys) {
    class Provider extends lk.BaseKeyProvider {
        constructor() {
            super(keys.options);
            this.last = Promise.resolve();
            for (const [identity, held] of keys.held)
                for (const [index, material] of held) this.give(identity, index, material);
            keys.rooms.add(this);
        }
        give(identity, index, material) {
            this.last = this.last.then(async () => this.onSetEncryptionKey(await material, identity, index));
        }
    }
    return new Provider();
}

const CHANGES = ["participantActive", "trackPublished", "trackUnpublished", "trackUnsubscribed",
    "trackMuted", "trackUnmuted", "activeSpeakersChanged", "trackSubscriptionFailed",
    "trackSubscriptionStatusChanged", "participantEncryptionStatusChanged", "trackStreamStateChanged"];

const left = new WeakMap();

// One connection to an SFU. `tell(what, a, b, c)` gets what happens in it.
class Link {
    constructor(lk, keys, dynacast, tell) {
        this.tell = tell;
        this.lk = lk;
        this.keys = keys;
        this.worker = new Worker(new URL("livekit-client-e2ee-worker.js", document.baseURI), {type: "module"});
        this.provider = provider(lk, keys);
        this.room = new lk.Room({
            // Rust decides what flows and at which size (desktop_call/room_video.rs).
            adaptiveStream: false,
            dynacast,
            stopLocalTrackOnUnpublish: false,
            encryption: {keyProvider: this.provider, worker: this.worker},
        });
        this.sent = new WeakMap();
        const on = (name, run) => this.room.on(name, run);
        for (const name of CHANGES) on(name, () => this.tell("changed"));
        on("trackSubscribed", (track, publication, participant) => this.tell("subscribed", publication, participant));
        on("participantConnected", p => this.tell("joined", p));
        on("participantDisconnected", (p, reason) => { left.set(p, reason); this.tell("left", p); });
        on("dataReceived", (payload, participant, _kind, topic) => this.tell("data", payload, participant, topic));
        on("reconnecting", () => this.tell("reconnecting"));
        on("reconnected", () => this.tell("reconnected"));
        on("disconnected", () => { this.end(); this.tell("disconnected"); });
        // A full reconnect publishes our tracks again under new IDs.
        on("localTrackPublished", publication => {
            if (!publication.track) return;
            const before = this.sent.get(publication.track);
            this.sent.set(publication.track, publication.trackSid);
            if (before && before !== publication.trackSid) this.tell("republished", publication, before);
        });
    }
    // Free the worker, which the library leaves running.
    end() {
        if (!this.worker) return;
        this.keys.rooms.delete(this.provider);
        this.worker.terminate();
        this.worker = null;
    }
    // Rust stops listening: what it was told through is gone.
    hush() { this.tell = () => {}; }
    async close() {
        try { await this.room.disconnect(true); } finally { this.end(); }
    }
    encrypted() { return this.room.isE2EEEnabled === true; }
    encrypts_data() { return this.room.engine?.e2eeManager?.isDataChannelEncryptionEnabled === true; }
    async publish(media, kind, muted, options) {
        const Track = kind === "audio" ? this.lk.LocalAudioTrack : this.lk.LocalVideoTrack;
        const track = new Track(media, undefined, true);
        // Before it's published, so the SFU never learns of it as unmuted.
        if (muted) await track.mute();
        const {layers, ...rest} = options;
        if (layers) rest.videoSimulcastLayers = layers.map(l =>
            new this.lk.VideoPreset(l.width, l.height, l.maxBitrate, l.maxFramerate));
        return this.room.localParticipant.publishTrack(track, rest);
    }
    async unpublish(sid) {
        const local = this.room.localParticipant;
        const track = [...local.trackPublications.values()].find(p => p.trackSid === sid)?.track;
        if (track) await local.unpublishTrack(track, false);
    }
    send(payload, reliable, topic, destinationIdentities) {
        return this.room.localParticipant.publishData(payload, {
            reliable, topic,
            ...(destinationIdentities.length ? {destinationIdentities} : {}),
        });
    }
    // Both peer connections' reports, as JSON.
    async stats() {
        const transports = this.room.engine?.pcManager;
        const read = async pc => [...(await pc?.getStats() ?? new Map()).values()];
        return JSON.stringify(await Promise.all([read(transports?.publisher), read(transports?.subscriber)]));
    }
}

export async function connect(url, token, keys, autoSubscribe, dynacast, pending, tell) {
    const lk = await client();
    // Given up on while the library loaded.
    if (pending.cancelled) throw new Error("cancelled");
    const link = new Link(lk, keys, dynacast, tell);
    pending.link = link;
    try {
        await link.room.setE2EEEnabled(true);
        // As LiveKit's Rust library waits. The 15 s this one would wait for a
        // server that doesn't answer keep a call silent long after its
        // network is back.
        await link.room.connect(url, token, {autoSubscribe, websocketTimeout: 5000});
        if (pending.cancelled) throw new Error("cancelled");
        return link;
    } catch (error) {
        link.hush();
        await link.close().catch(() => {});
        throw error;
    }
}
export function give_up(pending) {
    pending.cancelled = true;
    pending.link?.hush();
    pending.link?.close().catch(() => {});
}

export function publications(participant) { return [...participant.trackPublications.values()]; }
export function others(link) { return [...link.room.remoteParticipants.values()]; }
// Why a participant left, as LiveKit's protocol numbers it.
export function why_left(participant) { return left.get(participant) ?? 0; }
export function mute(publication, muted) {
    const done = muted ? publication.mute() : publication.unmute();
    done?.catch(() => {});
}
export function replace(publication, media) { return publication.track?.replaceTrack(media, true); }
