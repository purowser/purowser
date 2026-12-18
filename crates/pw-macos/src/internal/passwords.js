// purowser://passwords: the saved passwords by site and username. Show and Copy ask the browser, which proves it
// is the user first (Touch ID or the login password, the system's own question); a shown password stays in its row
// until Hide, the unlock ends, the tab is hidden or left. The list never carries a password; one comes only as the
// answer to this page's own Show. Sites, usernames and passwords are only ever set as text.
'use strict';
// (After shell.js: $, S, api, el, svg, hostOf, siteIcon, keepIcons, fillIcons, loadStrings.)

const list = $('list');
let items = [];
let query = '';
let searchTimer = 0;
let lockTimer = 0;
// The passwords shown, by row ("site\tusername"); rows waiting for the browser's answer.
const shown = new Map();
const waiting = new Set();
// Why a row's password couldn't be opened, until it is asked for again.
const failed = new Map();
// Rows just copied: they say Copied for a moment, whatever redraws them meanwhile.
const copied = new Set();

const EYE = ['M1.5 8s2.4-4.5 6.5-4.5S14.5 8 14.5 8s-2.4 4.5-6.5 4.5S1.5 8 1.5 8z', 'M8 9.8a1.8 1.8 0 1 0 0-3.6 1.8 1.8 0 0 0 0 3.6z'];
const COPY = ['M5.5 5.5V3.2c0-.4.3-.7.7-.7h6.6c.4 0 .7.3.7.7v6.6c0 .4-.3.7-.7.7h-2.3', 'M3.2 5.5h6.6c.4 0 .7.3.7.7v6.6c0 .4-.3.7-.7.7H3.2c-.4 0-.7-.3-.7-.7V6.2c0-.4.3-.7.7-.7z'];

const id = (s) => s.site + '\t' + s.username;

function say(text) {
  $('status').textContent = text;
}

function button(cls, label, paths) {
  const b = el('button', 'act ' + cls);
  b.type = 'button';
  b.title = label;
  b.setAttribute('aria-label', label);
  b.appendChild(svg(paths));
  return b;
}

function row(s) {
  const r = el('div', 'row pw');
  r.setAttribute('role', 'listitem');
  r.dataset.id = id(s);
  r.appendChild(siteIcon(s.icon, s.site));
  const who = el('div', 'who');
  who.appendChild(el('span', 'site', s.site));
  const user = el('span', 'user' + (s.username ? '' : ' none'), s.username || S.no_username);
  who.appendChild(user);
  const secret = shown.get(id(s));
  const justCopied = copied.has(id(s));
  if (secret !== undefined) {
    const p = el('button', 'secret' + (justCopied ? ' copied' : ''), justCopied ? S.copied : secret);
    p.type = 'button';
    p.title = S.click_to_copy;
    p.addEventListener('click', () => ask('copy', s));
    who.appendChild(p);
  }
  if (failed.has(id(s))) who.appendChild(el('span', 'failed', failed.get(id(s))));
  r.appendChild(who);
  const show = button('show', secret !== undefined ? S.hide : S.show, EYE);
  show.classList.toggle('on', secret !== undefined);
  show.addEventListener('click', () => {
    if (shown.has(id(s))) {
      shown.delete(id(s));
      redraw(id(s), 'show');
    } else {
      ask('show', s);
    }
  });
  const copy = button('copy' + (justCopied ? ' copied' : ''), justCopied ? S.copied : S.copy, COPY);
  copy.addEventListener('click', () => ask('copy', s));
  const del = button('remove', S.delete, TRASH);
  del.addEventListener('click', () => api('/api/delete', { site: s.site, username: s.username }).catch(() => {}));
  for (const b of [show, copy, del]) r.appendChild(b);
  if (waiting.has(id(s))) r.classList.add('waiting');
  return r;
}

