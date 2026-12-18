// purowser://play: a small game for when the connection is gone (or any time). The connection dropped its
// packets all over the room, and the cat runs to pick them up. Space, Up or a click jumps (held, higher), and
// once more in the air it pounces. Yarn, a mug, the router and a pile of books are in the way. Everything is
// drawn here, pixel by pixel, in colour or in black and white: no picture file, no network.
'use strict';
// (After shell.js: $, S, api, el, hostOf, loadStrings.)

const W = 288;
const H = 96;
const FLOOR = 80;
const CAT_X = 28;
const canvas = $('game');
const ctx = canvas.getContext('2d');
const still = matchMedia('(prefers-reduced-motion: reduce)');
const dark = matchMedia('(prefers-color-scheme: dark)');

// Where the tab was going when the connection went (the no-connection page passes it): web addresses only.
const wanted = new URLSearchParams(location.search).get('back') || '';
const back = /^https?:\/\//i.test(wanted) ? wanted : '';

// The pictures: one letter a pixel, a colour each (`palette`), `.` nothing.
const HEAD = [
  '.............F......F.',
  '.............FN....NF.',
];
const CAT = {
  run0: [
    ...HEAD,
    'S............FFFFFFFF.',
    'FF...........FFFSSFFF.',
    '.FF..........FFEFFEFF.',
    '..FFFSFFSFFSFFBBNNBBF.',
    '...FFSFFSFFSFFFBBBBFF.',
    '...FFFFFFFFFFFFF......',
    '...FFFFFFFFFFFFF......',
    '...FFFFFFFFFFFFF......',
    '...FFBBBBBBBBBFF......',
    '...FF.FF...FF.FF......',
    '...FF..FF..FF..FF.....',
    '...FF......FF.........',
  ],
  run1: [
    ...HEAD,
    'S............FFFFFFFF.',
    'FF...........FFFSSFFF.',
    '.FF..........FFEFFEFF.',
    '..FFFSFFSFFSFFBBNNBBF.',
    '...FFSFFSFFSFFFBBBBFF.',
    '...FFFFFFFFFFFFF......',
    '...FFFFFFFFFFFFF......',
    '...FFFFFFFFFFFFF......',
    '...FFBBBBBBBBBFF......',
    '...FF.FF...FF.FF......',
    '..FF..FF..FF..FF......',
    '......FF......FF......',
  ],
  up: [
    '.............F......F.',
    'S............FN....NF.',
    'F............FFFFFFFF.',
    'FF...........FFFSSFFF.',
    '.FF..........FFEFFEFF.',
    '..FFFSFFSFFSFFBBNNBBF.',
    '...FFSFFSFFSFFFBBBBFF.',
    '...FFFFFFFFFFFFF......',
    '...FFFFFFFFFFFFF......',
    '...FFFFFFFFFFFFFFF....',
    '..FFFBBBBBBBBBFFFFF...',
    '.FFF.............FF...',
    '.FF...................',
    '......................',
  ],
  sit: [
    ...HEAD,
    '.............FFFFFFFF.',
    '.............FFFSSFFF.',
    '.............FFEFFEFF.',
    '.............FBBNNBBF.',
    '.............FFBBBBFF.',
    '............FFFFBBFFF.',
    '...........FFSFFBBBFF.',
    '..........FFSFFFBBBFF.',
    '..........FFFSFFBBBFF.',
    '.....S....FFFFFFFBFFF.',
    '.....F...FFFFFFFFFFFF.',
    '.....FFFFFFFFFFFBFFBF.',
  ],
};
// Bumped: sitting, eyes shut.
CAT.oops = CAT.sit.map((row) => row.replace(/E/g, 'S'));

