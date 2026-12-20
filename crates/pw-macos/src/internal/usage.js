// purowser://usage: what all of Purowser uses right now (memory, CPU, disk activity), where it goes, and the space
// it takes on disk. One sample a second while the page is in front; between two samples the numbers and the plots
// ease from the last one to the new one (not under Reduce Motion), and each settles on the sample's exact value.
'use strict';
// (After shell.js.)

const EVERY = 1000; // ms between samples
const KEEP = 61; // samples in a plot: the last minute
const EASE = 420; // ms a change takes on screen
const KINDS = ['app', 'pages', 'network', 'graphics', 'helpers'];
const still = matchMedia('(prefers-reduced-motion: reduce)');

let last = null; // the previous sample: when, and each process by pid
let timer = 0;
let samples = 0;
// Each figure's values, one per sample (null: not known yet).
const series = { memory: [], cpu: [], disk: [] };
// What each figure shows now, and its change under way.
const shown = { memory: null, cpu: null, disk: null };
const moving = {};
let slidAt = 0; // when the plots last moved one step
let frame = 0;
const hovered = { memory: null, cpu: null, disk: null }; // pointer's x on a plot
// Each plot's span of values: the last one and the one it eases to with the slide (a new top scales the line
// smoothly, not in one frame).
const ranges = {};
// The page's colours for the plots, read once a sample and when the appearance changes, not each frame.
let colors = null;

function readColors() {
  colors = {
    ink: getComputedStyle($('ink')).color,
    faint: getComputedStyle($('lede')).color,
    back: getComputedStyle(document.documentElement).backgroundColor,
  };
}

// ── Numbers ─────────────────────────────────────────────────────────────────────────────────────────────────────

function number(value, digits) {
  return new Intl.NumberFormat(S.lang, { maximumFractionDigits: digits, minimumFractionDigits: digits }).format(value);
}

function bytes(n) {
  for (const [unit, size, digits] of [['GB', 2 ** 30, 2], ['MB', 2 ** 20, 1], ['KB', 2 ** 10, 0]]) {
    if (n >= size) {
      const v = n / size;
      return number(v, v >= 100 ? 0 : digits) + ' ' + unit;
    }
  }
  return number(n, 0) + ' B';
}

const rate = (n) => S.rate.replace('{size}', bytes(n));

function percent(p) {
  return new Intl.NumberFormat(S.lang, {
    style: 'percent',
    maximumFractionDigits: p < 10 ? 1 : 0,
    minimumFractionDigits: p < 10 ? 1 : 0,
  }).format(p / 100);
}

const FORMAT = { memory: bytes, cpu: percent, disk: rate };

// ── Figures ─────────────────────────────────────────────────────────────────────────────────────────────────────

function figure(id, value) {
  const box = $(id).querySelector('.value');
  const fmt = FORMAT[id];
  // The sample's own value, whatever the screen shows while it eases there.
  box.dataset.value = value == null ? '' : String(value);
  delete moving[id];
  if (value == null) {
    box.textContent = '—';
    shown[id] = null;
    return;
  }
  const from = shown[id];
  if (from == null || still.matches || from === value) {
    box.textContent = fmt(value);
    shown[id] = value;
    return;
  }
  moving[id] = { from, to: value, start: performance.now() };
  // Where frames don't come (a page out of sight), the value is set all the same.
  setTimeout(() => {
    if (moving[id] && moving[id].to === value) {
      delete moving[id];
      box.textContent = fmt(value);
      shown[id] = value;
    }
  }, EASE + 80);
}

const ease = (t) => 1 - Math.pow(1 - t, 3);

function tick(now) {
  frame = 0;
  let more = false;
  for (const [id, m] of Object.entries(moving)) {
    const t = Math.min(1, (now - m.start) / EASE);
    const v = m.from + (m.to - m.from) * ease(t);
    $(id).querySelector('.value').textContent = FORMAT[id](t === 1 ? m.to : v);
    shown[id] = t === 1 ? m.to : v;
    if (t === 1) delete moving[id];
    else more = true;
  }
  const slide = still.matches ? 1 : Math.min(1, (now - slidAt) / EASE);
  for (const id of Object.keys(series)) plot(id, ease(slide));
  if (more || slide < 1) frame = requestAnimationFrame(tick);
}

function redraw() {
  if (!frame) frame = requestAnimationFrame(tick);
}

// ── Plots: the last minute of a figure ──────────────────────────────────────────────────────────────────────────

function range(id, values) {
  const known = values.filter((v) => v != null);
  if (!known.length) return [0, 1];
  const top = Math.max(...known);
  if (id === 'memory') {
    // Memory moves little against its size: the plot spans what it did, with room around it.
    const low = Math.min(...known);
    const pad = Math.max((top - low) * 0.25, 32 * 2 ** 20);
    return [Math.max(0, low - pad), top + pad];
  }
  return [0, Math.max(id === 'cpu' ? 10 : 256 * 2 ** 10, top * 1.25)];
}

