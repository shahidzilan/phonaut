import { Live, still } from "./trace.js";
import { icon } from "./icons.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const frame = window.__TAURI__.window.getCurrentWindow();
const $ = id => document.getElementById(id);
const css = name => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

function h(tag, props = {}, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k in el && k !== "list") el[k] = v;
    else if (v !== false && v != null) el.setAttribute(k, v);
  }
  el.append(...children.flat().filter(c => c != null && c !== false));
  return el;
}

let app = await invoke("load");
let page = "dictations", query = "", step = app.settings.setupDone ? null : 0;
let live = new Live(), startedAt = 0, capturing = false, refused = false, heard = false, fresh = null;
document.documentElement.dataset.os = app.platform;

const caps = () => app.keyCaps.map(c => h("kbd", {}, c));
const keyName = () => app.keyCaps.join(" + ");
const tool = (name, label, onclick) => h("button", { className: "tool", title: label, ariaLabel: label, onclick }, icon(name));
const button = (label, onclick, kind = "") => h("button", { className: `button ${kind}`, onclick }, label);
const row = (cls, voice, words) => h("section", { className: `row ${cls}` }, h("div", { className: "voice" }, voice), h("div", { className: "words" }, words));

// One after another, so that two quick changes can't undo each other.
let saving = Promise.resolve();
const save = change => (saving = saving.then(async () => {
  try {
    Object.assign(app, await invoke("save", { settings: { ...app.settings, ...change } }));
  } catch (e) {
    toast(String(e));
  }
  render();
}));

function toast(text, action, run) {
  const el = $("toast");
  clearTimeout(toast.timer);
  el.replaceChildren(h("span", {}, text), action ? h("button", { onclick: () => { el.className = ""; run(); } }, action) : "");
  el.className = "show";
  toast.timer = setTimeout(() => (el.className = ""), action ? 6000 : 3000);
}

const solve = p => button(p.action, () => invoke("open_help", { what: p.open }), "main");

/* The live line, shared by the dictations page and the setup. */

function now() {
  const p = app.problem, on = app.phase === "listening" || app.phase === "handsfree";
  const line = h("canvas", { id: "live" });
  let title, text, extra;
  if (on) {
    title = "Listening";
    text = app.phase === "handsfree" ? `Tap ${keyName()} when you’re done, or press Esc to discard` : `Let go of ${keyName()} when you’re done`;
  } else if (app.phase === "writing") {
    title = "Writing it down";
    text = "One moment";
  } else if (p) {
    title = p.title;
    text = p.text;
    extra = p.action && h("p", { className: "act" }, solve(p));
  } else {
    title = ["Hold ", ...caps(), " and talk"];
    text = "Let go, and your words are typed wherever your cursor is. Double-tap the key to talk hands-free.";
  }
  return row("now", [line, h("p", { id: "clock" }, on ? "0:00" : app.microphone)], [h("h1", {}, title), h("p", {}, text), extra]);
}

function tick() {
  cancelAnimationFrame(tick.frame);
  const canvas = $("live"), on = app.phase !== "idle";
  if (canvas?.clientWidth && !on) live.rest(canvas, { color: css("--scratch") });
  else if (canvas?.clientWidth) {
    live.draw(canvas, {
      color: css("--scratch"),
      tip: app.phase !== "writing" && css("--lamp"),
      stop: canvas.clientWidth * 0.86,
      glint: app.phase === "writing" ? performance.now() / 900 : 0,
    });
    if (startedAt && (app.phase === "listening" || app.phase === "handsfree")) $("clock").textContent = clock((performance.now() - startedAt) / 1000);
  }
  if (on) tick.frame = requestAnimationFrame(tick);
}

const clock = s => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

/* Dictations */

function dictations() {
  const search = h("input", { className: "field", id: "search", placeholder: "Search", ariaLabel: "Search dictations", dir: "auto", value: query, oninput: ev => { query = ev.target.value; list(); } });
  return [now(), h("div", { className: "found" }, h("div", { className: "search", hidden: !app.history.length }, icon("search"), search), h("div", { id: "list" }, entries()))];
}

function list() {
  document.querySelector(".search").hidden = !app.history.length;
  $("list").replaceChildren(...entries());
}