const THINGS = {
  yarn: [[
    '...YYYY.....',
    '.YYyYYYYY...',
    '.YyYYYyYY...',
    'YYYYYyYYYY..',
    'YyYYyYYYyY..',
    'YYYyYYYyYY..',
    'YYyYYYyYYY..',
    '.YYYYyYYY...',
    '.YYYyYYYY...',
    '...YYYY.yyyy',
  ], [
    '...YYYY.....',
    '.YYYYyYYY...',
    '.YYYyYYYy...',
    'YYYyYYYyYY..',
    'YYyYYYyYYY..',
    'YyYYYyYYYY..',
    'yYYYyYYYyY..',
    '.YYyYYYyY...',
    '.YyYYYyYY...',
    '...YYYY.yyyy',
  ]],
  mug: [[
    '.ooooooo...',
    'oCCCCCCCo..',
    'oMMMMMMMooo',
    'oMMMMMMMo.o',
    'oMMMMMMMo.o',
    'oMMMMMMMooo',
    'oMMMMMMMo..',
    'oMMMMMMMo..',
    '.ooooooo...',
  ]],
  // The router that lost the connection: its light blinks.
  router: [[
    '.r............r.',
    '.r............r.',
    '.r............r.',
    '.r............r.',
    'RRRRRRRRRRRRRRRR',
    'RRLRRrRRrRRRRRRR',
    'RRRRRRRRRRRRRRRR',
    '..rr........rr..',
  ], [
    '.r............r.',
    '.r............r.',
    '.r............r.',
    '.r............r.',
    'RRRRRRRRRRRRRRRR',
    'RRrRRrRRrRRRRRRR',
    'RRRRRRRRRRRRRRRR',
    '..rr........rr..',
  ]],
  books: [[
    '..TTTTTTTTTp.',
    '..TtttTTTTTp.',
    '..TTTTTTTTTp.',
    '..TTTTTTTTTp.',
    '.KKKKKKKKKKKp',
    '.KKKKKKkkkKKp',
    '.KKKKKKKKKKKp',
    '.KKKKKKKKKKKp',
    'VVVVVVVVVVVp.',
    'VVvvvvVVVVVp.',
    'VVVVVVVVVVVp.',
    'VVVVVVVVVVVp.',
  ]],
  packet: [[
    'PPPPP',
    'P...P',
    'P.P.P',
    'P...P',
    'PPPPP',
  ]],
};

// The score's digits, 3 × 5.
const DIGITS = ['111101101101111', '010110010010111', '111001111100111', '111001111001111', '101101111001001',
  '111100111001111', '111100111101111', '111001001001001', '111101111101111', '111101111001111'];
const PLUS = '000010111010000';

// Four looks: colour or black and white, each for a light and a dark browser.
const LOOKS = {
  color: { sky: '#ffffff', far: '#eceef2', floor: '#8a8f98', dust: '#dfe2e7', ink: '#5d636c',
    F: '#e8893a', S: '#b8622a', B: '#f7dcc0', E: '#2a2a2e', N: '#e8798b',
    Y: '#5b8def', y: '#3a66c4', M: '#f4f1ea', o: '#8d877e', C: '#7a4e33',
    R: '#6f7680', r: '#4a4f57', L: '#e5484d',
    T: '#2a9d8f', t: '#bfe6e0', K: '#d9534f', k: '#f3c4c2', V: '#7566d6', v: '#d2ccf5', p: '#e8e2d5',
    P: '#17a673' },
  colorDark: { sky: '#1b1d22', far: '#2a2d34', floor: '#6b6f78', dust: '#33363d', ink: '#a9aeb8',
    F: '#f0a050', S: '#c47434', B: '#f6d6b0', E: '#16181c', N: '#f08a9a',
    Y: '#7aa7ff', y: '#4d7be0', M: '#d9d4cc', o: '#8f8a82', C: '#8a5a3c',
    R: '#aab0ba', r: '#6d727b', L: '#ff5f57',
    T: '#3fb8a6', t: '#bfeee6', K: '#e0605a', k: '#f6c9c6', V: '#8b7be8', v: '#d6d0fa', p: '#efe9dc',
    P: '#6fe3b0' },
  mono: { sky: '#ffffff', far: '#eeeeee', floor: '#555555', dust: '#dddddd', ink: '#555555',
    F: '#555555', S: '#2b2b2b', B: '#9a9a9a', E: '#ffffff', N: '#2b2b2b',
    Y: '#8a8a8a', y: '#2b2b2b', M: '#ffffff', o: '#555555', C: '#2b2b2b',
    R: '#555555', r: '#2b2b2b', L: '#ffffff',
    T: '#555555', t: '#e4e4e4', K: '#2b2b2b', k: '#e4e4e4', V: '#555555', v: '#e4e4e4', p: '#e4e4e4',
    P: '#2b2b2b' },
  monoDark: { sky: '#161616', far: '#262626', floor: '#b4b4b4', dust: '#333333', ink: '#b4b4b4',
    F: '#b4b4b4', S: '#7a7a7a', B: '#e6e6e6', E: '#161616', N: '#4a4a4a',
    Y: '#8a8a8a', y: '#e6e6e6', M: '#161616', o: '#b4b4b4', C: '#e6e6e6',
    R: '#b4b4b4', r: '#e6e6e6', L: '#161616',
    T: '#b4b4b4', t: '#4a4a4a', K: '#e6e6e6', k: '#4a4a4a', V: '#b4b4b4', v: '#4a4a4a', p: '#4a4a4a',
    P: '#e6e6e6' },
};

