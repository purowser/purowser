// purowser://journal: what agents did, one piece of work after the other, the latest first. Choose one and read its
// steps; a step opens. Keep it, delete it, or have it made into a workflow, a test or a program. The browser reads the
// journal; names and addresses come from web pages: they are only ever set as text.
'use strict';
// (After shell.js.)

const SOME = 60;    // pieces of work listed at first, and added by Show more
const STEPS = 300;  // steps shown at first, and added by Show more
const FILTERS = ['all', 'asked', 'sent', 'failed', 'kept'];

let works = [];
let more = false;
let filter = 'all';
let limit = SOME;
let chosen = null;        // the id of the piece of work shown
let shown = null;         // what the browser said of it: { work, rows, tabs, all }
let steps = STEPS;
let opened = new Set();   // the steps that are open
let tab = null;           // the tab whose steps are made into something, when there are several
let made = null;          // what came of the last export
let making = false;
let naming = null;        // the form that asks for a workflow's name
let version = -1;
let wanted = null;      // a piece of work the browser asked for, until the list goes that far
let drawn = ['', ''];   // the list and the work as they were last drawn, so that nothing moves when nothing changed
let turn = 0;           // the list asked for last
let told = 0;           // the last one that was answered
const VIEW = crypto.randomUUID();   // (another window may show this page too)
let searchTimer = 0;

const fill = (words, values) => words.replace(/\{(\w+)\}/g, (m, k) => (k in values ? String(values[k]) : m));
const number = (n) => Number(n).toLocaleString(S.lang);
const counted = (key, n, values) => fill(n === 1 && S[key + '_one'] ? S[key + '_one'] : S[key], { n: number(n), ...values });

const SIGNS = {
  link: 'M6.6 9.4l2.8-2.8M7.4 4.6l1.2-1.2a2.83 2.83 0 014 4l-1.2 1.2M8.6 11.4l-1.2 1.2a2.83 2.83 0 01-4-4l1.2-1.2',
  button: 'M3.75 4.5h8.5a2 2 0 012 2v3a2 2 0 01-2 2h-8.5a2 2 0 01-2-2v-3a2 2 0 012-2zM5.5 8h5',
  field: 'M2.75 4.5h10.5a1 1 0 011 1v5a1 1 0 01-1 1H2.75a1 1 0 01-1-1v-5a1 1 0 011-1zM4.5 6.75v2.5',
  choice: 'M8 2.25a5.75 5.75 0 110 11.5 5.75 5.75 0 010-11.5zM5.5 8.25l1.75 1.75 3.25-3.75',
  group: 'M2.5 4.5h11M2.5 8h11M2.5 11.5h7',
  menu: 'M2.75 4.5h10.5a1 1 0 011 1v5a1 1 0 01-1 1H2.75a1 1 0 01-1-1v-5a1 1 0 011-1zM9.25 7.25L10.75 9l1.5-1.75',
  covered: 'M2.25 2.25h7.5v7.5h-7.5zM6.25 11.75v2h7.5v-7.5h-2',
  hand: 'M5 8V4.1a1 1 0 012 0V7m0-3.9V3a1 1 0 012 0v4m0-3.2a1 1 0 012 0V8m0-2.2a1 1 0 012 0v3.7a4.25 4.25 0 01-4.25 4.25h-.5a4.5 4.5 0 01-3.6-1.8L3 9.9a1.05 1.05 0 011.6-1.35L5 9',
  more: 'M7 2.75a4.25 4.25 0 110 8.5 4.25 4.25 0 010-8.5zM10.25 10.25l3.25 3.25',
  no: 'M8 2.25a5.75 5.75 0 110 11.5 5.75 5.75 0 010-11.5zM8 5v3.75M8 11v.01',
  down: 'M8 3v9.5M4 8.75l4 4 4-4',
  send: 'M8 13V3.5M4 7.25l4-4 4 4',
  person: 'M8 2.5a2.6 2.6 0 110 5.2 2.6 2.6 0 010-5.2zM3 13.5a5 5 0 0110 0',
  key: 'M13 4v3.25a1.75 1.75 0 01-1.75 1.75H3.25M5.75 6.25L3 9l2.75 2.75',
  play: 'M5 3.25l7.5 4.75L5 12.75z',
  code: 'M6 4.5L2.5 8 6 11.5M10 4.5L13.5 8 10 11.5',
  frame: 'M2.25 3.25h11.5v9.5H2.25zM2.25 6h11.5',
  close: 'M4 4l8 8M12 4l-8 8',
  back: 'M9.75 3.5L5.25 8l4.5 4.5',
  next: 'M6.25 3.5L10.75 8l-4.5 4.5',
  keep: 'M4.25 2.5h7.5v11L8 10.6l-3.75 2.9z',
};
const sign = (name) => {
  const s = svg([SIGNS[name] || SIGNS.button]);
  s.classList.add('sign');
  return s;
};

