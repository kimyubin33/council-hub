// Only the Android bundle imports this module. The original Blob never leaves
// memory until the user explicitly submits the reviewed expense.
let stream, original, still, generation = 0;
const el = id => document.getElementById(id);
function stop() {
    if (stream) stream.getTracks().forEach(t => t.stop());
    stream = undefined;
    const video = el("cam-video");
    if (video) video.srcObject = null;
}
export function discard() {
    ++generation;
    stop();
    original = still = undefined;
}
function cancelStream() {
    if (!el("cam-video")) return;
    discard();
    const warning = el("cam-status");
    if (warning) warning.textContent = "촬영이 중지됐습니다. 카메라를 다시 열어 주세요.";
    if (el("cam-shoot")) el("cam-shoot").disabled = true;
    if (el("cam-open")) el("cam-open").hidden = false;
}
document.addEventListener("visibilitychange", () => {
    if (document.hidden && stream) cancelStream();
});
window.addEventListener("pagehide", discard);

export async function openCamera() {
    discard();
    const version = generation;
    const video = el("cam-video");
    if (!video || !navigator.mediaDevices?.getUserMedia) throw new Error("unavailable");
    const media = await navigator.mediaDevices.getUserMedia({
        video: { facingMode: {ideal: "environment"}, width: {ideal: 1920}, height: {ideal: 1080} },
        audio: false
    });
    if (version !== generation || !video.isConnected || document.hidden) {
        media.getTracks().forEach(t => t.stop());
        throw new Error("cancelled");
    }
    stream = media;
    const track = media.getVideoTracks()[0];
    track.addEventListener("ended", () => { if (stream === media) cancelStream(); }, {once:true});
    video.srcObject = media;
    try {
        await video.play();
        if (version !== generation || !video.videoWidth) throw new Error("no frame");
    } catch (e) {
        if (generation === version) stop();
        throw e;
    }
}

function canvas(w,h) {
    const c = document.createElement("canvas");
    c.width = w; c.height = h;
    return c;
}
function blob(c) {
    return new Promise((resolve,reject) => c.toBlob(b => b ? resolve(b) : reject(new Error("encode")), "image/png"));
}
async function takeOriginal() {
    const video = el("cam-video");
    const track = stream?.getVideoTracks()[0];
    if (!track || track.readyState !== "live") throw new Error("camera stopped");
    if (window.ImageCapture) {
        try {
            const file = await new ImageCapture(track).takePhoto();
            if (["image/jpeg","image/png"].includes(file.type)) return file;
        } catch { /* Some Android WebViews support video frames only. */ }
    }
    if (!video?.videoWidth || !video.videoHeight || track.readyState !== "live") throw new Error("empty frame");
    const c = canvas(video.videoWidth, video.videoHeight);
    c.getContext("2d").drawImage(video,0,0);
    return blob(c);
}
// Demonstration only. Never available as a source in an authenticated session.
function sample() {
    const c = canvas(850,1160), g = c.getContext("2d");
    g.fillStyle = "#384753"; g.fillRect(0,0,850,1160);
    g.translate(425,580); g.rotate(-0.045);
    g.fillStyle = "#fffcf4"; g.fillRect(-285,-470,570,940);
    g.fillStyle = "#282726"; g.textAlign = "center";
    g.font = "bold 42px sans-serif"; g.fillText("체험용 영수증",0,-370);
    g.font = "28px sans-serif";g.fillText("가상 자료  ·  실제 증빙 사용 불가",0,-310);
    g.textAlign = "left";g.fillText("학생회 문구점", -234,-196);
    g.fillText("2026-12-19   10:30", -234,-140);
    g.fillRect(-234,-94,468,2);g.fillRect(-234,106,468,2);
    for (const [name,sum,y] of [["전시용 종이","8,000",-25],["테이프","4,000",48],["합계","12,000원",195]]) {
        g.textAlign = "left";g.fillText(name,-234,y);
        g.textAlign = "right";g.fillText(sum,234,y);
    }
    g.textAlign = "center";g.fillText("체험 모드",0,366);
    return blob(c);
}
export async function photograph(demo) {
    const token = generation;
    let file;
    try { file = await (demo ? sample() : takeOriginal()); }
    finally { if (token === generation) stop(); }
    if (generation !== token || !file.size || file.size > 104857600) throw new Error("file");
    const image = new Image();
    const url = URL.createObjectURL(file);
    try { image.src = url; await image.decode(); }
    finally { URL.revokeObjectURL(url); }
    if (generation !== token) throw new Error("cancelled");
    original = file;
    still = image;
    const scale = Math.min(1,448/Math.max(image.naturalWidth,image.naturalHeight));
    const w = Math.round(image.naturalWidth*scale), h = Math.round(image.naturalHeight*scale);
    const g = canvas(w,h).getContext("2d");
    g.drawImage(image,0,0,w,h);
    const rgba = g.getImageData(0,0,w,h).data;
    const luma = new Uint8Array(w*h);
    for (let i=0; i<luma.length; i++) {
        const p=i*4;
        luma[i] = (77*rgba[p]+150*rgba[p+1]+29*rgba[p+2])>>8;
    }
    return [w,h,luma];
}
export function drawPhoto(x,y,w,h) {
    const c = el("cam-preview");
    if (!c || !still) return;
    const W = still.naturalWidth, H = still.naturalHeight;
    const scale = Math.min(1,1800/Math.max(w*W,h*H));
    c.width = Math.round(w*W*scale);
    c.height = Math.round(h*H*scale);
    c.getContext("2d").drawImage(still,x*W,y*H,w*W,h*H,0,0,c.width,c.height);
}
export async function sourceBytes() {
    if (!original) throw new Error("discarded");
    return new Uint8Array(await original.arrayBuffer());
}