let mono = false;

function palette() {
  return LOOKS[(mono ? 'mono' : 'color') + (dark.matches ? 'Dark' : '')];
}

let state = 'ready'; // ready | running | paused | over
let best = 0;
let frame = 0;
let speed = 0;
let distance = 0;
let packets = 0;
let things = [];
let pops = [];
let next = 0;
let cat = { y: FLOOR, vy: 0, jumps: 0, rise: 0 };
let held = false;
let last = 0;
let carry = 0;

function px(x, y, w, h, c) {
  ctx.fillStyle = c;
  ctx.fillRect(Math.round(x), Math.round(y), w, h);
}

// A picture with its top left at (x, y): each row's runs of one colour, a rectangle each.
function picture(rows, x, y, c) {
  for (let j = 0; j < rows.length; j++) {
    const row = rows[j];
    let i = 0;
    while (i < row.length) {
      const ch = row[i];
      let n = 1;
      while (i + n < row.length && row[i + n] === ch) n += 1;
      if (ch !== '.') px(x + i, y + j, n, 1, c[ch]);
      i += n;
    }
  }
}

function glyph(bits, x, y, c) {
  for (let i = 0; i < 15; i++) {
    if (bits[i] === '1') px(x + (i % 3), y + Math.floor(i / 3), 1, 1, c);
  }
}

// A number, its right end at x (`left`: its left end).
function number(n, x, y, c, plus, left) {
  const text = String(n);
  let at = left ? x : x - text.length * 4 + 1;
  if (plus) glyph(PLUS, at - 4, y, c);
  for (const d of text) {
    glyph(DIGITS[Number(d)], at, y, c);
    at += 4;
  }
}

function size(kind) {
  const rows = THINGS[kind][0];
  return [rows[0].length, rows.length];
}

function drawThing(t, c) {
  const frames = THINGS[t.kind];
  const [, h] = size(t.kind);
  if (t.kind === 'packet') {
    const bob = still.matches ? 0 : Math.round(Math.sin((frame + t.x) / 10));
    picture(frames[0], Math.round(t.x), Math.round(t.y) + bob, c);
    return;
  }
  // Yarn rolls with the floor; the router's light blinks.
  const which = t.kind === 'yarn' ? Math.floor(distance / 8) % 2
    : t.kind === 'router' ? Math.floor(frame / 24) % 2 : 0;
  picture(frames[still.matches ? 0 : which % frames.length], Math.round(t.x), FLOOR - h, c);
  if (t.kind === 'mug' && !still.matches) {
    const up = Math.floor(frame / 12) % 3;
    px(Math.round(t.x) + 3, FLOOR - h - 2 - up, 1, 2, c.dust);
    px(Math.round(t.x) + 5, FLOOR - h - 3 - ((up + 1) % 3), 1, 2, c.dust);
  }
}

// The room behind, a quarter as fast: a window, two frames on the wall, a socket.
function drawRoom(c) {
  const shift = still.matches ? 0 : distance * 0.25;
  const outline = (x, y, w, h) => {
    px(x, y, w, 1, c.far); px(x, y + h - 1, w, 1, c.far);
    px(x, y, 1, h, c.far); px(x + w - 1, y, 1, h, c.far);
  };
  const period = 300;
  for (let k = -1; k <= 1; k++) {
    const x0 = Math.round(k * period - (shift % period));
    outline(x0 + 30, 18, 26, 30); // the window
    px(x0 + 42, 18, 2, 30, c.far);
    px(x0 + 30, 32, 26, 2, c.far);
    outline(x0 + 110, 26, 16, 12);
    outline(x0 + 190, 20, 12, 16);
    px(x0 + 250, 62, 5, 7, c.far); // the socket
  }
}