function button(cls, words, id, press) {
  const b = el('button', cls, words);
  b.type = 'button';
  if (id) b.dataset.id = id;
  b.addEventListener('click', press);
  return b;
}

// ── Times ──

const dayKey = (d) => d.getFullYear() + '-' + d.getMonth() + '-' + d.getDate();
const isDay = (d, back) => {
  const now = new Date();
  return dayKey(d) === dayKey(new Date(now.getFullYear(), now.getMonth(), now.getDate() - back));
};
const date = (d, opts) => {
  if (d.getFullYear() !== new Date().getFullYear()) opts.year = 'numeric';
  return new Intl.DateTimeFormat(S.lang, opts).format(d);
};
function dayName(d) {
  const long = date(d, { weekday: 'long', day: 'numeric', month: 'long' });
  return isDay(d, 0) ? S.today + ', ' + long : isDay(d, 1) ? S.yesterday + ', ' + long : long;
}
const clock = (at, seconds) => new Intl.DateTimeFormat(S.lang, { hour: 'numeric', minute: '2-digit', ...(seconds ? { second: '2-digit' } : {}) }).format(new Date(at));

function lasts(ms) {
  if (ms < 95) return fill(S.milliseconds, { n: number(ms) });
  if (ms < 59500) return fill(S.seconds, { n: (ms / 1000).toLocaleString(S.lang, { maximumFractionDigits: ms < 9950 ? 1 : 0 }) });
  const minutes = Math.floor(ms / 60000);
  if (minutes >= 60) return [counted('hours', Math.floor(minutes / 60)), minutes % 60 && counted('mins', minutes % 60)].filter(Boolean).join(' ');
  return fill(S.minutes, { m: number(minutes), s: number(Math.floor(ms / 1000) % 60) });
}

// How long it is kept.
function left(ends) {
  const minutes = Math.floor((ends - Date.now()) / 60000);
  if (minutes < 1) return S.age_soon;
  const [d, h, m] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24, minutes % 60];
  const parts = [d && counted('days', d), h && counted('hours', h), !d && m && counted('mins', m)];
  return fill(S.age_ends, { time: parts.filter(Boolean).join(' ') });
}

// ── The list ──

const flag = (name, n, words) => {
  const f = el('span', 'flag');
  f.append(sign(name), String(n));
  f.title = words;
  f.setAttribute('aria-label', words);
  return f;
};

function workRow(w) {
  const b = button('wk', undefined, 'w' + w.id, () => choose(w.id));
  if (w.id === chosen) b.setAttribute('aria-current', 'true');
  b.append(siteIcon(w.site, w.title), el('b', '', w.title), el('time', '', clock(w.at)));
  const meta = el('span', 'meta');
  meta.append(el('span', 'who', [w.agent, counted('steps', w.steps), w.sites > 1 && counted('sites', w.sites - 1)].filter(Boolean).join(', ')));
  if (w.asked) meta.append(flag('hand', number(w.asked), counted('asked', w.asked)));
  if (w.failed) meta.append(flag('no', number(w.failed), counted('failed', w.failed)));
  if (w.kept) {
    const k = el('span', 'flag kept');
    k.append(sign('keep'));
    k.title = S.age_kept;
    k.setAttribute('aria-label', S.age_kept);
    meta.append(k);
  }
  b.append(meta);
  return b;
}

function drawList() {
  const list = $('list');
  const kids = [];
  let day = '';
  for (const w of works) {
    const at = new Date(w.at);
    if (dayKey(at) !== day) {
      day = dayKey(at);
      kids.push(el('h2', 'day', dayName(at)));
    }
    kids.push(workRow(w));
  }
  if (more) kids.push(button('plain wide', S.more, 'more', () => { limit += SOME; load(); }));
  kids.push(el('p', 'note', S.keep_note));
  redraw(list, kids);
  const none = !works.length;
  const looked = filter !== 'all' || $('who').value || $('q').value.trim();
  $('empty').textContent = looked ? S.no_match : S.empty;
  $('empty').hidden = !none;
  $('split').hidden = none;
}

