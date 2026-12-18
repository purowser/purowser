// What every page of the browser's own shares: its key, its requests, small DOM helpers, its strings.
'use strict';

const $ = (id) => document.getElementById(id);
let S = {};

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

// The page's strings (the UI language's), then its title.
async function loadStrings() {
  S = await api('/api/strings');
  document.documentElement.lang = S.lang;
  document.title = S.title;
  const h = $('title');
  if (h) h.textContent = S.title;
  return S;
}
