// purowser://bookmarks: the bookmarks bar's bookmarks, then the other bookmarks (shown as two parts once there are
// other bookmarks), each in their order. Search them, open one (click, Enter), move one within its part (drag its
// grip, or ⌥↑ / ⌥↓) or into the other part (the folder), change its name and address in place (the pencil), remove one
// (the trash, or Delete; Undo puts it back). Names and addresses come from web pages: they are only ever set as text.
'use strict';
// (After shell.js: $, S, api, el, svg, hostOf, siteIcon, keepIcons, fillIcons, loadStrings.)

const list = $('list');
let items = [];
let query = '';
// A row being changed or dragged: a change from elsewhere waits for it.
let busy = false;
let stale = false;
let undoTimer = 0;

const PENCIL = ['M10.6 2.9l2.5 2.5', 'M3 13l.6-3 7-7a1.4 1.4 0 0 1 2 2l-7 7z'];
const GRIP = ['M6 3.5h.01', 'M10 3.5h.01', 'M6 8h.01', 'M10 8h.01', 'M6 12.5h.01', 'M10 12.5h.01'];
const FOLDER = ['M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z'];

// The bookmarks of one part, in their order.
function inPlace(place) {
  return items.filter((b) => b.place === place);
}

// The row before or after `r` in the list, past the parts' headings.
function sibling(r, up) {
  let x = up ? r.previousElementSibling : r.nextElementSibling;
  while (x && !x.querySelector('.page')) x = up ? x.previousElementSibling : x.nextElementSibling;
  return x;
}

function say(text) {
  $('status').textContent = text;
}

function matches(b) {
  if (!query) return true;
  const q = query.toLowerCase();
  return b.title.toLowerCase().includes(q) || b.url.toLowerCase().includes(q);
}

function button(cls, label, paths) {
  const b = el('button', cls);
  b.type = 'button';
  b.title = label;
  b.setAttribute('aria-label', label);
  b.appendChild(svg(paths));
  return b;
}

// An address as people read it: without the scheme, `www.` and a last slash, escapes (`%20`) shown as characters.
function readable(url) {
  let text = url.replace(/^https?:\/\/(www\.)?/, '').replace(/\/$/, '');
  try {
    text = decodeURI(text);
  } catch (e) {
    // Not a valid escape: the address as it is.
  }
  return text;
}

function row(b, index) {
  const r = el('div', 'row bm');
  r.setAttribute('role', 'listitem');
  r.dataset.url = b.url;
  r.dataset.index = String(index);
  r.dataset.place = b.place;
  const grip = el('span', 'grip');
  grip.appendChild(svg(GRIP));
  grip.title = S.drag;
  r.appendChild(grip);
  const a = el('a', 'page');
  a.href = b.url;
  a.draggable = false;
  const host = hostOf(b.url);
  a.appendChild(siteIcon(b.site, host));
  a.appendChild(el('span', 'title', b.title || b.url));
  a.appendChild(el('span', 'host', readable(b.url)));
  a.title = b.url;
  a.addEventListener('keydown', (e) => {
    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      remove(r, b, index);
    } else if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
      e.preventDefault();
      if (!query) move(b.url, index + (e.key === 'ArrowUp' ? -1 : 1), true, b.place);
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      // Up and down walk the list.
      e.preventDefault();
      const next = sibling(r, e.key === 'ArrowUp');
      const link = next && next.querySelector('.page');
      if (link) link.focus();
    }
  });
  r.appendChild(a);
  const other = b.place === 'other' ? 'bar' : 'other';
  const across = button('act across', other === 'bar' ? S.to_bar : S.to_other, FOLDER);
  across.addEventListener('click', () => moveAcross(b, other));
  r.appendChild(across);
  const edit = button('act edit', S.edit, PENCIL);
  edit.addEventListener('click', () => startEdit(r, b));
  r.appendChild(edit);
  const del = button('act remove', S.remove, TRASH);
  del.addEventListener('click', () => remove(r, b, index));
  r.appendChild(del);
  grip.addEventListener('pointerdown', (e) => drag(e, r, index));
  return r;
}