// In place of what a part holds, its button that has the keyboard keeping it.
function redraw(part, kids) {
  const had = part.contains(document.activeElement) ? document.activeElement.dataset.id : null;
  part.replaceChildren(...kids);
  const again = had && part.querySelector(`[data-id="${had}"]`);
  if (again) again.focus({ preventScroll: true });
}

// ── One piece of work ──

function choose(id) {
  if (id === chosen) return;
  [chosen, shown, steps, tab, made, making, naming] = [id, null, STEPS, null, null, false, null];
  [opened, drawn] = [new Set(), ['', '']];
  drawList();
  read();
}

function stepRow(r, i) {
  const open = opened.has(r.seq);
  const b = button('st k-' + r.kind, undefined, 's' + r.seq, () => {
    if (!opened.delete(r.seq)) opened.add(r.seq);
    drawWork();
  });
  b.setAttribute('aria-expanded', String(open));
  b.append(el('time', '', clock(r.at, true)), sign(r.sign), el('span', 'line', r.title));
  if (r.note) {
    const n = el('span', r.warn ? 'aside warn' : 'aside');
    if (r.note[0]) n.append(sign(r.note[0]));
    n.append(r.note[1]);
    b.append(n);
  }
  if (!open) return [b];
  const facts = el('dl');
  if (r.took !== undefined) r = { ...r, facts: [...r.facts, [S.took, lasts(r.took)]] };
  for (const [what, says] of r.facts) facts.append(el('dt', '', what), el('dd', '', says));
  const box = el('div', 'open k-' + r.kind);
  box.append(facts);
  if (r.call) box.append(el('code', '', r.call));
  return [b, box];
}

// What an export came to, and what the user should know of it.
function madeOf(v) {
  if (v.kept) return [fill(S.name_kept, { name: v.kept })];
  if (v.why) return [S['made_' + v.why]];
  return [v.file ? fill(S.made_file, { name: v.file }) : S.made_copied, ...lacks(v, 'made_left')];
}
const lacks = (v, out) => [v.blank > 0 && out === 'made_left' && counted('made_blank', v.blank), v.left > 0 && counted(out, v.left), v.tabs && S.made_tabs, v.gap && S.made_gap].filter(Boolean);

async function make(what) {
  if (making) return;
  const id = chosen;
  [making, made] = [true, null];
  drawWork();
  let v = null;
  try {
    v = await api('/api/make', { id, page: tabNow().page, what });
  } catch (e) {
    v = { why: 'nothing' };
  }
  if (id !== chosen) return;
  making = false;
  if (v.name !== undefined && !v.why) return nameIt(v);
  made = v.no ? null : v;
  drawWork();
}

// Asks for the workflow's name, in the place of the buttons.
function nameIt(v) {
  const id = chosen;
  const page = tabNow().page;
  const field = el('input');
  field.value = v.name;
  field.maxLength = 64;
  field.spellcheck = false;
  field.dataset.id = 'name';
  field.setAttribute('aria-label', S.name);
  const no = el('p', 'no');
  no.setAttribute('role', 'alert');
  const keep = async () => {
    if (!field.value.trim()) return;
    let kept;
    try {
      kept = await api('/api/flow', { id, page, name: field.value });
    } catch (e) {
      kept = { why: 'failed' };
    }
    if (id !== chosen || !naming) return;
    if (kept.why) {
      no.textContent = fill(S['name_' + kept.why], { agent: shown.work.agent });
      field.focus();
      return;
    }
    naming = null;
    made = kept;
    drawWork();
  };
  field.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.isComposing) keep();
    if (e.key === 'Escape') { e.stopPropagation(); unname(); }
  });
  field.addEventListener('input', () => no.replaceChildren());
  const unname = () => { naming = null; drawWork(); };
  naming = el('div', 'naming');
  const row = el('div', 'name-row');
  row.append(field, button('go', S.name_save, 'save', keep), button('plain', S.cancel, 'unname', unname));
  naming.append(el('h3', '', S.name), row, no, el('p', '', S.name_what));
  if (v.asks.length) naming.append(el('p', '', fill(S.name_asks, { list: v.asks.join(', ') })));
  for (const text of lacks(v, 'made_out')) naming.append(el('p', '', text));
  drawWork();
  field.focus();
  field.select();
}

const tabNow = () => shown.tabs.find((t) => t.page === tab) || shown.tabs[0];

