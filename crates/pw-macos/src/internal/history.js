// purowser://history: the user's history by day, the latest visit first. Search it, remove a page (its trash button,
// or Delete on it), or clear a time range. Titles and addresses come from web pages: they are only ever set as text.
'use strict';

const STEP = 300;
const $ = (id) => document.getElementById(id);
const list = $('list');
let S = {};
let query = '';
let limit = STEP;
let searchTimer = 0;
// Each site's icon as the browser keeps it (a data address), by site.
const icons = new Map();

// The key this document was served with: every request that reads or changes the history carries it.
const KEY = (document.querySelector('meta[name="pw-key"]') || {}).content || '';

async function api(path, body) {
  const r = await fetch(path, body === undefined ? {} : {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(Object.assign({ key: KEY }, body)),
  });
  if (!r.ok) throw new Error(path + ': ' + r.status);
  return r.json();
}

const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};

const svg = (paths) => {
  const ns = 'http://www.w3.org/2000/svg';
  const s = document.createElementNS(ns, 'svg');
  s.setAttribute('viewBox', '0 0 16 16');
  s.setAttribute('aria-hidden', 'true');
  for (const d of paths) {
    const p = document.createElementNS(ns, 'path');
    p.setAttribute('d', d);
    s.appendChild(p);
  }
  return s;
};
const TRASH = ['M2.5 4.2h11', 'M6.2 4.2V2.8h3.6v1.4', 'M3.8 4.2l.7 9h7l.7-9', 'M6.6 6.6v4.4', 'M9.4 6.6v4.4'];

function hostOf(url) {
  try {
    return new URL(url).host.replace(/^www\./, '');
  } catch (e) {
    return url;
  }
}

// A steady colour for a site's letter.
function hueOf(host) {
  let h = 0;
  for (const c of host) h = (h * 31 + c.charCodeAt(0)) % 360;
  return h;
}

function dayKey(d) {
  return d.getFullYear() + '-' + d.getMonth() + '-' + d.getDate();
}

function dayName(d) {
  const today = new Date();
  const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
  const opts = { weekday: 'long', day: 'numeric', month: 'long' };
  if (d.getFullYear() !== today.getFullYear()) opts.year = 'numeric';
  const date = new Intl.DateTimeFormat(S.lang, opts).format(d);
  if (dayKey(d) === dayKey(today)) return S.today + ', ' + date;
  if (dayKey(d) === dayKey(yesterday)) return S.yesterday + ', ' + date;
  return date;
}

function row(page) {
  const r = el('div', 'row');
  const at = new Date(page.last * 1000);
  r.appendChild(el('span', 'time', new Intl.DateTimeFormat(S.lang, { hour: 'numeric', minute: '2-digit' }).format(at)));
  const a = el('a', 'page');
  a.href = page.url;
  const host = hostOf(page.url);
  a.appendChild(icon(page.site, host));
  a.appendChild(el('span', 'title', page.title || page.url));
  a.appendChild(el('span', 'host', host));
  a.title = page.url;
  a.addEventListener('keydown', (e) => {
    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      remove(r, page.url);
    }
  });
  r.appendChild(a);
  const del = el('button', 'remove');
  del.type = 'button';
  del.title = S.remove;
  del.setAttribute('aria-label', S.remove);
  del.appendChild(svg(TRASH));
  del.addEventListener('click', () => remove(r, page.url));
  r.appendChild(del);
  return r;
}

// The site's icon, or its first letter on a colour of its own until the browser has one.
function icon(site, host) {
  const src = site && icons.get(site);
  if (src) {
    const img = el('img', 'tile icon');
    img.src = src;
    img.alt = '';
    return img;
  }
  const tile = el('span', 'tile', (host.match(/[\p{L}\p{N}]/u) || ['·'])[0]);
  tile.style.setProperty('--hue', String(hueOf(host)));
  tile.setAttribute('aria-hidden', 'true');
  if (site) tile.dataset.site = site;
  return tile;
}

// Icons the browser was still reading from the profile when the list came: asked for once more.
async function fillIcons() {
  const waiting = Array.from(new Set(Array.from(list.querySelectorAll('.tile[data-site]')).map((t) => t.dataset.site)));
  if (!waiting.length) return;
  let answer;
  try {
    answer = await api('/api/icons', { sites: waiting });
  } catch (e) {
    return;
  }
  for (const [site, src] of Object.entries(answer.icons)) icons.set(site, src);
  for (const tile of list.querySelectorAll('.tile[data-site]')) {
    if (icons.has(tile.dataset.site)) tile.replaceWith(icon(tile.dataset.site, ''));
  }
}