function entries() {
  const found = app.history.filter(e => e.text.toLowerCase().includes(query.toLowerCase()));
  const list = [];
  let day;
  for (const e of found) {
    if (day !== dayName(e.at)) list.push(row("day", "", h("h2", {}, (day = dayName(e.at)))));
    list.push(entry(e));
  }
  if (!app.history.length) list.push(row("none", "", h("p", {}, app.settings.keepHistory ? "Your dictations will be listed here, each next to the line your voice drew" : "Dictations aren’t kept. You can turn that on in Settings.")));
  else if (!found.length) list.push(row("none", "", h("p", {}, `Nothing found for “${query}”`)));
  return list;
}

const timeOf = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" }); // making one is slow, and there are 200 rows

function dayName(at) {
  const d = new Date(at), today = new Date(), days = Math.round((new Date(today.toDateString()) - new Date(d.toDateString())) / 864e5);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  return d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" });
}

const opened = new Set(); // those shown in full, which stay so when the list is drawn anew

function entry(e) {
  const canvas = h("canvas"), text = h("p", { className: `text ${opened.has(e.at) ? "open" : ""}`, dir: "auto" }, e.text);
  const draw = () => {
    const lineHeight = 26, lines = Math.round(text.clientHeight / lineHeight);
    canvas.style.height = `${lines * lineHeight}px`;
    still(canvas, [...e.trace].map(c => ((c.charCodeAt(0) - 48) / 63) * 99), { color: css("--scratch"), lines, lineHeight });
  };
  const toggle = () => {
    opened.delete(e.at) || opened.add(e.at);
    more.textContent = text.classList.toggle("open") ? "Show less" : "Show all";
    draw();
  };
  const more = h("button", { className: "more", hidden: true, onclick: toggle }, opened.has(e.at) ? "Show less" : "Show all");
  const copy = tool("copy", "Copy", async () => {
    await invoke("copy", { text: e.text });
    copy.replaceChildren(icon("check"));
    setTimeout(() => copy.replaceChildren(icon("copy")), 1400);
  });
  const el = row("entry",
    [h("p", { className: "meta" }, clock(e.seconds)), canvas],
    [h("p", { className: "meta" }, timeOf.format(e.at)), text, more,
      h("div", { className: "tools" }, copy, tool("trash", "Delete", () => remove(e)))]);
  el.shown = () => { more.hidden = !opened.has(e.at) && text.scrollHeight <= text.clientHeight + 2; draw(); };
  seen.observe(el);
  if (e.at === fresh) el.classList.add("fresh");
  return el;
}

// Lines are drawn when a dictation scrolls into view.
const seen = new IntersectionObserver(items => items.forEach(({ isIntersecting, target }) => {
  if (!isIntersecting) return;
  seen.unobserve(target);
  target.shown();
}), { rootMargin: "300px" });

// The focus goes from the deleted row to the one that takes its place.
async function deleting(selector, run) {
  const at = [...document.querySelectorAll(selector)].indexOf(document.activeElement);
  await run();
  const left = [...document.querySelectorAll(selector)];
  if (at >= 0) left[Math.min(at, left.length - 1)]?.focus({ preventScroll: true });
}

async function remove(e) {
  await deleting(".entry .tool:last-child", async () => { app.history = await invoke("remove", { at: e.at }); render(); });
  toast("Deleted", "Undo", async () => { app.history = await invoke("restore", { entry: e }); render(); });
}

/* Dictionary */