function spawn() {
  // Harder things come with speed.
  const kinds = speed < 2.8 ? ['yarn', 'mug'] : speed < 3.6 ? ['yarn', 'mug', 'router'] : ['yarn', 'mug', 'router', 'books'];
  const kind = kinds[Math.floor(Math.random() * kinds.length)];
  const [w] = size(kind);
  things.push({ kind, x: W + 4, y: 0 });
  // A packet now and then: over the thing (a well-timed jump takes it) or in the gap after it.
  const roll = Math.random();
  if (roll < 0.35) {
    things.push({ kind: 'packet', x: W + 4 + w / 2 - 2, y: FLOOR - 34 - Math.random() * 12 });
  } else if (roll < 0.7) {
    things.push({ kind: 'packet', x: W + 50 + Math.random() * 30, y: FLOOR - 22 - Math.random() * 30 });
  }
  // The next one no nearer than a jump carries, and a moment to see it.
  next = speed * 36 + 44 + Math.random() * 90;
}

function reset() {
  cat = { y: FLOOR, vy: 0, jumps: 0, rise: 0 };
  things = [];
  pops = [];
  speed = 2.2;
  distance = 0;
  packets = 0;
  next = 70;
}

function score() {
  return Math.floor(distance / 10) + packets * 5;
}

function jump() {
  if (state === 'ready' || state === 'over') {
    reset();
    state = 'running';
    showHint('');
    return;
  }
  if (state === 'paused') {
    state = 'running';
    showHint('');
    return;
  }
  // From the floor, a jump; in the air, one pounce.
  if (cat.jumps < 2) {
    cat.vy = cat.jumps === 0 ? -5 : -4.2;
    cat.rise = cat.jumps === 0 ? 10 : 0;
    cat.jumps += 1;
  }
}

function step() {
  frame += 1;
  if (state !== 'running') return;
  speed = Math.min(5.5, speed + 0.001);
  distance += speed;
  next -= speed;
  if (next <= 0) spawn();
  // A held jump rises longer.
  const g = held && cat.rise > 0 && cat.vy < 0 ? 0.16 : 0.36;
  if (cat.rise > 0) cat.rise -= 1;
  cat.vy += g;
  cat.y += cat.vy;
  if (cat.y >= FLOOR) {
    cat.y = FLOOR;
    cat.vy = 0;
    cat.jumps = 0;
  }
  for (const t of things) t.x -= speed;
  for (const p of pops) p.age += 1;
  pops = pops.filter((p) => p.age < 36);
  things = things.filter((t) => t.x > -24 && !t.taken);
  // The cat's box, a little inside its picture (a brush past a corner is forgiven).
  const cl = CAT_X + 5;
  const cr = CAT_X + 19;
  const ct = cat.y - 10;
  const cb = cat.y;
  for (const t of things) {
    const [w, h] = size(t.kind);
    const packet = t.kind === 'packet';
    const top = packet ? t.y : FLOOR - h;
    const inset = packet ? -2 : 1; // packets are generous, things forgiving
    const hit = cl < t.x + w - inset && cr > t.x + inset && ct < top + h - inset && cb > top + inset;
    if (!hit) continue;
    if (packet) {
      t.taken = true;
      packets += 1;
      pops.push({ x: t.x, y: t.y, age: 0 });
    } else {
      over();
      return;
    }
  }
}

function over() {
  state = 'over';
  const s = score();
  if (s > best) {
    best = s;
    api('/api/best', { score: s }).catch(() => {});
  }
  showHint(S.again);
  showBest();
}

