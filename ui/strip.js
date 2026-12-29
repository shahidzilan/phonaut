import { Live } from "./trace.js";
import { icon } from "./icons.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = id => document.getElementById(id);
const strip = $("strip"), canvas = $("line");
let phase = "idle", live = new Live(), heard = false, noteTimer;

listen("phase", ({ payload }) => {
  const starting = payload === "listening", hidden = !strip.classList.contains("shown");
  phase = payload;
  if (starting) {
    live = new Live();
    heard = false;
    if (hidden) strip.style.transition = "none"; // or it would shrink from the last bar while it appears
    endNote();
    write("");
  }
  if (phase !== "writing") strip.classList.toggle("handsfree", phase === "handsfree" && !navigator.userAgent.includes("Mac")); // see strip.rs
  strip.classList.toggle("writing", phase === "writing");
  strip.classList.toggle("late", starting && hidden);
  if (starting && hidden) { strip.classList.remove("shown"); strip.offsetWidth; strip.style.transition = ""; }
  show();
});
listen("level", ({ payload }) => { live.push(payload); heard = true; });
listen("words", ({ payload }) => { if (phase === "listening" || phase === "handsfree") write(payload); });
listen("note", ({ payload }) => {
  $("note").textContent = payload;
  strip.classList.add("noting");
  strip.classList.remove("late");
  clearTimeout(noteTimer);
  noteTimer = setTimeout(endNote, 3300);
  show();
});
$("finish").append(icon("check"));
$("discard").append(icon("x"));
$("finish").onclick = () => invoke("finish");
$("discard").onclick = () => invoke("discard");

function write(words) {
  const p = $("words").firstElementChild, old = p.textContent, news = document.createElement("span");
  let same = 0;
  while (same < words.length && words[same] === old[same]) same++;
  if (same < words.length) same = words.lastIndexOf(" ", same) + 1 || same; // whole words, where there are spaces
  news.textContent = words.slice(same);
  p.replaceChildren(words.slice(0, same), news); // only what is new fades in
  strip.classList.toggle("worded", !!words);
  fit();
}

function fit() {
  if (strip.classList.contains("noting")) return; // the words can't be measured behind a note
  strip.style.height = strip.classList.contains("worded") ? `${$("words").clientHeight + 24}px` : "";
}

const busy = () => phase === "listening" || phase === "handsfree" || phase === "writing";

function endNote() {
  clearTimeout(noteTimer);
  noteTimer = 0;
  if (busy()) { strip.classList.remove("noting"); fit(); } // otherwise it fades away as a note
  show();
}

function show() {
  strip.classList.toggle("shown", busy() || !!noteTimer);
  draw();
}

function draw() {
  cancelAnimationFrame(draw.frame);
  if (phase === "idle" || phase === "check") return;
  const writing = phase === "writing";
  if (canvas.clientWidth) live.draw(canvas, { color: "#ebe7dc", tip: !writing && "#f2a23c", hollow: !heard, stop: writing ? undefined : canvas.clientWidth - 6, glint: writing ? performance.now() / 900 : 0 });
  draw.frame = requestAnimationFrame(draw);
}
