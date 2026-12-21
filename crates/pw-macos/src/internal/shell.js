// What every page of the browser's own shares: its key, its requests, small DOM helpers, its strings.
'use strict';

const $ = (id) => document.getElementById(id);
let S = {};

// The key this document was served with: every request that reads or changes the history carries it.
const KEY = (document.querySelector('meta[name="pw-key"]') || {}).content || '';

// Back or forward to a page the web view kept as it was: its key is no longer the one the browser holds for this
// tab (another of these pages was served since), and whatever it showed went when it was left. Loaded again: a
// new key, and the passwords page locked again.
window.addEventListener('pageshow', (e) => {
  if (e.persisted) location.reload();
});

// No context menu on the page (the browser keeps only Cut, Copy and Paste for a field being typed in).
document.addEventListener('contextmenu', (e) => {
  if (!(e.target instanceof Element && e.target.closest('input, textarea, [contenteditable]'))) e.preventDefault();
});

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

// Each site's icon as the browser keeps it (a data address), by site.
const ICONS = new Map();

function keepIcons(icons) {
  for (const [site, src] of Object.entries(icons || {})) ICONS.set(site, src);
}

// The site's icon, or its first letter on a colour of its own until the browser has one.
function siteIcon(site, host) {
  const src = site && ICONS.get(site);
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

// Icons the browser was still reading from the profile when the list came (under `root`): asked for once more.
async function fillIcons(root) {
  const waiting = Array.from(new Set(Array.from(root.querySelectorAll('.tile[data-site]')).map((t) => t.dataset.site)));
  if (!waiting.length) return;
  let answer;
  try {
    answer = await api('/api/icons', { sites: waiting });
  } catch (e) {
    return;
  }
  keepIcons(answer.icons);
  for (const tile of root.querySelectorAll('.tile[data-site]')) {
    if (ICONS.has(tile.dataset.site)) tile.replaceWith(siteIcon(tile.dataset.site, ''));
  }
}

// A part of the page in view, by its id: the browser asks for one (`pw-show`) when it brings the page forward for it.
function showPart(id) {
  const part = document.getElementById(id);
  if (!part) return;
  // Below the page's sticky top, not under it (its heading and first row would be hidden there).
  const top = document.querySelector('.top');
  part.style.scrollMarginTop = (top ? Math.ceil(top.getBoundingClientRect().height) + 8 : 0) + 'px';
  part.scrollIntoView({ block: 'start' });
}
document.addEventListener('pw-show', (e) => showPart(String(e.detail)));

// The page's strings (the UI language's), then its title.
async function loadStrings() {
  S = await api('/api/strings');
  document.documentElement.lang = S.lang;
  document.title = S.title;
  const h = $('title');
  if (h) h.textContent = S.title;
  return S;
}
