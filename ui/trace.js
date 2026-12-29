// The voice trace: one continuous line, the way the phonautograph of 1857 scratched
// a voice into smoked paper. The height is the real loudness, the swing is drawn.
const TICK = 0.03; // seconds between the loudness values (0 to 99) that arrive live
const STILL = 0.09; // the same for the values kept with a dictation
const PERIOD = 9; // px per swing

const swing = x => { const a = (x / PERIOD) * 2 * Math.PI; return (Math.sin(a) + 0.45 * Math.sin(a * 1.87 + 1.1) + 0.25 * Math.sin(a * 0.41 + 0.4)) / 1.5; };

function between(levels, i) {
  const a = Math.floor(i), f = i - a, s = f * f * (3 - 2 * f);
  return ((levels[a] ?? 0) * (1 - s) + (levels[a + 1] ?? 0) * s) / 99;
}

function fit(canvas) {
  const { clientWidth: w, clientHeight: h } = canvas, dpr = devicePixelRatio || 1;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  const ctx = canvas.getContext("2d");
  ctx.scale(dpr, dpr);
  ctx.lineWidth = 1.25;
  ctx.lineJoin = ctx.lineCap = "round";
  return { ctx, w, h };
}

function write(ctx, from, to, yAt) {
  ctx.beginPath();
  ctx.moveTo(from, yAt(from));
  for (let x = from + 0.75; x <= to; x += 0.75) ctx.lineTo(x, yAt(x));
  ctx.stroke();
}

// A finished dictation, written in lines like its text. It fills at most `lines`.
export function still(canvas, levels, { color, lines, lineHeight }) {
  const { ctx, w: width } = fit(canvas), w = width - 2;
  if (w <= 0 || levels.length < 2) return;
  const length = Math.min(lines * w, Math.max(24, levels.length * STILL * 44));
  const wide = Math.max(1, Math.ceil((1.5 * levels.length) / length)), peaks = [];
  for (let i = 0; i < levels.length; i += wide) peaks.push(Math.max(...levels.slice(i, i + wide))); // several can share a pixel
  const step = length / Math.max(1, peaks.length - 1);
  ctx.strokeStyle = color;
  for (let line = 0; line * w < length; line++) {
    const past = line * w;
    write(ctx, 1, 1 + Math.min(w, length - past), x => (line + 0.5) * lineHeight + (between(peaks, (x - 1 + past) / step) * lineHeight * 0.5 + 0.35) * swing(x + past));
  }
}

// The line being written now. The stylus moves right until `stop`, then the paper
// moves under it instead.
export class Live {
  levels = [];
  shown = 0;
  push(level) { this.levels.push(level); }
  draw(canvas, { color, tip, hollow, stop, pad = 5, glint = 0 }) {
    const { ctx, w, h } = fit(canvas), end = stop ?? w - pad;
    this.shown += (this.levels.length - 1 - this.shown) * 0.25; // hides uneven delivery
    const step = 60 * TICK, travelled = Math.max(0, this.shown) * step;
    const head = Math.min(pad + travelled, end), moved = travelled - (head - pad);
    const yAt = x => h / 2 + (between(this.levels, (x - pad + moved) / step) * (h / 2 - 3) + 0.35) * swing(x + moved);
    ctx.strokeStyle = color;
    if (moved > 0) {
      const ink = ctx.createLinearGradient(0, 0, Math.min(28, w / 4), 0);
      ink.addColorStop(0, "transparent");
      ink.addColorStop(1, color);
      ctx.strokeStyle = ink;
    }
    if (glint) ctx.globalAlpha = 0.45;
    write(ctx, moved > 0 ? 0 : pad, head, yAt);
    if (glint) { // being read back: a brighter stretch travels along the line
      const at = pad + (glint % 1) * (head + 60) - 30, light = ctx.createLinearGradient(at - 34, 0, at + 34, 0);
      light.addColorStop(0, "transparent");
      light.addColorStop(0.5, color);
      light.addColorStop(1, "transparent");
      ctx.globalAlpha = 1;
      ctx.strokeStyle = light;
      write(ctx, Math.max(pad, at - 34), Math.min(head, at + 34), yAt);
    }
    if (tip) {
      ctx.fillStyle = ctx.strokeStyle = tip;
      ctx.beginPath();
      ctx.arc(head, yAt(head), hollow ? 2.75 : 3.25, 0, 7);
      hollow ? ctx.stroke() : ctx.fill(); // hollow until the microphone delivers
    }
  }
  // At rest: blank paper with the stylus lifted off its left edge.
  rest(canvas, { color, pad = 5 }) {
    const { ctx, w, h } = fit(canvas);
    ctx.strokeStyle = ctx.fillStyle = color;
    ctx.globalAlpha = 0.28;
    write(ctx, pad + 9, w - pad, () => h / 2);
    ctx.globalAlpha = 0.8;
    ctx.beginPath();
    ctx.arc(pad, h / 2, 3.25, 0, 7);
    ctx.stroke();
  }
}