// The buttons that make something of the steps. They are done again in one tab: with several, the user says in which.
function again() {
  if (naming) return [naming];
  if (!shown.tabs.length) return [];
  const row = el('div', 'acts');
  row.setAttribute('role', 'group');
  row.setAttribute('aria-label', fill(S.make, { agent: shown.work.agent }));
  for (const what of ['workflow', 'test', 'python', 'typescript']) row.append(button('plain', S['make_' + what], 'make-' + what, () => make(what)));
  const out = [];
  if (shown.tabs.length > 1) {
    const pick = el('select');
    pick.dataset.id = 'tab';
    pick.setAttribute('aria-label', S.which_tab);
    for (const t of shown.tabs) {
      const o = el('option', '', fill(S.tab, { site: t.title, steps: counted('steps', t.steps) }));
      o.value = t.page;
      o.selected = t === tabNow();
      pick.append(o);
    }
    pick.addEventListener('change', () => { tab = pick.value; made = null; drawWork(); });
    const l = el('label', 'which');
    l.append(el('span', '', S.which_tab), pick);
    out.push(l);
  }
  out.push(row);
  if (made) {
    const said = el('div', 'made');
    said.setAttribute('role', 'status');
    for (const text of madeOf(made)) said.append(el('p', '', text));
    if (made.kept) said.append(button('jump', S.name_show, 'flows', () => api('/api/workflows', {})));
    out.push(said);
  }
  return out;
}

