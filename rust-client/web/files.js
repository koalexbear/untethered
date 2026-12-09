let stage;
export function install_files(onFiles, hover) {
    stage = onFiles;
    const hasFiles = e => e.dataTransfer?.types.includes("Files");
    window.addEventListener("dragover", e => {
        if (!hasFiles(e)) return;
        e.preventDefault(); e.dataTransfer.dropEffect = "copy";
        if (!document.documentElement.hasAttribute("data-file-drag")) {
            document.documentElement.setAttribute("data-file-drag", ""); hover(true);
        }
    });
    const end = () => { document.documentElement.removeAttribute("data-file-drag"); hover(false); };
    window.addEventListener("dragleave", e => { if (!e.relatedTarget) end(); });
    window.addEventListener("drop", e => {
        if (!hasFiles(e)) return;
        e.preventDefault(); end(); onFiles("", e.dataTransfer.files);
    });
    window.addEventListener("paste", e => {
        if (e.target instanceof HTMLInputElement || !e.clipboardData?.files.length) return;
        e.preventDefault(); onFiles("", e.clipboardData.files);
    });
}
export function pick(room) {
    const input = document.createElement("input");
    input.type = "file"; input.multiple = true;
    input.onchange = () => { if (input.files.length) stage(room, input.files); };
    input.click();
}
export function pick_avatar(request) {
    pick_picture(request, "image/png,image/jpeg,image/gif,image/webp");
}
export function pick_sticker(request) {
    pick_picture(request, "image/png,image/jpeg,image/gif,image/webp,video/webm,.webm");
}
function pick_picture(request, accept) {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = accept;
    input.onchange = input.oncancel = () => stage(request, input.files);
    input.click();
}
export async function thumbnail(file, width, height) {
    const bitmap = await createImageBitmap(file);
    try {
        const canvas = document.createElement("canvas");
        canvas.width = width; canvas.height = height;
        const ctx = canvas.getContext("2d", {willReadFrequently: true});
        const scale = Math.min(width / bitmap.width, height / bitmap.height, 1);
        const w = Math.max(1, Math.round(bitmap.width * scale));
        const h = Math.max(1, Math.round(bitmap.height * scale));
        ctx.drawImage(bitmap, Math.floor((width-w)/2), Math.floor((height-h)/2), w, h);
        return new Uint8Array(ctx.getImageData(0,0,width,height).data.buffer);
    } finally { bitmap.close(); }
}
// Decode composited frames once; Iced owns playback and viewport visibility.
// ImageDecoder is optional (and requires a secure context).
export async function animation_frames(bytes, type, width, height, limit) {
    if (!globalThis.ImageDecoder || limit < 2) return [];
    const decoder = new ImageDecoder({data: bytes, type, preferAnimation: true});
    try {
        await decoder.tracks.ready;
        const track = decoder.tracks.selectedTrack;
        if (!track?.animated || track.frameCount < 2) return [];
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext("2d", {willReadFrequently: true});
        const frames = [];
        for (let frameIndex = 0; frameIndex < Math.min(track.frameCount, limit); frameIndex++) {
            const {image} = await decoder.decode({frameIndex});
            try {
                ctx.clearRect(0, 0, width, height);
                ctx.drawImage(image, 0, 0, width, height);
                const pixels = ctx.getImageData(0, 0, width, height).data;
                frames.push([new Uint8Array(pixels.buffer), image.duration / 1000]);
            } finally { image.close(); }
        }
        return frames;
    } finally { decoder.close(); }
}
export function save_bytes(bytes, name) {
    const url = URL.createObjectURL(new Blob([bytes],{type:"application/octet-stream"}));
    const link=document.createElement("a");link.href=url;link.download=name || "attachment";
    document.body.append(link);link.click();link.remove();setTimeout(()=>URL.revokeObjectURL(url),30000);
}
// The media viewer's video in the browser (ROADMAP P4): a native player over
// the viewer's stage, between its header and its strip and caption.
let video, videoUrl;
export function show_video(bytes, name) {
    hide_video();
    const type = /\.webm$/i.test(name) ? "video/webm" : /\.ogv$/i.test(name) ? "video/ogg" : "video/mp4";
    videoUrl = URL.createObjectURL(new Blob([bytes], {type}));
    video = document.createElement("video");
    video.id = "untethered-video";
    video.controls = true; video.autoplay = true; video.playsInline = true;
    Object.assign(video.style, {position: "fixed", left: "72px", right: "72px", top: "64px",
        bottom: (video_bottom || 40) + "px", width: "calc(100% - 144px)", objectFit: "contain",
        background: "transparent", zIndex: 10});
    video.style.height = `calc(100% - ${64 + (video_bottom || 40)}px)`;
    video.src = videoUrl;
    document.body.append(video);
}
let video_bottom = 40;
// Cross-origin CDNs need not offer CORS: let the browser play the resource
// directly, only after the user presses Play in the timeline.
export function show_video_link(url) {
    const dialog = document.createElement("dialog");
    const player = document.createElement("video");
    player.controls = true;
    player.autoplay = true;
    player.playsInline = true;
    Object.assign(player.style, {display: "block", maxWidth: "85vw", maxHeight: "75vh"});
    const close = document.createElement("button");
    close.textContent = "Close video";
    close.onclick = () => dialog.close();
    dialog.setAttribute("aria-label", "Linked video");
    dialog.append(close, player);
    dialog.onclose = () => {
        player.pause();
        player.removeAttribute("src");
        player.load();
        dialog.remove();
    };
    document.body.append(dialog);
    dialog.showModal();
    player.src = url;
}

export function place_video(bottom) {
    video_bottom = bottom;
    if (video) {
        video.style.bottom = bottom + "px";
        video.style.height = `calc(100% - ${64 + bottom}px)`;
    }
}
export function hide_video() {
    if (video) { video.pause(); video.remove(); video = null; }
    if (videoUrl) { URL.revokeObjectURL(videoUrl); videoUrl = null; }
}
