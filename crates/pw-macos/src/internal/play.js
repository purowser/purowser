// purowser://play: a small game for when the connection is gone (or any time). Out in space, the cat runs across
// the ground catching meteors as they drift down. Space, Up or a click jumps (held, higher), and once more in the
// air it pounces. Yarn, a mug, the router and a pile of books are in the way. Everything is drawn here, pixel by
// pixel, in colour or in black and white: no picture file, no network. The screen fills the page: whole pixels,
// as many as the width takes (at least 272 across), the sky growing to the page's height.
'use strict';
// (After shell.js: $, S, api, el, hostOf, loadStrings.)

/// The fewest of the game's pixels across: a narrower page shows them smaller, never fewer. Half of what the
/// smallest window gives a page (544 points), so that window still shows each pixel as two.
const ACROSS = 272;
/// Ground under the floor line (pixels).
const GROUND = 22;
const CAT_X = 28;
const canvas = $('game');
const ctx = canvas.getContext('2d');
const still = matchMedia('(prefers-reduced-motion: reduce)');

// The screen's size in the game's pixels, and how big each is on the page (`fit`).
let W = ACROSS;
let H = 120;
let FLOOR = H - GROUND;
let scale = 1;

// Shown in place of a page the tab couldn't reach for want of a connection, the browser says which (web
// addresses only) and what the system said.
const given = new URLSearchParams(location.search);
const wanted = given.get('back') || '';
const back = /^https?:\/\//i.test(wanted) ? wanted : '';
const why = back ? given.get('why') || '' : '';
// The browser found there is no connection (that's why it shows the game here): so until the system says it is
// back, whatever `navigator.onLine` said at first.
let offline = !!back;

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
};

// The best score's mark, beside it under the count.
const TROPHY = [
  'BBBBB',
  'BBBBB',
  '.BBB.',
  '..B..',
  '.BBB.',
];

// The score's digits, 3 × 5.
const DIGITS = ['111101101101111', '010110010010111', '111001111100111', '111001111001111', '101101111001001',
  '111100111001111', '111100111101111', '111001001001001', '111101111101111', '111101111001111'];
const PLUS = '000010111010000';

// Two looks. The sprites' letters, and the sky's, the ground's and a meteor's colours by name.
const LOOKS = {
  color: { sky: '#0b1026',
    ring: '#c9a26b', planet: '#e39b62', planetLit: '#f5c08a', planetDark: '#a8603a',
    earth: '#3d7bd9', earthLand: '#4fb36b', earthDark: '#244b8f',
    dust: '#262c48', floor: '#6b7290', ink: '#e8ecff', dim: '#8a93b8', gold: '#ffd166',
    core: '#fff6d6', glow: '#ffc35c', trail1: '#ff9a3c', trail2: '#d8572a', trail3: '#7a3326',
    F: '#f0a050', S: '#c47434', B: '#f6d6b0', E: '#16181c', N: '#f08a9a',
    Y: '#7aa7ff', y: '#4d7be0', M: '#e8e3da', o: '#9a948b', C: '#8a5a3c',
    R: '#aab0ba', r: '#6d727b', L: '#ff5f57',
    T: '#3fb8a6', t: '#bfeee6', K: '#e0605a', k: '#f6c9c6', V: '#8b7be8', v: '#d6d0fa', p: '#efe9dc' },
  mono: { sky: '#000000',
    ring: '#7a7a7a', planet: '#8a8a8a', planetLit: '#c4c4c4', planetDark: '#4a4a4a',
    earth: '#9a9a9a', earthLand: '#d0d0d0', earthDark: '#555555',
    dust: '#333333', floor: '#b4b4b4', ink: '#ffffff', dim: '#8a8a8a', gold: '#ffffff',
    core: '#ffffff', glow: '#d6d6d6', trail1: '#b4b4b4', trail2: '#7a7a7a', trail3: '#4a4a4a',
    F: '#b4b4b4', S: '#7a7a7a', B: '#e6e6e6', E: '#161616', N: '#4a4a4a',
    Y: '#8a8a8a', y: '#e6e6e6', M: '#161616', o: '#b4b4b4', C: '#e6e6e6',
    R: '#b4b4b4', r: '#e6e6e6', L: '#161616',
    T: '#b4b4b4', t: '#4a4a4a', K: '#e6e6e6', k: '#4a4a4a', V: '#b4b4b4', v: '#4a4a4a', p: '#4a4a4a' },
};

// Black and white unless chosen otherwise; colour comes back with the connection, if the look wasn't chosen.
let mono = true;
let chosen = false;
// The colour coming in (or going): the new look drawn over the old from the left, `wipe` of the way (1: done).
let wipe = 1;