function dictionary() {
  const heardIn = h("input", { className: "field", id: "hears", placeholder: "Anything close to it", ariaLabel: "What it hears", dir: "auto", spellcheck: false });
  const writeIn = h("input", { className: "field", id: "writes", placeholder: "How to write it", ariaLabel: "How to write it", dir: "auto", spellcheck: false });
  const words = app.settings.words;
  const add = async ev => {
    ev.preventDefault();
    const write = writeIn.value.trim(), hears = heardIn.value.split(/[,，、،]/).map(s => s.trim()).filter(Boolean);
    if (!write) return writeIn.focus();
    const same = words.find(w => w.write.toLowerCase() === write.toLowerCase());
    // Sounds are only compared in Latin letters, so other names need to be told apart by hand.
    if (!hears.length && !same && !/\p{Script=Latin}/u.test(write)) {
      heardIn.placeholder = "How it comes out wrong";
      return heardIn.focus();
    }
    heardIn.value = writeIn.value = "";
    await save({ words: [{ write, hears: [...new Set([...(same?.hears ?? []), ...hears])] }, ...words.filter(w => w !== same)] });
    $("writes").focus();
  };
  const form = h("form", { className: "row add", onsubmit: add },
    h("div", { className: "voice" }, h("label", { htmlFor: "hears" }, "When it hears"), heardIn),
    h("div", { className: "words" }, h("label", { htmlFor: "writes" }, "It writes"), h("div", { className: "line" }, writeIn, h("button", { className: "button main" }, "Add"))));
  return [
    row("head", "", [h("h1", {}, "Words to get right"), h("p", {}, "Add names and terms that come out wrong. Phonaut also catches close misspellings and words that sound the same.")]),
    form,
    ...words.map(w => row("term", w.hears.join(", ") || h("span", { className: "faint" }, "Anything close to it"), [
      h("p", { className: "text", dir: "auto" }, w.write),
      tool("trash", `Delete ${w.write}`, async () => {
        await deleting(".term .tool", () => save({ words: app.settings.words.filter(x => x.write !== w.write) }));
        toast("Deleted", "Undo", () => save({ words: [w, ...app.settings.words.filter(x => x.write !== w.write)] }));
      }),
    ])),
  ];
}

/* Settings */

const line = (label, hint, control) => h("div", { className: "line set" }, h("div", {}, h("p", {}, label), hint && h("p", { className: "hint" }, hint)), control);
const setting = (label, hint, name) => line(label, hint, h("button", { className: "switch", id: name, role: "switch", ariaLabel: label, ariaChecked: String(app.settings[name]), onclick: () => save({ [name]: !app.settings[name] }) }));
const languageName = code => new Intl.DisplayNames(["en"], { type: "language" }).of(code);

const select = (label, value, options, change) => h("select", { className: "field", id: label, ariaLabel: label, onchange: ev => change(ev.target.value) },
  options.map(([v, name]) => h("option", { value: v, selected: v === value }, name)));

const microphones = () => select("Microphone", app.settings.microphone ?? "", [["", "System default"], ...app.devices.map(d => [d.id, d.name])], id => save({ microphone: id || null }));
const spoken = () => select("Language", app.settings.language, [["auto", "Detect automatically"], ...app.languages.map(l => [l, languageName(l)])], language => save({ language }));

const askForKey = () => h("span", { className: "hint", role: "status" }, refused ? "That one is needed for something else. Try another" : "Press the key you want");
const cancelKey = () => button("Cancel", () => captureKey(false));
const keyControl = () => h("div", { className: "line" }, capturing ? [askForKey(), cancelKey()] : [h("span", { className: "keys" }, caps()), Object.assign(button("Change", () => captureKey(true)), { id: "change", ariaLabel: "Change key" })]);

function captureKey(on) {
  capturing = on;
  refused = false;
  invoke("capture_key", { on });
  render();
}

function settings() {
  const group = (name, ...lines) => row("group", h("h2", {}, name), lines);
  return [
    group("Talking",
      line("Key to hold", "Double-tap it to talk hands-free, then tap once to finish", keyControl()),
      line("Microphone", null, microphones()),
      line("Language", "Choosing one is steadier than detecting it", spoken())),
    group("Writing",
      setting("Leave out ums and false starts", "Turn this off to get every word exactly as you said it", "tidy"),
      setting("Add a space after each dictation", "So the next one doesn’t run into it", "space"),
      line("Line breaks", "Pause, say “new line” or “new paragraph”, then carry on", null)),
    group("On screen",
      app.canFloat && setting("Show your words while you talk", "In a small strip at the top of the screen that never takes the focus", "strip"),
      line("Theme", null, h("div", { className: "pick", role: "group", ariaLabel: "Theme" }, ["System", "Light", "Dark"].map(t => h("button", { id: t, "aria-pressed": String(app.settings.theme === t.toLowerCase()), onclick: () => save({ theme: t.toLowerCase() }) }, t)))),
      setting("Start when I sign in", null, "autostart")),
    group("Privacy",
      setting("Keep my last 200 dictations", "Text only, on this computer. Sound is never saved.", "keepHistory"),
      line("Delete all dictations", app.history.length ? `${app.history.length} kept now` : "None kept", h("button", { className: "button bad", disabled: !app.history.length, onclick: clearAll }, "Delete all")),
      line("Internet", "Phonaut never connects to it. Everything runs on this computer.", null)),
    group("About",
      line("Updates", `You have ${app.version}. This opens the newest one in your browser.`, button("Check for updates", () => invoke("open_help", { what: "updates" }))),
      line(`Phonaut ${app.version}`, `Speech model: ${app.model}`, button("Licenses", () => invoke("open_help", { what: "licenses" })))),
  ];
}

