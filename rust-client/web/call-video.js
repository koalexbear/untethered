// A call's cameras, screens and pictures in the browser, for
// src/desktop_call/room_video/web.rs.

// Why a camera or screen didn't open: "denied", "missing", or the browser's
// other reasons as "failed". Its own text stays out of the window.
function why(error) {
    if (["NotAllowedError", "SecurityError", "AbortError"].includes(error?.name)) return "denied";
    if (["NotFoundError", "OverconstrainedError"].includes(error?.name)) return "missing";
    return "failed";
}

// What's being sent: one video track, and a share's sound if it came with any.
export class Capture {
    constructor(stream, screen) {
        this.stream = stream;
        this.video = stream.getVideoTracks()[0];
        if (screen) this.video.contentHint = "detail";
        this.ended = new Promise(resolve => { this.video.onended = resolve; });
    }
    track() { return this.video; }
    sound() { return this.stream.getAudioTracks()[0]; }
    async resize(width, height, fps) {
        await this.video.applyConstraints({width: {max: width}, height: {max: height}, frameRate: {max: fps}});
    }
    finished() { return this.ended; }
    close() {
        this.video.onended = null;
        this.stream.getTracks().forEach(t => t.stop());
    }
}
export async function camera(device, width, height, fps) {
    try {
        return new Capture(await navigator.mediaDevices.getUserMedia({video: {
            width: {ideal: width}, height: {ideal: height}, frameRate: {ideal: fps, max: fps},
            ...(device ? {deviceId: {exact: device}} : {}),
        }}), false);
    } catch (error) { throw why(error); }
}
export function can_share() { return !!navigator.mediaDevices?.getDisplayMedia; }
export async function screen(width, height, fps, sound) {
    try {
        return new Capture(await navigator.mediaDevices.getDisplayMedia({
            video: {width: {max: width}, height: {max: height}, frameRate: {max: fps}},
            // What you hear of the call doesn't belong in the share, where the
            // browser can leave it out; and your own share stays audible.
            audio: sound && {restrictOwnAudio: true, suppressLocalAudioPlayback: false,
                echoCancellation: false, noiseSuppression: false, autoGainControl: false},
            systemAudio: sound ? "include" : "exclude",
            selfBrowserSurface: "exclude", surfaceSwitching: "include",
        }), true);
    } catch (error) { throw why(error); }
}

// A track's pictures as RGBA, the newest when asked for.
export class Pictures {
    constructor(track) {
        this.video = document.createElement("video");
        this.video.muted = true;
        this.video.playsInline = true;
        this.video.srcObject = new MediaStream([track]);
        this.video.play().catch(() => {});
        this.canvas = new OffscreenCanvas(2, 2);
        this.context = this.canvas.getContext("2d", {willReadFrequently: true, alpha: false});
    }
    // Resolves with the next new picture, no larger than this and never
    // enlarged: [width, height, pixels].
    next(width, height) {
        return new Promise(resolve => {
            const show = () => {
                const {video, canvas, context} = this;
                const w = video.videoWidth, h = video.videoHeight;
                if (!w || !h) return this.wait(show);
                const scale = Math.min(width / w, height / h, 1);
                const ow = Math.max(1, Math.round(w * scale)), oh = Math.max(1, Math.round(h * scale));
                if (canvas.width !== ow || canvas.height !== oh) {
                    canvas.width = ow;
                    canvas.height = oh;
                }
                context.drawImage(video, 0, 0, ow, oh);
                resolve([ow, oh, new Uint8Array(context.getImageData(0, 0, ow, oh).data.buffer)]);
            };
            this.wait(show);
        });
    }
    wait(show) {
        if (this.stopped) return;
        if (this.video.requestVideoFrameCallback) this.waiting = this.video.requestVideoFrameCallback(show);
        else this.timer = setTimeout(show, 33);
    }
    stop() {
        this.stopped = true;
        if (this.waiting !== undefined) this.video.cancelVideoFrameCallback?.(this.waiting);
        clearTimeout(this.timer);
        this.video.srcObject = null;
    }
}