function plot(id, slide) {
  const canvas = $(id).querySelector('canvas');
  const ratio = window.devicePixelRatio || 1;
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
  if (!w || !h) return;
  if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) {
    canvas.width = Math.round(w * ratio);
    canvas.height = Math.round(h * ratio);
  }
  const g = canvas.getContext('2d');
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  g.clearRect(0, 0, w, h);
  if (!colors) readColors();
  const { ink, faint, back } = colors;

  // The baseline.
  g.globalAlpha = 0.35;
  g.fillStyle = faint;
  g.fillRect(0, h - 1, w, 1);
  g.globalAlpha = 1;

  const values = series[id];
  const r = ranges[id] || { from: range(id, values), to: range(id, values) };
  const low = r.from[0] + (r.to[0] - r.from[0]) * slide;
  const high = r.from[1] + (r.to[1] - r.from[1]) * slide;
  const step = w / (KEEP - 1);
  // The newest sample comes in from the right edge as the rest move one step left.
  const x = (i) => w - (values.length - 1 - i) * step + (1 - slide) * step;
  const y = (v) => 3 + (h - 5) * (1 - (v - low) / (high - low || 1));
  g.save();
  g.beginPath();
  g.rect(0, 0, w, h);
  g.clip();
  let run = [];
  const runs = [];
  values.forEach((v, i) => {
    if (v == null) {
      if (run.length) runs.push(run);
      run = [];
    } else run.push([x(i), y(v)]);
  });
  if (run.length) runs.push(run);
  for (const points of runs) {
    // A soft area under the line where the plot starts at zero (CPU, disk; memory's doesn't), then the line, 2 px.
    if (id !== 'memory') {
      g.beginPath();
      g.moveTo(points[0][0], h - 1);
      for (const [px, py] of points) g.lineTo(px, py);
      g.lineTo(points[points.length - 1][0], h - 1);
      g.closePath();
      g.globalAlpha = 0.12;
      g.fillStyle = ink;
      g.fill();
      g.globalAlpha = 1;
    }
    g.beginPath();
    points.forEach(([px, py], i) => (i ? g.lineTo(px, py) : g.moveTo(px, py)));
    g.lineWidth = 2;
    g.lineJoin = 'round';
    g.lineCap = 'round';
    g.strokeStyle = ink;
    g.stroke();
  }
  g.restore();

  // Under the pointer: the sample nearest it, marked, and what it was.
  const tip = $(id).querySelector('.tip');
  const at = hovered[id];
  if (at == null || !values.length) {
    tip.hidden = true;
    return;
  }
  let i = Math.round(values.length - 1 - (w - at + (1 - slide) * step) / step);
  i = Math.max(0, Math.min(values.length - 1, i));
  while (i < values.length - 1 && values[i] == null) i++;
  const v = values[i];
  if (v == null) {
    tip.hidden = true;
    return;
  }
  g.fillStyle = back;
  g.beginPath();
  g.arc(x(i), y(v), 5, 0, Math.PI * 2);
  g.fill();
  g.fillStyle = ink;
  g.beginPath();
  g.arc(x(i), y(v), 4, 0, Math.PI * 2);
  g.fill();
  const ago = values.length - 1 - i;
  tip.textContent = FORMAT[id](v) + ' · ' + (ago ? S.ago.replace('{n}', String(ago)) : S.now);
  tip.hidden = false;
  const left = Math.max(0, Math.min(w - tip.offsetWidth, x(i) - tip.offsetWidth / 2));
  tip.style.left = left + 'px';
}

function watchPointer(id) {
  const canvas = $(id).querySelector('canvas');
  canvas.addEventListener('mousemove', (e) => {
    hovered[id] = e.offsetX;
    plot(id, 1);
  });
  canvas.addEventListener('mouseleave', () => {
    hovered[id] = null;
    plot(id, 1);
  });
}

// ── Where it goes, and the space on disk ────────────────────────────────────────────────────────────────────────

function row(cells, cls) {
  const r = el('div', 'tr' + (cls ? ' ' + cls : ''));
  r.setAttribute('role', 'row');
  for (const c of cells) {
    c.setAttribute('role', 'cell');
    r.appendChild(c);
  }
  return r;
}

function nameCell(name, what) {
  const c = el('div', 'name');
  c.appendChild(el('div', '', name));
  if (what !== undefined) c.appendChild(el('div', 'what', what));
  return c;
}

function barCell() {
  const c = el('div', 'bar-cell');
  const bar = el('div', 'bar');
  bar.appendChild(el('span'));
  c.appendChild(bar);
  return c;
}

const partRows = {};
const spaceRows = {};
const SPACE = ['profile', 'website', 'caches', 'app'];