function clearAll(ev) {
  if (ev.detail > 1) return; // a double-click is not a second thought
  if (ev.target.textContent !== "Delete all") return invoke("clear").then(() => { app.history = []; render(); });
  ev.target.textContent = "Yes, delete them";
  setTimeout(() => (ev.target.textContent = "Delete all"), 4000);
}

/* First run */

const goTo = to => { step = to; heard = false; captureKey(false); invoke("check_microphone", { on: step === 0 }); ($("try") ?? document.querySelector(".act button"))?.focus(); };

function setup() {
  const p = app.problem;
  const steps = [
    () => [
      h("h1", {}, "Say something"),
      h("p", {}, "The line on the left should move when you talk. If it stays flat, choose another microphone."),
      h("div", { className: "control" }, h("label", { htmlFor: "Microphone" }, "Microphone"), microphones(), h("label", { htmlFor: "Language" }, "Language you’ll speak"), spoken()),
      h("p", { className: "hint", id: "heard", role: "status" }, p ? `${p.title}. ${p.text}` : heard ? "That works, it can hear you" : "Waiting to hear you"),
      h("div", { className: "act" }, p?.action && solve(p), button("Next", () => goTo(1), p?.action ? "" : "main")),
    ],
    () => [
      h("h1", {}, "Hold this key to talk"),
      h("p", {}, "Keep it down while you speak and let go when you’re done. Double-tap it to talk hands-free."),
      h("div", { className: "control big" }, capturing ? askForKey() : caps()),
      p && h("p", { className: "hint" }, `${p.title}. ${p.text}`),
      h("div", { className: "act" }, capturing ? cancelKey() : [p?.action ? solve(p) : button("Use this key", () => goTo(2), "main"), button("Choose another", () => captureKey(true))]),
    ],
    () => [
      h("h1", {}, "Try it here"),
      h("p", {}, "Hold ", caps(), " and say what you’re doing this weekend. When you let go, it’s typed into the box."),
      h("textarea", { className: "field try", id: "try", ariaLabel: "Try it here", dir: "auto", spellcheck: false }),
      setting("Start when I sign in", "So the key works without opening Phonaut first", "autostart"),
      h("div", { className: "act" }, button("Start using Phonaut", () => { step = null; save({ setupDone: true }); }, "main"), button("Back", () => goTo(1))),
    ],
  ];
  return [row("now setup", [h("canvas", { id: "live" }), h("p", { id: "clock" }, app.microphone)], [h("p", { className: "count" }, `Step ${step + 1} of 3`), ...steps[step]()])];
}

/* Frame */

const pages = { dictations: ["Dictations", dictations], dictionary: ["Dictionary", dictionary], settings: ["Settings", settings] };

// Linux keeps its own title bar and macOS its buttons. On Windows they are drawn here.
const glyph = d => { const svg = icon("x"); svg.setAttribute("viewBox", "0 0 10 10"); svg.innerHTML = `<path d="${d}"/>`; return svg; };
const control = (label, d, run) => h("button", { title: label, ariaLabel: label, tabIndex: -1, onclick: run }, glyph(d));
const controls = () => app.platform === "windows" && h("div", { className: "controls" },
  control("Minimize", "M0 5h10", () => frame.minimize()),
  app.maximized ? control("Restore", "M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2", () => frame.toggleMaximize()) : control("Maximize", "M.5.5h9v9h-9z", () => frame.toggleMaximize()),
  control("Close", "M.5.5l9 9M9.5.5l-9 9", () => frame.close()));