function drawWork() {
  const part = $('detail');
  if (!shown) return redraw(part, []);
  const { work: w, rows, tabs } = shown;
  const at = new Date(w.at);
  const day = isDay(at, 0) ? S.by_today : isDay(at, 1) ? S.by_yesterday : S.by;
  const kids = [
    el('h2', '', w.title),
    el('p', 'by', fill(day, { agent: w.agent, day: date(at, { day: 'numeric', month: 'long' }), time: clock(w.at) }) + (w.until - w.at > 999 ? ' ' + fill(S.lasted, { time: lasts(w.until - w.at) }) : '')),
  ];
  const facts = el('div', 'facts');
  const said = (text, name) => { const f = el('span', 'fact'); if (name) f.append(sign(name)); f.append(text); facts.append(f); };
  said(counted('steps', w.steps));
  if (w.sent) said(counted('sent', w.sent), 'send');
  if (w.asked) said(counted('asked', w.asked), 'hand');
  if (w.failed) said(counted('failed', w.failed), 'no');
  if (w.sites > 1) said(counted('all_sites', w.sites), 'frame');
  kids.push(facts);
  const age = el('div', 'age');
  age.append(el('span', '', w.kept ? S.age_kept : w.ends ? left(w.ends) : S.age_never),
    ...(w.kept || w.ends ? [button('plain', w.kept ? S.age_let : S.age_keep, 'keep', () => keep(!w.kept))] : []),
    button('plain', S.delete, 'delete', () => api('/api/delete', { id: w.id })));
  kids.push(age);
  if (w.live && tabs.some((t) => t.live)) {
    const live = tabNow().live ? tabNow() : tabs.find((t) => t.live);
    age.append(button('plain', S.show_tab, 'show', () => api('/api/show', { page: live.page })));
  }
  kids.push(...again());
  const list = el('div', 'steps');
  let on = null;
  let n = 0;
  for (const r of rows) {
    if (r.on && !r.request && r.on !== on) {
      on = r.on;
      const h = el('h3', '', on.replace(/^https?:\/\//, '').replace(/\/$/, ''));
      h.title = on;
      list.append(h);
    }
    list.append(...stepRow(r, n++));
  }
  if (shown.all > rows.length) list.append(button('plain wide', S.more, 'steps', () => { steps += STEPS; read(); }));
  kids.push(list);
  redraw(part, kids);
}

async function keep(on) {
  await api('/api/keep', { id: chosen, on });
  load();
}

async function read() {
  const id = chosen;
  if (id === null) return;
  let v;
  try {
    v = await api('/api/open', { id, limit: steps });
  } catch (e) {
    return;
  }
  if (id !== chosen) return;
  shown = v.work ? v : null;
  // (A name that is being typed stays as it is.)
  if (naming || drawn[1] === JSON.stringify(v)) return;
  drawn[1] = JSON.stringify(v);
  drawWork();
}

async function load() {
  const mine = ++turn;
  let v;
  try {
    v = await api('/api/list', { query: $('q').value.trim(), filter, agent: $('who').value, limit, to: wanted, view: VIEW, turn: mine });
  } catch (e) {
    return;
  } finally {
    told = Math.max(told, mine);
  }
  if (mine !== turn) return;
  ({ works, more, version } = v);
  drawWho(v.agents);
  limit = Math.max(limit, works.length);
  wanted = null;
  if (!works.some((w) => w.id === chosen)) {
    [chosen, shown, steps, tab, made, making, naming] = [works.length ? works[0].id : null, null, STEPS, null, null, false, null];
    [opened, drawn[1]] = [new Set(), ''];
  }
  const now = JSON.stringify([works, more, chosen, dayKey(new Date())]);
  if (drawn[0] !== now) {
    drawn[0] = now;
    drawList();
    // An icon asked for the first time is read from the profile: it is there a moment later.
    fillIcons($('list')).then(() => setTimeout(() => fillIcons($('list')), 700));
  }
  await read();
}

function drawWho(agents) {
  const who = $('who');
  if (document.activeElement === who && who.options.length === agents.length + 1) return;
  const was = who.value;
  who.replaceChildren(new Option(S.every, ''), ...agents.map((a) => new Option(a.name, a.id)));
  who.value = agents.some((a) => a.id === was) ? was : '';
  who.hidden = agents.length < 2;
}

function drawFilters() {
  $('filters').replaceChildren(...FILTERS.map((f) => {
    const b = button('', S.filters[f], f, () => { [filter, limit] = [f, SOME]; drawFilters(); $('filters').querySelector(`[data-id="${f}"]`).focus(); load(); });
    b.setAttribute('aria-pressed', String(f === filter));
    return b;
  }));
}

// ── Clear Journal… ──

function openSheet(open) {
  $('sheet').hidden = !open;
  $('clear').setAttribute('aria-expanded', String(open));
  if (open) {
    $('also').checked = false;
    $('ranges').querySelector('input:checked').focus();
  }
}

function buildSheet() {
  for (const [value, words] of [['hour', S.range_hour], ['today', S.range_today], ['all', S.range_all]]) {
    const l = el('label');
    const input = el('input');
    Object.assign(input, { type: 'radio', name: 'range', value, checked: value === 'hour' });
    l.append(input, el('span', '', words));
    $('ranges').append(l);
  }
  $('ranges').setAttribute('aria-label', S.clear);
  $('also-words').textContent = S.clear_kept;
  $('note').textContent = S.clear_note;
  $('cancel').textContent = S.cancel;
  $('go').textContent = S.clear_go;
  const shut = () => { openSheet(false); $('clear').focus(); };
  $('clear').addEventListener('click', () => openSheet($('sheet').hidden));
  $('cancel').addEventListener('click', shut);
  $('go').addEventListener('click', async () => {
    const range = $('ranges').querySelector('input:checked').value;
    try {
      await api('/api/clear', { range, kept: $('also').checked });
    } catch (e) {
      return;
    }
    shut();
    load();
  });
  document.addEventListener('mousedown', (e) => {
    if (!$('sheet').hidden && !e.target.closest('.clear-wrap')) openSheet(false);
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !$('sheet').hidden) shut();
  });
}

// A piece of work asked for by the browser (`#w12`).
function showWork(part) {
  const id = /^w(\d+)$/.exec(part);
  if (!id) return false;
  [filter, limit] = ['all', SOME];
  $('q').value = '';
  $('who').value = '';
  drawFilters();
  wanted = Number(id[1]);
  choose(wanted);
  return true;
}

async function startPage() {
  await loadStrings();
  $('q').placeholder = S.search;
  $('q').setAttribute('aria-label', S.search);
  $('clear').textContent = S.clear;
  $('list').setAttribute('aria-label', S.title);
  $('filters').setAttribute('aria-label', S.which);
  $('who').setAttribute('aria-label', S.whose);
  drawWho([]);
  drawFilters();
  buildSheet();
  $('q').addEventListener('input', () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => { limit = SOME; load(); }, 160);
  });
  $('who').addEventListener('change', () => { limit = SOME; load(); });
  window.addEventListener('scroll', () => {
    document.querySelector('.top').classList.toggle('scrolled', window.scrollY > 4);
  }, { passive: true });
  document.addEventListener('pw-show', (e) => { if (showWork(String(e.detail))) load(); });
  document.addEventListener('pw-changed', load);
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible') load(); });
  // An agent that is at work adds to it. (A list still to come isn't asked for anew: a long search would never end.)
  setInterval(async () => {
    if (document.visibilityState !== 'visible' || told < turn) return;
    try {
      if ((await api('/api/version', {})).version !== version) load();
    } catch (e) { /* the page is on its way out */ }
  }, 2000);
  setInterval(() => {
    const said = document.querySelector('.age span');
    if (said && shown && shown.work.ends && !shown.work.kept) said.textContent = left(shown.work.ends);
  }, 60000);
  showWork(location.hash.slice(1));
  await load();
}

startPage();
