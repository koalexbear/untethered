// Canvas encodes still WebPs. Wrap their image chunks in full-canvas ANMF
// frames so transparent pixels replace the previous frame rather than blend.
function le(value, length) {
    return Uint8Array.from({length}, (_, i) => (value >>> (8 * i)) & 255);
}

function chunk(tag, parts) {
    const body = new Blob(parts);
    return new Blob([tag, le(body.size, 4), body, new Uint8Array(body.size % 2)]);
}

async function frame(canvas, delay) {
    const still = await new Promise(resolve => canvas.toBlob(resolve, "image/webp", 0.75));
    if (still?.type !== "image/webp") throw new Error("Missing WebP encoder");
    const data = await still.arrayBuffer();
    const view = new DataView(data);
    const image = [];
    for (let i = 12; i + 8 <= data.byteLength;) {
        const tag = String.fromCharCode(...new Uint8Array(data, i, 4));
        const size = view.getUint32(i + 4, true);
        const end = i + 8 + size + size % 2;
        if (end > data.byteLength) throw new Error("Invalid WebP chunk");
        if (["ALPH", "VP8 ", "VP8L"].includes(tag)) image.push(data.slice(i, end));
        i = end;
    }
    if (!image.length) throw new Error("Missing WebP image");
    return chunk("ANMF", [new Uint8Array(6), le(canvas.width - 1, 3),
        le(canvas.height - 1, 3), le(delay, 3), le(2, 1), ...image]);
}

function waitForVideo(video, event, start) {
    return new Promise((resolve, reject) => {
        const finish = ok => {
            clearTimeout(timer);
            video.removeEventListener(event, ready);
            video.removeEventListener("error", fail);
            if (ok) resolve(); else reject(new Error("Cannot read WebM frame"));
        };
        const ready = () => finish(true);
        const fail = () => finish(false);
        const timer = setTimeout(fail, 5000);
        video.addEventListener(event, ready);
        video.addEventListener("error", fail);
        start();
    });
}

export async function sticker_webp(file, width, height, seconds, fps, limit) {
    const url = URL.createObjectURL(file);
    const video = document.createElement("video");
    video.muted = true;
    video.preload = "auto";
    try {
        await waitForVideo(video, "loadeddata", () => { video.src = url; });
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext("2d");
        const parts = [chunk("VP8X", [le(0x12, 4), le(width - 1, 3), le(height - 1, 3)]),
            chunk("ANIM", [new Uint8Array(6)])]; // transparent background; loop forever
        let size = 12 + parts[0].size + parts[1].size;
        for (let i = 0; i < Math.ceil(seconds * fps); i++) {
            if (i) await waitForVideo(video, "seeked", () => { video.currentTime = i / fps; });
            ctx.clearRect(0, 0, width, height);
            ctx.drawImage(video, 0, 0, width, height);
            const end = Math.min((i + 1) / fps, seconds);
            const duration = Math.max(1, Math.round(end * 1000) - Math.round(i * 1000 / fps));
            const encoded = await frame(canvas, duration);
            size += encoded.size;
            if (size > limit) throw "size";
            parts.push(encoded);
        }
        return new Uint8Array(await new Blob(["RIFF", le(size - 8, 4), "WEBP", ...parts]).arrayBuffer());
    } finally {
        video.removeAttribute("src");
        video.load();
        URL.revokeObjectURL(url);
    }
}