// Everything is drawn anew from the state. Text being typed and the focus are carried over.
function render() {
  const theme = app.settings.theme, drag = { "data-tauri-drag-region": "" };
  document.documentElement.dataset.theme = theme === "system" ? (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark") : theme;
  const top = document.querySelector("main")?.scrollTop ?? 0, same = render.page === `${page}${step}`;
  const typed = same ? [...document.querySelectorAll("main input, main textarea")].map(el => [el.id, el.value]) : [];
  const { id: focused, selectionStart, selectionEnd } = document.activeElement;
  render.page = `${page}${step}`;
  const nav = h("nav", drag, step === null && Object.entries(pages).map(([id, [name]]) => h("button", { id, "aria-current": page === id ? "page" : null, onclick: () => { page = id; query = ""; if ($("search")) $("search").value = ""; captureKey(false); } }, name)));
  $("app").replaceChildren(
    h("header", { className: "row", ...drag }, h("div", { className: "voice name", ...drag }, "Phonaut"), h("div", { className: "words", ...drag }, nav)),
    h("main", {}, step === null ? pages[page][1]() : setup()),
    controls() || "");
  if (same) document.querySelector("main").scrollTop = top;
  for (const [id, value] of typed) if ($(id)) $(id).value = value;
  if (focused && $(focused)) {
    $(focused).focus({ preventScroll: true });
    if (selectionStart != null) $(focused).setSelectionRange(selectionStart, selectionEnd);
  }
  tick();
}

listen("phase", ({ payload }) => {
  const was = app.phase;
  app.phase = payload;
  if (payload === "listening" || payload === "check") { live = new Live(); startedAt = performance.now(); }
  if (payload === "idle") { live = new Live(); startedAt = 0; if ($("clock")) $("clock").textContent = app.microphone; }
  if (was === payload) return;
  if (step === 0 && payload === "idle" && !app.problem) invoke("check_microphone", { on: true }); // someone tried the key already
  if (step !== null) return tick();
  if (page === "dictations") { document.querySelector(".now")?.replaceWith(now()); tick(); }
});
listen("level", ({ payload }) => {
  live.push(payload);
  if (step === 0 && !heard && payload > 45) { heard = true; const el = $("heard"); if (el) el.textContent = "That works, it can hear you"; }
});
listen("entry", ({ payload }) => {
  app.history = [payload, ...app.history].slice(0, 200);
  fresh = payload.at;
  if ($("list")) list();
  fresh = null;
});
listen("key", ({ payload }) => { capturing = false; Object.assign(app, payload); render(); });
listen("key-refused", () => { refused = true; render(); });
listen("state", ({ payload }) => { Object.assign(app, payload); render(); });
matchMedia("(prefers-color-scheme: light)").addEventListener("change", render);
// The lines are drawn for one screen's sharpness, and another screen may have more.
(function sharpen() { matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener("change", () => { render(); sharpen(); }, { once: true }); })();
addEventListener("resize", () => {
  clearTimeout(render.timer);
  render.timer = setTimeout(async () => { app.maximized = await frame.isMaximized(); render(); }, 120);
});
// Something may have been plugged in or allowed while this window was in the background.
addEventListener("focus", async () => {
  const before = JSON.stringify([app.devices, app.microphone, app.problem]);
  const { settings: older, ...state } = await invoke("load"); // a switch may have been clicked since it read them
  Object.assign(app, state);
  if (JSON.stringify([app.devices, app.microphone, app.problem]) !== before) render();
  if (step === 0 && app.phase === "idle") invoke("check_microphone", { on: true });
});
addEventListener("blur", () => capturing && captureKey(false)); // or a key pressed elsewhere would be chosen
addEventListener("unhandledrejection", ev => toast(String(ev.reason)));
addEventListener("contextmenu", ev => { if (!ev.target.closest("input, textarea, .text")) ev.preventDefault(); });
// Keys that make a browser reload, print or search do nothing here.
addEventListener("keydown", ev => {
  const letter = ev.key.toLowerCase();
  if (ev.ctrlKey && letter === "f") $("search")?.focus();
  if (/^f\d+$/.test(letter) || (ev.ctrlKey && !ev.altKey && letter.length === 1 && !"acvxyz".includes(letter))) ev.preventDefault();
});

if (step === 0) {
  const mine = navigator.language.slice(0, 2);
  if (app.settings.language === "auto" && app.languages.includes(mine)) Object.assign(app, await invoke("save", { settings: { ...app.settings, language: mine } }));
  invoke("check_microphone", { on: true });
}
render();
invoke("ready");
