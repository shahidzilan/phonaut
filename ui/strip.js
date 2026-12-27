import { Live } from "./trace.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = id => document.getElementById(id);
const strip = $("strip"), canvas = $("line");
let phase = "idle", live = new Live(), startedAt = 0, heard = false, noteTimer;

listen("phase", ({ payload }) => {
  const starting = payload === "listening";
  phase = payload;
  if (starting) {
    live = new Live();
    heard = false;
    startedAt = performance.now();
    endNote();
  }
  strip.classList.toggle("handsfree", phase === "handsfree" && !navigator.userAgent.includes("Mac")); // see strip.rs
  strip.classList.toggle("late", phase === "listening" && !strip.classList.contains("shown"));
  show();
});
listen("level", ({ payload }) => { live.push(payload); heard = true; });
listen("note", ({ payload }) => {
  $("note").textContent = payload;
  strip.classList.add("noting");
  strip.classList.remove("late");
  clearTimeout(noteTimer);
  noteTimer = setTimeout(endNote, 3300);
  show();
});
$("finish").onclick = () => invoke("finish");
$("discard").onclick = () => invoke("discard");

function endNote() {
  clearTimeout(noteTimer);
  strip.classList.remove("noting");
  show();
}

function show() {
  const busy = phase === "listening" || phase === "handsfree" || phase === "writing";
  strip.classList.toggle("shown", busy || strip.classList.contains("noting"));
  draw();
}

function draw() {
  cancelAnimationFrame(draw.frame);
  if (phase === "idle" || phase === "check") return;
  const writing = phase === "writing";
  if (canvas.clientWidth) live.draw(canvas, { color: "#ebe7dc", tip: !writing && "#f2a23c", hollow: !heard, stop: writing ? undefined : canvas.clientWidth - 6, glint: writing ? performance.now() / 900 : 0 });
  if (!writing) {
    const s = (performance.now() - startedAt) / 1000;
    $("time").textContent = `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
  }
  draw.frame = requestAnimationFrame(draw);
}