// Draws the list from `items`. The keyboard stays on the bookmark it was on (or goes to `focusUrl`).
function render(focusUrl) {
  const was = document.activeElement && document.activeElement.closest && document.activeElement.closest('#list .row');
  if (!focusUrl && was) focusUrl = was.dataset.url;
  list.replaceChildren();
  $('empty').hidden = true;
  list.classList.toggle('filtered', !!query);
  let shown = 0;
  // Two parts, each with its heading, once there are other bookmarks; else one list as before.
  const parts = inPlace('other').length ? ['bar', 'other'] : ['bar'];
  for (const place of parts) {
    const mine = inPlace(place);
    const rows = [];
    mine.forEach((b, i) => {
      if (matches(b)) rows.push(row(b, i));
    });
    if (parts.length > 1 && rows.length) {
      const h = el('h2', 'day part', place === 'bar' ? S.bar : S.other);
      h.setAttribute('role', 'presentation');
      list.appendChild(h);
    }
    rows.forEach((r) => list.appendChild(r));
    shown += rows.length;
  }
  $('lede').textContent = items.length && !query ? S.lede : '';
  if (!shown) {
    const empty = $('empty');
    empty.textContent = query ? S.no_match.replace('{query}', query) : S.empty;
    empty.hidden = false;
  }
  if (focusUrl) {
    const r = Array.from(list.querySelectorAll('.row')).find((x) => x.dataset.url === focusUrl);
    if (r) r.querySelector('.page').focus();
  }
  setTimeout(() => fillIcons(list), 700);
}

async function load(focusUrl) {
  if (busy) {
    stale = true;
    return;
  }
  let answer;
  try {
    answer = await api('/api/list', {});
  } catch (e) {
    return;
  }
  keepIcons(answer.icons);
  items = answer.items;
  stale = false;
  render(focusUrl);
}

function done() {
  busy = false;
  if (stale) load();
}

async function move(url, to, keyboard, place) {
  const count = inPlace(place).length;
  if (to < 0 || to >= count) return;
  try {
    await api('/api/move', { url, to, place });
  } catch (e) {
    return;
  }
  await load(keyboard ? url : undefined);
  say(S.moved.replace('{n}', String(to + 1)).replace('{count}', String(count)));
}

// The folder: into the other part, at its end; the keyboard stays on it.
async function moveAcross(b, place) {
  try {
    await api('/api/move', { url: b.url, to: 1e9, place });
  } catch (e) {
    return;
  }
  await load(b.url);
  say((place === 'bar' ? S.moved_to_bar : S.moved_to_other).replace('{title}', () => b.title || b.url));
}

async function remove(r, b, index) {
  const next = r.nextElementSibling || r.previousElementSibling;
  try {
    const { removed } = await api('/api/remove', { url: b.url });
    if (!removed) return;
  } catch (e) {
    return;
  }
  items = items.filter((x) => x.url !== b.url);
  offerUndo(b, index);
  // The row folds away first (the browser's word that the list changed waits for it); then the list is drawn
  // again (each row's place changed) with the keyboard on the next one.
  busy = true;
  r.classList.add('gone');
  const nextUrl = next ? next.dataset.url : undefined;
  let folded = false;
  const fold = () => {
    if (folded) return;
    folded = true;
    busy = false;
    if (stale) load(nextUrl);
    else render(nextUrl);
  };
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) fold();
  else {
    r.addEventListener('transitionend', fold, { once: true });
    // A transition that never ends (the tab hidden meanwhile) still folds.
    setTimeout(fold, 400);
  }
}

// Removed: a line at the bottom says which, with Undo, for a few seconds.
function offerUndo(b, index) {
  clearTimeout(undoTimer);
  const bar = $('undo') || document.body.appendChild(el('div', 'undo'));
  bar.id = 'undo';
  bar.replaceChildren();
  bar.appendChild(el('span', 'what', S.removed.replace('{title}', b.title || b.url)));
  const again = el('button', 'quiet', S.undo);
  again.type = 'button';
  again.addEventListener('click', async () => {
    clearTimeout(undoTimer);
    bar.hidden = true;
    try {
      await api('/api/add', { url: b.url, title: b.title, to: index, place: b.place });
    } catch (e) {
      return;
    }
    await load(b.url);
  });
  bar.appendChild(again);
  bar.hidden = false;
  say(bar.querySelector('.what').textContent);
  undoTimer = setTimeout(() => { bar.hidden = true; }, 6000);
}