function render(focus) {
  list.replaceChildren();
  $('empty').hidden = true;
  for (const s of items) list.appendChild(row(s));
  $('lede').textContent = items.length ? S.lede : '';
  if (!items.length) {
    $('empty').textContent = query ? S.no_match.replace('{query}', query) : S.empty;
    $('empty').hidden = false;
  }
  if (focus) {
    const [rid, cls] = focus;
    const r = Array.from(list.children).find((x) => x.dataset.id === rid);
    const b = r && r.querySelector('.act.' + cls);
    if (b) b.focus();
  }
  setTimeout(() => fillIcons(list), 700);
}

function redraw(rid, cls) {
  render([rid, cls]);
}

async function load() {
  let answer;
  try {
    answer = await api('/api/list', { query });
  } catch (e) {
    return;
  }
  keepIcons(answer.icons);
  items = answer.items;
  // A row that went (deleted elsewhere) takes its shown password with it.
  for (const k of Array.from(shown.keys())) if (!items.some((s) => id(s) === k)) shown.delete(k);
  lockIn(answer.unlocked_for);
  render(focusNow());
}

// Shown passwords go when the browser's unlock ends.
function lockIn(seconds) {
  clearTimeout(lockTimer);
  if (seconds > 0) lockTimer = setTimeout(hideAll, seconds * 1000 + 100);
  else hideAll();
}

function hideAll() {
  if (!shown.size) return;
  shown.clear();
  render();
}

// Show or Copy: the browser proves it is the user (if it must), then answers through `collect`.
async function ask(what, s) {
  failed.delete(id(s));
  waiting.add(id(s));
  render([id(s), what === 'show' ? 'show' : 'copy']);
  try {
    const { started } = await api('/api/' + what, { site: s.site, username: s.username });
    if (!started) waiting.delete(id(s));
  } catch (e) {
    waiting.delete(id(s));
  }
  collect();
}

async function collect() {
  let answer;
  try {
    answer = await api('/api/collect', {});
  } catch (e) {
    return;
  }
  for (const r of answer.results) {
    const k = id(r);
    waiting.delete(k);
    if (r.password !== undefined) {
      shown.set(k, r.password);
    } else if (r.copied) {
      say(S.copied);
      flashCopied(k);
    } else if (r.failed) {
      failed.set(k, r.failed);
      say(r.failed);
    }
  }
  lockIn(answer.unlocked_for);
  render(focusNow());
}

function flashCopied(k) {
  copied.add(k);
  setTimeout(() => {
    copied.delete(k);
    render(focusNow());
  }, 1500);
}

// Where the keyboard is in the list: [row, which button].
function focusNow() {
  const a = document.activeElement;
  const r = a && a.closest && a.closest('#list .row');
  if (!r) return undefined;
  const cls = ['show', 'copy', 'remove'].find((c) => a.classList.contains(c)) || 'show';
  return [r.dataset.id, cls];
}

async function start() {
  await loadStrings();
  $('q').placeholder = S.search;
  $('q').setAttribute('aria-label', S.search);
  $('import').textContent = S.import;
  $('import').addEventListener('click', () => api('/api/import', {}).catch(() => {}));
  list.setAttribute('aria-label', S.title);
  $('q').addEventListener('input', () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      query = $('q').value.trim();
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
  window.addEventListener('scroll', () => {
    document.querySelector('.top').classList.toggle('scrolled', window.scrollY > 4);
  }, { passive: true });
  // The browser's word: an answer to collect, or the list changed (a delete, an import, the unlock ended).
  document.addEventListener('pw-changed', () => {
    collect();
    load();
  });
  // Out of sight, out of the page: nothing shown survives the tab being hidden or left (the page cache keeps
  // a page as it was).
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') hideAll();
    else load();
  });
  window.addEventListener('pagehide', () => {
    shown.clear();
    list.replaceChildren();
  });
  window.addEventListener('pageshow', (e) => { if (e.persisted) load(); });
  await load();
}

start();
