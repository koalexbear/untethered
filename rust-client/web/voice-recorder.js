// Only called by the composer's Record action. Each take owns its stream,
// including a permission request which may resolve after the user cancels.
const mime = "audio/webm;codecs=opus";
export function supported() {
    return !!(navigator.mediaDevices?.getUserMedia && globalThis.AudioContext &&
        globalThis.MediaRecorder?.isTypeSupported(mime));
}

function release(take) {
    clearInterval(take.meter);
    clearTimeout(take.deadline);
    take.stream?.getTracks().forEach(track => track.stop());
    take.mono?.stream.getTracks().forEach(track => track.stop());
    if (take.context && take.context.state !== "closed") take.context.close().catch(() => {});
    take.context = null;
    window.removeEventListener("pagehide", take.leave);
}

function stop(take) {
    if (take.recorder?.state === "recording") take.recorder.stop();
    release(take);
}

export function create_take() {
    const take = {cancelled: false, chunks: [], peaks: [], error: null, start: 0, elapsed: 0};
    take.leave = () => {
        take.error = "Voice message discarded: you left the page.";
        discard(take);
    };
    window.addEventListener("pagehide", take.leave, {once: true});
    return take;
}

export async function start_take(take, limitMs, device) {
    const stream = await navigator.mediaDevices.getUserMedia({
        audio: {channelCount: 1, ...(device ? {deviceId: {ideal: device}} : {})},
    });
    take.stream = stream;
    if (take.cancelled) {
        release(take);
        throw new Error("Recording cancelled.");
    }
    const context = new AudioContext();
    take.context = context;
    await context.resume();
    if (take.cancelled) throw new Error("Recording cancelled.");
    const source = context.createMediaStreamSource(stream);
    // MediaRecorder can choose stereo even when the input requested mono.
    // Give it an explicitly mono mix, independent of the physical device.
    take.mono = context.createMediaStreamDestination();
    take.mono.channelCount = 1;
    source.connect(take.mono);
    const analyser = context.createAnalyser();
    analyser.fftSize = 2048;
    source.connect(analyser);
    const samples = new Float32Array(analyser.fftSize);
    const recorder = new MediaRecorder(take.mono.stream, {mimeType: mime, audioBitsPerSecond: 24000});
    take.recorder = recorder;
    recorder.ondataavailable = e => {
        if (!take.cancelled && e.data.size) take.chunks.push(e.data);
    };
    take.stopped = new Promise(resolve => { recorder.onstop = resolve; });
    const failed = () => {
        take.error = "Recording stopped: the microphone is no longer available.";
        stop(take);
    };
    recorder.onerror = failed;
    stream.getAudioTracks()[0].onended = failed;
    recorder.start(1000);
    take.start = performance.now();
    take.meter = setInterval(() => {
        analyser.getFloatTimeDomainData(samples);
        let peak = 0;
        for (const sample of samples) peak = Math.max(peak, Math.abs(sample));
        // Keep waveform positions even if a background tab's timer was delayed.
        const at = Math.min(Math.floor((performance.now() - take.start) / 50), limitMs / 50 - 1);
        while (take.peaks.length < at) take.peaks.push(0);
        take.peaks[at] = Math.max(take.peaks[at] || 0, peak);
    }, 50);
    take.deadline = setTimeout(() => {
        take.elapsed = limitMs;
        stop(take);
    }, limitMs);
}

export function failure(take) { return take.error; }
export function elapsed(take) { return take.elapsed || performance.now() - take.start; }
// A zero limit requests the whole waveform, once at Send.
export function peaks(take, last) { return new Float32Array(last ? take.peaks.slice(-last) : take.peaks); }
export async function finish_take(take) {
    stop(take);
    await take.stopped;
    if (take.error) throw new Error(take.error);
    return new Uint8Array(await new Blob(take.chunks).arrayBuffer());
}
export function discard(take) {
    take.cancelled = true;
    take.chunks.length = 0;
    stop(take);
}