// The pencil: the row becomes its name and address, Save and Cancel. Enter saves, Esc puts the row back.
function startEdit(r, b) {
  busy = true;
  r.classList.add('editing');
  r.replaceChildren();
  const form = el('form', 'edit-form');
  const field = (label, value, name) => {
    const l = el('label', 'field');
    l.appendChild(el('span', '', label));
    const input = el('input');
    input.name = name;
    input.value = value;
    input.spellcheck = false;
    input.autocomplete = 'off';
    l.appendChild(input);
    form.appendChild(l);
    return input;
  };
  const title = field(S.name, b.title, 'bookmark-name');
  const address = field(S.address, b.url, 'bookmark-address');
  const error = el('p', 'error');
  error.hidden = true;
  form.appendChild(error);
  const actions = el('div', 'actions');
  const cancel = el('button', 'plain', S.cancel);
  cancel.type = 'button';
  const save = el('button', 'primary', S.save);
  save.type = 'submit';
  actions.appendChild(cancel);
  actions.appendChild(save);
  form.appendChild(actions);
  r.appendChild(form);
  title.focus();
  title.select();
  const close = (focusUrl) => {
    busy = false;
    stale = false;
    load(focusUrl);
  };
  cancel.addEventListener('click', () => close(b.url));
  form.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      close(b.url);
    }
  });
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    let answer;
    try {
      answer = await api('/api/edit', { url: b.url, title: title.value, address: address.value });
    } catch (err) {
      return;
    }
    if (!answer.saved) {
      error.textContent = answer.error === 'taken' ? S.address_taken : S.bad_address;
      error.hidden = false;
      address.focus();
      return;
    }
    close(answer.url);
  });
}

// Dragging a row by its grip: the row follows the pointer, the others make room; let go, it moves there. Esc puts
// it back. Not while searching (a filtered list has gaps).
function drag(e, r, from) {
  if (e.button !== 0 || query) return;
  e.preventDefault();
  const grip = e.currentTarget;
  try {
    grip.setPointerCapture(e.pointerId);
  } catch (err) {
    // A pointer the system doesn't know (a scripted one): its events come to the grip all the same.
  }
  // Within its own part: the rows of that part only.
  const rows = Array.from(list.querySelectorAll('.row.bm')).filter((x) => x.dataset.place === r.dataset.place);
  const step = r.getBoundingClientRect().height;
  const startY = e.clientY;
  let to = from;
  let moved = false;
  busy = true;
  const place = (dy) => {
    r.style.transform = `translateY(${dy}px)`;
    to = Math.max(0, Math.min(rows.length - 1, from + Math.round(dy / step)));
    rows.forEach((x, i) => {
      if (x === r) return;
      let shift = 0;
      if (from < to && i > from && i <= to) shift = -step;
      if (from > to && i >= to && i < from) shift = step;
      x.style.transform = shift ? `translateY(${shift}px)` : '';
    });
  };
  const onMove = (ev) => {
    const dy = ev.clientY - startY;
    if (!moved && Math.abs(dy) < 4) return;
    if (!moved) {
      moved = true;
      list.classList.add('dragging');
      r.classList.add('lifted');
    }
    place(dy);
  };
  const end = (commit) => {
    grip.removeEventListener('pointermove', onMove);
    grip.removeEventListener('pointerup', onUp);
    grip.removeEventListener('pointercancel', onCancel);
    document.removeEventListener('keydown', onKey, true);
    list.classList.remove('dragging');
    r.classList.remove('lifted');
    rows.forEach((x) => { x.style.transform = ''; });
    busy = false;
    if (commit && moved && to !== from) move(r.dataset.url, to, false, r.dataset.place);
    else if (stale) load();
  };
  const onUp = () => end(true);
  const onCancel = () => end(false);
  const onKey = (ev) => {
    if (ev.key === 'Escape') {
      ev.preventDefault();
      end(false);
    }
  };
  grip.addEventListener('pointermove', onMove);
  grip.addEventListener('pointerup', onUp);
  grip.addEventListener('pointercancel', onCancel);
  document.addEventListener('keydown', onKey, true);
}

async function start() {
  await loadStrings();
  $('q').placeholder = S.search;
  $('q').setAttribute('aria-label', S.search);
  list.setAttribute('aria-label', S.title);
  let timer = 0;
  $('q').addEventListener('input', () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      query = $('q').value.trim();
      render();
    }, 80);
  });
  $('q').addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && $('q').value) {
      $('q').value = '';
      query = '';
      render();
    } else if (e.key === 'ArrowDown') {
      const first = list.querySelector('.page');
      if (first) {
        e.preventDefault();
        first.focus();
      }
    }
  });
  window.addEventListener('scroll', () => {
    document.querySelector('.top').classList.toggle('scrolled', window.scrollY > 4);
  }, { passive: true });
  // Changed elsewhere (the star, the bar's menu, another window): the browser says so.
  document.addEventListener('pw-changed', () => load());
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') load();
  });
  window.addEventListener('pageshow', (e) => { if (e.persisted) load(); });
  await load();
}

start();