function palette() {
  return LOOKS[mono ? 'mono' : 'color'];
}

let state = 'ready'; // ready | running | paused | over
let best = 0;
let frame = 0;
let speed = 0;
let distance = 0;
let meteors = 0;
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
      if (ch !== '.') px(x + i, y + j, n, 1, c[ch] || c.gold);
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

// A meteor, 5 × 5 with its glow, its top left at (x, y); its tail behind it, up and to the right.
const METEOR = 5;
function meteor(x, y, c) {
  x = Math.round(x);
  y = Math.round(y);
  const tail = [c.trail1, c.trail1, c.trail2, c.trail2, c.trail3, c.trail3];
  tail.forEach((colour, i) => px(x + 4 + i, y + 1 - Math.floor((i + 1) / 2), 1, 1, colour));
  px(x + 2, y, 1, 1, c.glow);
  px(x, y + 2, 1, 1, c.glow);
  px(x + 4, y + 2, 1, 1, c.glow);
  px(x + 2, y + 4, 1, 1, c.glow);
  px(x + 1, y + 1, 3, 3, c.glow);
  px(x + 2, y + 1, 1, 3, c.core);
  px(x + 1, y + 2, 3, 1, c.core);
}

function size(kind) {
  if (kind === 'meteor') return [METEOR, METEOR];
  const rows = THINGS[kind][0];
  return [rows[0].length, rows.length];
}

// A meteor's top: it keeps its height above the floor (`alt`), which a resize moves.
function meteorTop(t) {
  return FLOOR - t.alt - METEOR;
}

function drawThing(t, c) {
  if (t.kind === 'meteor') {
    const bob = still.matches ? 0 : Math.round(Math.sin((frame + t.x) / 9));
    meteor(t.x, meteorTop(t) + bob, c);
    return;
  }
  const frames = THINGS[t.kind];
  const [, h] = size(t.kind);
  // Yarn rolls with the floor; the router's light blinks.
  const which = t.kind === 'yarn' ? Math.floor(distance / 8) % 2
    : t.kind === 'router' ? Math.floor(frame / 24) % 2 : 0;
  picture(frames[still.matches ? 0 : which % frames.length], Math.round(t.x), FLOOR - h, c);
  if (t.kind === 'mug' && !still.matches) {
    const up = Math.floor(frame / 12) % 3;
    px(Math.round(t.x) + 3, FLOOR - h - 2 - up, 1, 2, c.dim);
    px(Math.round(t.x) + 5, FLOOR - h - 3 - ((up + 1) % 3), 1, 2, c.dim);
  }
}

// A disc, lit from the upper left: each row's run, split where the light ends and the shade begins.
function disc(cx, cy, r, base, lit, dark) {
  for (let dy = -r; dy <= r; dy++) {
    const half = Math.floor(Math.sqrt(r * r - dy * dy));
    for (let dx = -half; dx <= half; dx++) {
      const light = dx + dy;
      px(cx + dx, cy + dy, 1, 1, light < -r * 0.5 ? lit : light > r * 0.6 ? dark : base);
    }
  }
}

// The sky: plain, with a ringed planet and a small blue one, both slower than the ground.
function drawSky(c) {
  px(0, 0, W, H, c.sky);
  const moving = !still.matches;
  // Where something far off is now: drifting left, slower than the ground, and round again past the edge.
  const span = W + 80;
  const across = (x, speedOf) => {
    const at = x + 40 - (moving ? distance * speedOf : 0);
    return Math.round((((at % span) + span) % span) - 40);
  };
  // The ringed planet: the ring's far half behind it, the near half in front (a tilted ellipse).
  const pxr = across(W * 0.74, 0.03);
  const py = Math.round(Math.min(FLOOR * 0.36, 44));
  const ring = (front) => {
    const seen = new Set();
    for (let k = 0; k < 160; k++) {
      const a = (k / 160) * Math.PI * 2;
      if (Math.sin(a) > 0 !== front) continue;
      const ex = 19 * Math.cos(a);
      const ey = 4 * Math.sin(a);
      const x = Math.round(ex * 0.96 + ey * 0.28);
      const y = Math.round(ey * 0.96 - ex * 0.28);
      if (seen.has(x * 100 + y)) continue;
      seen.add(x * 100 + y);
      px(pxr + x, py + y, 1, 1, c.ring);
    }
  };
  ring(false);
  disc(pxr, py, 10, c.planet, c.planetLit, c.planetDark);
  ring(true);
  // The blue one, far off.
  const ex = across(W * 0.2, 0.015);
  const ey = Math.round(Math.min(FLOOR * 0.22, 26));
  disc(ex, ey, 5, c.earth, c.earthLand, c.earthDark);
  px(ex - 2, ey - 1, 2, 1, c.earthLand);
  px(ex + 1, ey + 2, 2, 1, c.earthLand);
}

