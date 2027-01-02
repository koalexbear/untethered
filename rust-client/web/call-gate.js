// A call's microphone on the browser's audio thread: its volume, its level
// and the voice-activity gate. The page's thread also draws the window, so
// audio that waited for it would stutter. The gate's rules and numbers are
// desktop_call/voice.rs's, for what the desktop does in Rust.
const QUIET = -100, HANGOVER = 20, AUTO_MARGIN = 12, AUTO_MIN = -60;
const FLOOR_START = -60, FLOOR_FALL = 0.25, FLOOR_RISE = 0.05;

class Gate extends AudioWorkletProcessor {
    constructor() {
        super();
        // 10 ms, whatever the browser's rate.
        this.size = Math.round(sampleRate / 100);
        this.frame = new Float32Array(this.size);
        this.filled = 0;
        // What's ready to play out, behind what comes in by one frame.
        this.out = new Float32Array(this.size * 4);
        this.read = this.ready = 0;
        this.settings = {open: false, volume: 1, threshold: null, pushToTalk: false};
        this.restart();
        this.port.onmessage = ({data}) => {
            if (data.open && !this.settings.open) this.restart();
            this.settings = data;
        };
    }
    restart() {
        this.floor = FLOOR_START;
        this.hold = 0;
        this.sent = false;
        this.meter = QUIET;
        this.voice = false;
        this.frames = 0;
    }
    // Whether a frame this loud is voice, counting the hangover.
    decide(db) {
        const threshold = this.settings.threshold;
        const above = threshold !== null && threshold <= QUIET ||
            db >= (threshold ?? Math.max(this.floor + AUTO_MARGIN, AUTO_MIN));
        this.floor = db < this.floor
            ? Math.max(this.floor - FLOOR_FALL * (this.floor - db), db)
            : Math.min(this.floor + FLOOR_RISE, db);
        if (above) this.hold = HANGOVER;
        else if (this.hold > 0) this.hold--;
        else return false;
        return true;
    }
    finish() {
        const frame = this.frame, n = this.size;
        let power = 0;
        for (let i = 0; i < n; i++) {
            const sample = Math.max(-1, Math.min(1, frame[i] * this.settings.volume));
            frame[i] = sample;
            power += sample * sample;
        }
        const db = Math.max(10 * Math.log10(power / n), QUIET);
        const voice = this.decide(db);
        const send = this.settings.open && (voice || this.settings.pushToTalk);
        // Ramp where the gate opens or closes, so the edge doesn't click.
        for (let i = 0; i < n; i++)
            frame[i] *= send ? (this.sent ? 1 : i / n) : (this.sent ? (n - i) / n : 0);
        this.sent = send;
        this.meter = Math.max(db, this.meter - 0.3);
        // The meter redraws at 20 Hz; who's speaking shows at once.
        if (this.settings.open && (voice !== this.voice || ++this.frames >= 5)) {
            this.frames = 0;
            this.voice = voice;
            this.port.postMessage({db: this.meter, voice});
        }
        for (let i = 0; i < n; i++) this.out[(this.read + this.ready + i) % this.out.length] = frame[i];
        this.ready = Math.min(this.ready + n, this.out.length);
    }
    process([input], [output]) {
        const from = input[0], to = output[0];
        for (let i = 0; i < to.length; i++) {
            this.frame[this.filled++] = from ? from[i] : 0;
            if (this.filled === this.size) {
                this.finish();
                this.filled = 0;
            }
            if (this.ready > 0) {
                to[i] = this.out[this.read];
                this.read = (this.read + 1) % this.out.length;
                this.ready--;
            } else to[i] = 0;
        }
        for (let c = 1; c < output.length; c++) output[c].set(to);
        return true;
    }
}
registerProcessor("call-gate", Gate);