function draw() {
  const c = palette();
  px(0, 0, W, H, c.sky);
  drawRoom(c);
  px(0, FLOOR, W, 1, c.floor);
  // The floor's grain, as fast as the floor.
  for (let i = 0; i < 18; i++) {
    const x = (((i * 41 - distance) % W) + W) % W;
    px(x, FLOOR + 4 + (i % 3) * 4, 2 + (i % 2) * 2, 1, c.dust);
  }
  for (const t of things) drawThing(t, c);
  for (const p of pops) number(5, p.x + 8, p.y - 4 - Math.floor(p.age / 4), c.P, true);
  const pose = state === 'over' ? 'oops'
    : state !== 'running' ? 'sit'
    : cat.y < FLOOR ? 'up'
    : Math.floor(distance / 9) % 2 ? 'run1' : 'run0';
  picture(CAT[pose], CAT_X, Math.round(cat.y) - 14, c);
  // The score, top right: packets taken, then the count.
  number(score(), W - 6, 6, c.ink, false);
  if (packets) {
    picture(THINGS.packet[0], W - 58, 6, c);
    number(packets, W - 51, 6, c.P, false, true);
  }
}

function loop(now) {
  // A fixed step (60 a second) whatever the screen's rate.
  carry += Math.min(100, now - (last || now));
  last = now;
  while (carry >= 1000 / 60) {
    step();
    carry -= 1000 / 60;
  }
  draw();
  requestAnimationFrame(loop);
}

function showHint(text) {
  $('hint').textContent = text || ' ';
}

function showBest() {
  $('best').textContent = best ? S.best.replace('{score}', String(best)) : '';
}

// The two looks' switch: the one in use is the pressed one.
function showLook() {
  $('look-color').setAttribute('aria-checked', String(!mono));
  $('look-mono').setAttribute('aria-checked', String(mono));
}

function setLook(value) {
  if (mono === value) return;
  mono = value;
  showLook();
  api('/api/look', { mono }).catch(() => {});
}

// The canvas grown by whole pixels to the room the page has.
function fit() {
  const room = document.documentElement.clientWidth - 48;
  const scale = Math.max(1, Math.min(4, Math.floor(room / W)));
  canvas.style.width = W * scale + 'px';
  canvas.style.height = H * scale + 'px';
}

// Under the game, when the tab came here from a page it could not reach: is the connection back?
function connection() {
  const line = $('connection');
  line.replaceChildren();
  line.hidden = !back;
  if (!back) return;
  if (navigator.onLine) {
    line.appendChild(el('span', '', S.online + ' '));
    const a = el('a', '', S.open.replace('{host}', hostOf(back)));
    a.href = back;
    line.appendChild(a);
  } else {
    line.appendChild(el('span', '', S.offline));
  }
}

function pause() {
  if (state !== 'running') return;
  state = 'paused';
  showHint(S.paused);
}

async function start() {
  await loadStrings();
  canvas.width = W;
  canvas.height = H;
  ctx.imageSmoothingEnabled = false;
  canvas.setAttribute('aria-label', S.picture);
  try {
    const kept = await api('/api/best', {});
    best = kept.best || 0;
    mono = !!kept.mono;
  } catch (e) {
    best = 0;
  }
  showHint(S.start);
  showBest();
  $('keys').textContent = S.keys;
  $('look-color').textContent = S.color;
  $('look-mono').textContent = S.mono;
  $('look-color').addEventListener('click', () => setLook(false));
  $('look-mono').addEventListener('click', () => setLook(true));
  showLook();
  connection();
  addEventListener('online', connection);
  addEventListener('offline', connection);
  fit();
  addEventListener('resize', fit);
  const jumps = (e) => e.key === ' ' || e.key === 'ArrowUp';
  document.addEventListener('keydown', (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    // Space on one of the page's buttons presses it.
    if (e.target instanceof HTMLButtonElement || e.target instanceof HTMLAnchorElement) return;
    if (jumps(e)) {
      e.preventDefault();
      if (!e.repeat) jump();
      held = true;
    } else if (e.key === 'p' || e.key === 'P' || e.key === 'Escape') {
      pause();
    } else if (e.key === 'c' || e.key === 'C') {
      setLook(!mono);
    }
  });
  document.addEventListener('keyup', (e) => {
    if (jumps(e)) held = false;
  });
  canvas.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    jump();
    held = true;
  });
  addEventListener('pointerup', () => { held = false; });
  // Out of sight, the game waits.
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) pause();
  });
  requestAnimationFrame(loop);
}

start();