async function remove(r, url) {
  const next = r.nextElementSibling && r.nextElementSibling.classList.contains('row')
    ? r.nextElementSibling : r.previousElementSibling;
  try {
    const { removed } = await api('/api/remove', { url });
    if (!removed) return;
  } catch (e) {
    return;
  }
  r.classList.add('gone');
  const done = () => {
    const day = r.closest('section');
    r.remove();
    if (day && !day.querySelector('.row')) day.remove();
    if (!list.querySelector('.row')) showEmpty();
    // The keyboard stays in the list.
    const focus = next && next.isConnected ? next.querySelector('.page') : null;
    if (focus) focus.focus();
  };
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) done();
  else r.addEventListener('transitionend', done, { once: true });
}

function showEmpty() {
  const empty = $('empty');
  empty.textContent = query ? S.no_match.replace('{query}', query) : S.empty;
  empty.hidden = false;
}

async function load() {
  let answer;
  try {
    answer = await api('/api/list', { query, limit });
  } catch (e) {
    return;
  }
  for (const [site, src] of Object.entries(answer.icons || {})) icons.set(site, src);
  list.replaceChildren();
  $('empty').hidden = true;
  let section = null;
  let key = '';
  for (const page of answer.pages) {
    const at = new Date(page.last * 1000);
    if (dayKey(at) !== key) {
      key = dayKey(at);
      section = el('section');
      section.appendChild(el('h2', 'day', dayName(at)));
      list.appendChild(section);
    }
    section.appendChild(row(page));
  }
  if (!answer.pages.length) showEmpty();
  $('more').hidden = !answer.more;
  setTimeout(fillIcons, 700);
}

// Clear History…: from when.
function openSheet(open) {
  $('sheet').hidden = !open;
  $('clear').setAttribute('aria-expanded', String(open));
  if (open) {
    const first = $('ranges').querySelector('input:checked');
    if (first) first.focus();
  }
}

function buildSheet() {
  const ranges = [['hour', S.range_hour], ['day', S.range_day], ['week', S.range_week], ['all', S.range_all]];
  for (const [value, label] of ranges) {
    const l = el('label');
    const input = el('input');
    input.type = 'radio';
    input.name = 'range';
    input.value = value;
    input.checked = value === 'hour';
    l.appendChild(input);
    l.appendChild(el('span', '', label));
    $('ranges').appendChild(l);
  }
  $('note').textContent = S.clear_note;
  $('cancel').textContent = S.cancel;
  $('go').textContent = S.clear_go;
  $('clear').addEventListener('click', () => openSheet($('sheet').hidden));
  $('cancel').addEventListener('click', () => { openSheet(false); $('clear').focus(); });
  $('go').addEventListener('click', async () => {
    const range = $('ranges').querySelector('input:checked').value;
    try {
      await api('/api/clear', { range });
    } catch (e) {
      return;
    }
    openSheet(false);
    load();
  });
  document.addEventListener('mousedown', (e) => {
    if (!$('sheet').hidden && !e.target.closest('.clear-wrap')) openSheet(false);
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !$('sheet').hidden) {
      openSheet(false);
      $('clear').focus();
    }
  });
}

async function start() {
  S = await api('/api/strings');
  document.documentElement.lang = S.lang;
  document.title = S.title;
  $('title').textContent = S.title;
  $('q').placeholder = S.search;
  $('q').setAttribute('aria-label', S.search);
  $('clear').textContent = S.clear;
  $('more').textContent = S.more;
  buildSheet();
  $('q').addEventListener('input', () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      query = $('q').value.trim();
      limit = STEP;
      load();
    }, 120);
  });
  $('q').addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && $('q').value) {
      $('q').value = '';
      query = '';
      load();
    }
  });
  $('more').addEventListener('click', () => {
    limit += STEP;
    load();
  });
  window.addEventListener('scroll', () => {
    document.querySelector('.top').classList.toggle('scrolled', window.scrollY > 4);
  }, { passive: true });
  // Back on the page: what happened meanwhile (pages visited, removed elsewhere).
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') load();
  });
  window.addEventListener('pageshow', (e) => { if (e.persisted) load(); });
  await load();
}

start();