// The ground: a line and its grain, as fast as the run, on the sky's own colour.
function drawGround(c) {
  px(0, FLOOR, W, 1, c.floor);
  for (let i = 0; i < Math.ceil(W / 16); i++) {
    const x = (((i * 41 - distance) % W) + W) % W;
    px(x, FLOOR + 4 + (i % 3) * 4, 2 + (i % 2) * 2, 1, c.dust);
  }
}

function spawn() {
  // Harder things come with speed.
  const kinds = speed < 2.8 ? ['yarn', 'mug'] : speed < 3.6 ? ['yarn', 'mug', 'router'] : ['yarn', 'mug', 'router', 'books'];
  const kind = kinds[Math.floor(Math.random() * kinds.length)];
  const [w] = size(kind);
  things.push({ kind, x: W + 4 });
  // A meteor now and then: over the thing (a well-timed jump takes it) or in the gap after it.
  const roll = Math.random();
  if (roll < 0.35) {
    things.push({ kind: 'meteor', x: W + 4 + w / 2 - 2, alt: 30 + Math.random() * 12 });
  } else if (roll < 0.7) {
    things.push({ kind: 'meteor', x: W + 50 + Math.random() * 30, alt: 16 + Math.random() * 30 });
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
  meteors = 0;
  next = 70;
}

function score() {
  return Math.floor(distance / 10) + meteors * 5;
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
  if (wipe < 1) wipe = Math.min(1, wipe + 1 / 40);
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
  for (const t of things) {
    t.x -= speed;
    // Meteors sink as they come, never to the ground.
    if (t.kind === 'meteor') t.alt = Math.max(8, t.alt - 0.04);
  }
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
    const caught = t.kind === 'meteor';
    const top = caught ? meteorTop(t) : FLOOR - h;
    const inset = caught ? -2 : 1; // meteors are generous, things forgiving
    const hit = cl < t.x + w - inset && cr > t.x + inset && ct < top + h - inset && cb > top + inset;
    if (!hit) continue;
    if (caught) {
      t.taken = true;
      meteors += 1;
      pops.push({ x: t.x, alt: t.alt, age: 0 });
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
  if (wipe >= 1 || still.matches) {
    scene(palette());
  } else {
    // The look before, then the new one over it as far as the wipe has come.
    scene(LOOKS[mono ? 'color' : 'mono']);
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, Math.round(W * wipe), H);
    ctx.clip();
    scene(palette());
    ctx.restore();
  }
  middle(palette());
}

function scene(c) {
  drawSky(c);
  drawGround(c);
  for (const t of things) drawThing(t, c);
  for (const p of pops) number(5, p.x + 8, FLOOR - p.alt - 9 - Math.floor(p.age / 4), c.gold, true);
  const pose = state === 'over' ? 'oops'
    : state !== 'running' ? 'sit'
    : cat.y < FLOOR ? 'up'
    : Math.floor(distance / 9) % 2 ? 'run1' : 'run0';
  picture(CAT[pose], CAT_X, Math.round(cat.y) - 14, c);
  // Top right: the meteors caught and the count (none before the first run); under them, the best score.
  if (state !== 'ready' || score()) number(score(), W - 6, 6, c.ink, false);
  if (meteors) {
    meteor(W - 66, 6, c);
    number(meteors, W - 53, 6, c.gold, false, true);
  }
  if (best) {
    const right = W - 6;
    const digits = String(best).length * 4 - 1;
    picture(TROPHY, right - digits - 7, 14, { B: c.dim });
    number(best, right, 14, c.dim, false);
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
  $('hint').textContent = text;
  $('hint').hidden = !text;
}

// The space bar, as a key: pressed now and then (not for those who asked for less motion).
function spaceKey(cx, y, c) {
  const down = !still.matches && frame % 60 < 10 ? 1 : 0;
  const x = cx - 14;
  y += down;
  px(x + 1, y, 26, 1, c.ink);
  px(x, y + 1, 1, 7, c.ink);
  px(x + 27, y + 1, 1, 7, c.ink);
  px(x + 1, y + 8, 26, 1, c.ink);
  if (!down) px(x + 1, y + 9, 26, 1, c.dim);
  // Its mark: a wide U.
  px(x + 9, y + 3, 1, 3, c.ink);
  px(x + 18, y + 3, 1, 3, c.ink);
  px(x + 9, y + 5, 10, 1, c.ink);
}

// The middle of the screen while no run goes on: before the first, a big 404; when paused, two bars; and the space
// bar that starts, goes on or runs again.
function middle(c) {
  if (state === 'running') return;
  const cx = Math.round(W / 2);
  let y = Math.round(Math.max(12, FLOOR * 0.3));
  if (state === 'ready') {
    const k = 4;
    const width = 3 * 3 * k + 2 * k;
    let x = cx - Math.round(width / 2);
    for (const d of '404') {
      const bits = DIGITS[Number(d)];
      for (let i = 0; i < 15; i++) {
        if (bits[i] === '1') px(x + (i % 3) * k, y + Math.floor(i / 3) * k, k, k, c.ink);
      }
      x += 3 * k + k;
    }
    y += 5 * k + 10;
  } else if (state === 'paused') {
    px(cx - 6, y, 4, 14, c.ink);
    px(cx + 2, y, 4, 14, c.ink);
    y += 24;
  }
  spaceKey(cx, y, c);
}

// The best score, for those who don't see the screen (the screen shows it as a trophy and digits).
function showBest() {
  $('best').textContent = best ? S.best.replace('{score}', String(best)) : '';
}

// The two looks' switch: the one in use is the pressed one; the page around the screen takes the sky's colour.
function showLook() {
  $('look-color').setAttribute('aria-checked', String(!mono));
  $('look-mono').setAttribute('aria-checked', String(mono));
  document.documentElement.style.background = palette().sky;
  document.documentElement.dataset.look = mono ? 'mono' : 'color';
}

// A look the user picked: theirs from now on (kept; the connection coming back leaves it).
function setLook(value) {
  chosen = true;
  api('/api/look', { mono: value }).catch(() => {});
  turn(value);
}

function turn(value) {
  if (mono === value) return;
  mono = value;
  wipe = 0;
  showLook();
}

// The screen fills the page: whole pixels, as big as `ACROSS` of them across allows; the sky takes the height.
function fit() {
  const across = document.documentElement.clientWidth;
  const down = document.documentElement.clientHeight;
  scale = Math.max(1, Math.floor(across / ACROSS));
  W = Math.ceil(across / scale);
  H = Math.max(GROUND + 60, Math.ceil(down / scale));
  const was = FLOOR;
  FLOOR = H - GROUND;
  cat.y += FLOOR - was;
  canvas.width = W;
  canvas.height = H;
  ctx.imageSmoothingEnabled = false;
  canvas.style.width = W * scale + 'px';
  canvas.style.height = H * scale + 'px';
  draw();
}

// In place of a page the tab couldn't reach: there is no connection, what the system said and where; once the
// connection is back, that page again. It is opened by itself when the connection comes back before a run
// started (never in the middle of one, never just because the page opened online).
function connection() {
  const line = $('connection');
  line.replaceChildren();
  line.hidden = !back;
  if (!back) return;
  if (!offline) {
    line.appendChild(el('span', '', S.online + ' '));
    const a = el('a', '', S.open.replace('{host}', hostOf(back)));
    a.href = back;
    a.addEventListener('click', (e) => {
      e.preventDefault();
      goBack();
    });
    line.appendChild(a);
  } else {
    line.appendChild(el('span', '', S.offline.replace('{host}', hostOf(back))));
    // What the system said, for whoever wants it.
    line.title = why;
  }
}

// The page the tab was going to, in this place (not a step more in the tab's history).
function goBack() {
  location.replace(back);
}

function cameBack() {
  offline = false;
  // Colour again, while the run goes on, unless the user picked a look.
  if (!chosen) turn(false);
  connection();
  if (back && state === 'ready') goBack();
}

function pause() {
  if (state !== 'running') return;
  state = 'paused';
  showHint(S.paused);
}

async function start() {
  await loadStrings();
  canvas.setAttribute('aria-label', S.picture);
  try {
    const kept = await api('/api/best', {});
    best = kept.best || 0;
    if (typeof kept.mono === 'boolean') {
      chosen = true;
      mono = kept.mono;
    }
  } catch (e) {
    best = 0;
  }
  fit();
  addEventListener('resize', fit);
  showHint(S.start);
  showBest();
  $('keys').textContent = S.keys;
  for (const [id, name] of [['look-color', S.color], ['look-mono', S.mono]]) {
    $(id).setAttribute('aria-label', name);
    $(id).title = name;
  }
  for (const [id, value] of [['look-color', false], ['look-mono', true]]) {
    const button = $(id);
    // A click keeps the keyboard where it was: Space goes on jumping, not pressing the button again.
    button.addEventListener('pointerdown', (e) => e.preventDefault());
    button.addEventListener('click', () => setLook(value));
  }
  showLook();
  connection();
  addEventListener('online', cameBack);
  addEventListener('offline', () => {
    offline = true;
    connection();
  });
  if (back) document.title = hostOf(back);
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
