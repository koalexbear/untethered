// A call's microphone, speakers and device lists in the browser, for
// src/desktop_call/web_audio.rs. Sound stays in the browser's own audio
// graph; Rust decides what is heard and how loud.
export function supported() {
    return !!(navigator.mediaDevices?.getUserMedia && globalThis.AudioContext && globalThis.AudioWorkletNode &&
        globalThis.RTCPeerConnection && (globalThis.RTCRtpScriptTransform ||
            globalThis.RTCRtpSender?.prototype.createEncodedStreams));
}

// One graph for as long as anything uses it.
let shared, users = 0;
async function graph() {
    users++;
    try {
        shared ??= (async () => {
            const context = new AudioContext({latencyHint: "interactive"});
            await context.audioWorklet.addModule(new URL("call-gate.js", document.baseURI));
            return context;
        })();
        const context = await shared;
        if (context.state !== "running") context.resume().catch(() => {});
        return context;
    } catch (error) {
        shared = undefined;
        users = 0;
        throw error;
    }
}
function done() {
    if (--users > 0 || !shared) return;
    users = 0;
    const last = shared;
    shared = undefined;
    last.then(context => context.close()).catch(() => {});
}

// The microphone: one outgoing track for the call, fed by whichever device
// is open, through the gate.
export class Microphone {
    constructor(context, level) {
        this.context = context;
        this.gate = new AudioWorkletNode(context, "call-gate", {
            numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1],
            channelCount: 1, channelCountMode: "explicit",
        });
        this.gate.port.onmessage = ({data}) => level(data.db, data.voice);
        this.sink = context.createMediaStreamDestination();
        this.sink.channelCount = 1;
        this.gate.connect(this.sink);
        this.turn = 0;
    }
    track() { return this.sink.stream.getAudioTracks()[0]; }
    // Resolves once the device is open, or false if it was closed meanwhile.
    async open(device, processing, ended) {
        this.shut();
        const turn = this.turn;
        const stream = await navigator.mediaDevices.getUserMedia({audio: {
            ...processing, channelCount: 1, ...(device ? {deviceId: {exact: device}} : {}),
        }});
        if (turn !== this.turn) {
            stream.getTracks().forEach(t => t.stop());
            return false;
        }
        this.stream = stream;
        stream.getAudioTracks()[0].onended = ended;
        this.input = this.context.createMediaStreamSource(stream);
        this.input.connect(this.gate);
        return true;
    }
    set(open, volume, threshold, pushToTalk) {
        this.gate.port.postMessage({open, volume, threshold: threshold ?? null, pushToTalk});
    }
    // Let the device go; the outgoing track stays, silent.
    shut() {
        this.turn++;
        this.input?.disconnect();
        this.stream?.getTracks().forEach(t => { t.onended = null; t.stop(); });
        this.input = this.stream = null;
    }
    // Hear it, for the mic test.
    monitor(speakers) { this.gate.connect(speakers.volume); }
    close() {
        if (this.closed) return;
        this.closed = true;
        this.shut();
        this.gate.disconnect();
        this.gate.port.onmessage = null;
        this.track().stop();
        done();
    }
}
export async function microphone(level) { return new Microphone(await graph(), level); }

// Everyone else, mixed by the browser.
export class Speakers {
    constructor(context) {
        this.context = context;
        this.volume = context.createGain();
        // Loud voices together flatten out instead of clipping.
        this.volume.connect(context.destination);
    }
    // True if this browser can play to a chosen device, or none was chosen.
    async route(device) {
        if (!this.context.setSinkId) return !device;
        await this.context.setSinkId(device || "");
        return true;
    }
    set(volume) { this.volume.gain.setTargetAtTime(volume, this.context.currentTime, 0.01); }
    play(track) { return new Voice(this, track); }
    close() {
        if (this.closed) return;
        this.closed = true;
        this.volume.disconnect();
        if (this.context.setSinkId && this.context.sinkId) this.context.setSinkId("").catch(() => {});
        done();
    }
}
export async function speakers() { return new Speakers(await graph()); }

// One remote track's sound.
export class Voice {
    constructor(speakers, track) {
        this.context = speakers.context;
        const stream = new MediaStream([track]);
        // Chromium decodes a remote track only while an element plays it.
        this.element = new Audio();
        this.element.srcObject = stream;
        this.element.muted = true;
        this.element.play().catch(() => {});
        this.gain = this.context.createGain();
        this.gain.gain.value = 0;
        this.source = this.context.createMediaStreamSource(stream);
        this.source.connect(this.gain).connect(speakers.volume);
    }
    set(volume) { this.gain.gain.setTargetAtTime(volume, this.context.currentTime, 0.01); }
    stop() {
        this.source.disconnect();
        this.gain.disconnect();
        this.element.srcObject = null;
    }
}

// The client's own sounds and its ring, apart from the call's graph: they can
// play through another device, and before there's a call.
let chimes, chiming = 0;
// Play 16-bit mono samples to the end, or with `loop` until stopped.
export class Sound {
    constructor(samples, rate, device, loop) {
        this.done = this.play(samples, rate, device, loop).catch(() => {});
    }
    async play(samples, rate, device, loop) {
        chimes ??= new AudioContext();
        chiming++;
        try {
            if (chimes.setSinkId) await chimes.setSinkId(device || "").catch(() => {});
            // Until the page has been clicked, browsers play nothing. A ring
            // starts as soon as it may; any other sound would be too late.
            const allowed = chimes.resume();
            if (!loop) await Promise.race([allowed, new Promise(r => setTimeout(r, 300))]);
            else await Promise.race([allowed, new Promise(r => { this.stopped = r; })]);
            if (this.over || chimes.state !== "running") return;
            const buffer = chimes.createBuffer(1, samples.length, rate);
            buffer.copyToChannel(Float32Array.from(samples, s => s / 32768), 0);
            const source = new AudioBufferSourceNode(chimes, {buffer, loop});
            source.connect(chimes.destination);
            await new Promise(resolve => {
                source.onended = resolve;
                this.stopped = () => { source.stop(); resolve(); };
                source.start();
            });
        } finally {
            if (--chiming === 0) chimes.suspend().catch(() => {});
        }
    }
    finished() { return this.done; }
    stop() {
        this.over = true;
        this.stopped?.();
    }
}

// What a share's picker gave for sound, or any track, as it is.
export function ended(track) {
    return track.readyState === "ended" ? Promise.resolve()
        : new Promise(resolve => track.addEventListener("ended", resolve, {once: true}));
}

// [kind, id, label] of every microphone, speaker and camera. Browsers name
// them only once the page may use one.
export async function devices() {
    const found = await navigator.mediaDevices.enumerateDevices();
    const counts = {};
    return found.filter(d => d.deviceId && d.deviceId !== "default" && d.deviceId !== "communications")
        .filter(d => d.kind !== "audiooutput" || "setSinkId" in AudioContext.prototype)
        .map(d => {
            const n = counts[d.kind] = (counts[d.kind] ?? 0) + 1;
            const name = {audioinput: "Microphone", audiooutput: "Speaker", videoinput: "Camera"}[d.kind];
            return [d.kind, d.deviceId, d.label || `${name} ${n}`];
        });
}