function buildTables() {
  $('parts-title').textContent = S.parts;
  $('parts').appendChild(row([el('div'), el('div', 'bar-cell'), el('div', 'num', S.col_memory),
    el('div', 'num', S.col_cpu), el('div', 'num', S.col_disk)], 'head'));
  for (const kind of KINDS) {
    const r = row([nameCell(S['part_' + kind], ''), barCell(), el('div', 'num'), el('div', 'num'), el('div', 'num')]);
    r.dataset.kind = kind;
    r.hidden = true;
    partRows[kind] = r;
    $('parts').appendChild(r);
  }
  $('space-title').textContent = S.space;
  for (const what of SPACE) {
    const r = row([nameCell(S['space_' + what], S['space_' + what + '_what']), barCell(), el('div', 'num', S.measuring)]);
    r.dataset.space = what;
    spaceRows[what] = r;
    $('space').appendChild(r);
  }
  spaceRows.total = row([nameCell(S.space_total), el('div', 'bar-cell'), el('div', 'num', S.measuring)], 'total');
  $('space').appendChild(spaceRows.total);
  $('space-note').textContent = S.space_note;
}

function fillParts(parts, memory) {
  for (const kind of KINDS) {
    const p = parts[kind];
    const r = partRows[kind];
    r.hidden = !p.count;
    if (!p.count) continue;
    const [name, bar, mem, cpu, disk] = r.children;
    name.lastChild.textContent = kind === 'pages'
      ? S.part_pages_what.replace('{n}', String(p.count))
      : S['part_' + kind + '_what'];
    bar.querySelector('span').style.width = (memory ? (100 * p.memory) / memory : 0).toFixed(1) + '%';
    mem.textContent = bytes(p.memory);
    cpu.textContent = p.cpu == null ? '—' : percent(p.cpu);
    disk.textContent = p.disk == null ? '—' : rate(p.disk);
  }
}

function fillSpace(space) {
  if (!space) return;
  const total = SPACE.reduce((sum, k) => sum + space[k], 0);
  for (const k of SPACE) {
    const [, bar, size] = spaceRows[k].children;
    bar.querySelector('span').style.width = (total ? (100 * space[k]) / total : 0).toFixed(1) + '%';
    size.textContent = bytes(space[k]);
  }
  spaceRows.total.children[2].textContent = bytes(total);
}

// ── Samples ─────────────────────────────────────────────────────────────────────────────────────────────────────

async function sample() {
  let s;
  try {
    s = await api('/api/sample', {});
  } catch (e) {
    return;
  }
  samples += 1;
  const parts = {};
  for (const kind of KINDS) parts[kind] = { memory: 0, cpu: null, disk: null, count: 0 };
  let memory = 0;
  for (const p of s.processes) {
    const part = parts[p.kind] || parts.helpers;
    part.memory += p.memory;
    part.count += 1;
    memory += p.memory;
  }
  // CPU and disk activity: what each process did since the last sample (processes that came or went meanwhile
  // count from their next one).
  let cpu = null;
  let read = null;
  let written = null;
  const span = last ? (s.at - last.at) / 1000 : 0;
  if (last && span > 0.2) {
    cpu = 0;
    read = 0;
    written = 0;
    for (const p of s.processes) {
      const was = last.byPid.get(p.pid);
      if (!was) continue;
      const part = parts[p.kind] || parts.helpers;
      const c = (Math.max(0, p.cpu - was.cpu) / 1e9 / span) * 100;
      const r = Math.max(0, p.read - was.read) / span;
      const w = Math.max(0, p.written - was.written) / span;
      part.cpu = (part.cpu || 0) + c;
      part.disk = (part.disk || 0) + r + w;
      cpu += c;
      read += r;
      written += w;
    }
  }
  last = { at: s.at, byPid: new Map(s.processes.map((p) => [p.pid, p])) };

  for (const [id, v] of [['memory', memory], ['cpu', cpu], ['disk', read == null ? null : read + written]]) {
    series[id].push(v);
    if (series[id].length > KEEP) series[id].shift();
    const to = range(id, series[id]);
    ranges[id] = { from: ranges[id] ? ranges[id].to : to, to };
    figure(id, v);
  }
  readColors();
  $('memory').querySelector('.sub').textContent = S.memory_sub.replace('{n}', String(s.processes.length));
  $('cpu').querySelector('.sub').textContent = S.cpu_sub.replace('{cores}', String(s.cores));
  $('disk').querySelector('.sub').textContent = read == null
    ? S.measuring
    : S.disk_sub.replace('{read}', rate(read)).replace('{written}', rate(written));
  fillParts(parts, memory);
  fillSpace(s.space);
  document.body.dataset.samples = String(samples);
  slidAt = performance.now();
  redraw();
}

// Samples only while the page is in front; back in front, CPU and disk start over from the next sample.
function schedule() {
  clearTimeout(timer);
  if (document.visibilityState !== 'visible') return;
  timer = setTimeout(async () => {
    await sample();
    schedule();
  }, EVERY);
}

document.addEventListener('visibilitychange', () => {
  clearTimeout(timer);
  if (document.visibilityState === 'visible') {
    last = null;
    for (const id of Object.keys(series)) series[id].push(null);
    sample().then(schedule);
  }
});

async function start() {
  await loadStrings();
  $('lede').textContent = S.lede;
  for (const id of ['memory', 'cpu', 'disk']) {
    $(id).querySelector('.label').textContent = S[id];
    figure(id, null);
    watchPointer(id);
  }
  buildTables();
  window.addEventListener('resize', () => redraw());
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
    readColors();
    redraw();
  });
  await sample();
  schedule();
}

start();
