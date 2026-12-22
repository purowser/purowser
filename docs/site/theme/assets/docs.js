// What a page of the docs does beyond being read: the light, copying, the mark in the contents, finding, small cards.
// Every page is whole without it.
const root = document.documentElement, base = new URL(root.dataset.base.replace(/\/?$/, '/'), location);
const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = (t) => t.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const article = $('article'), tree = $('.tree'), toc = $('.toc'), field = $('[data-find].field');
const still = matchMedia('(prefers-reduced-motion: reduce)'), night = matchMedia('(prefers-color-scheme: dark)'), narrow = matchMedia('(max-width: 860px)');
const keep = { get: (k) => { try { return localStorage.getItem(k); } catch { return null; } }, set: (k, v) => { try { if (v) localStorage.setItem(k, v); else localStorage.removeItem(k); } catch { /* storage is off */ } } };

/* ---- Light or dark: what was chosen here, else the system's ---- */
const LOOK = 'purowser-docs-look';
const light = () => { root.dataset.theme = keep.get(LOOK) || (night.matches ? 'dark' : 'light'); };
night.addEventListener('change', light);
addEventListener('storage', light);

// A ring is for the keyboard: after a press of the pointer there is none until Tab moves the focus.
addEventListener('pointerdown', () => { root.dataset.hand = ''; }, true);
addEventListener('keydown', (e) => { if (e.key === 'Tab') delete root.dataset.hand; }, true);

/* ---- Copying ---- */
// `what` may still be on its way (a page's Markdown): the clipboard takes the promise, so the press still counts.
async function copy(what, button) {
  const ok = () => { button.classList.add('ok'); clearTimeout(button.t); button.t = setTimeout(() => button.classList.remove('ok'), 1600); };
  try {
    if (typeof what === 'string') await navigator.clipboard.writeText(what);
    else await navigator.clipboard.write([new ClipboardItem({ 'text/plain': what.then((t) => new Blob([t], { type: 'text/plain' })) })]);
    return ok();
  } catch { /* the older way */ }
  const text = await Promise.resolve(what).catch(() => null); if (text === null) return;
  const t = Object.assign(document.createElement('textarea'), { value: text }); t.style.cssText = 'position:fixed;top:0;opacity:0';
  document.body.append(t); t.select(); const done = document.execCommand('copy'); t.remove();
  // Not allowed: nothing says it was copied, and the code is left selected for the reader's own ⌘C.
  if (done) ok(); else { const c = $('code', button.parentElement); if (c) getSelection().selectAllChildren(c); }
}
const pageMarkdown = () => fetch('index.md').then((r) => { if (!r.ok) throw new Error(r.status); return r.text(); });

/* ---- The menu keeps its place from page to page, and shows the open page ---- */
const TREE = 'purowser-docs-tree';
if (tree) {
  const area = $('.area.on', tree), id = area ? $$('.area', tree).indexOf(area) : -1;
  let was = null; try { was = JSON.parse(sessionStorage.getItem(TREE)); } catch { /* none */ }
  if (was?.id === id) tree.scrollTop = was.y;
  const c = $('.on [aria-current=page]', tree), b = tree.getBoundingClientRect(), r = c?.getBoundingClientRect();
  if (r?.height && (r.top < b.top + 8 || r.bottom > b.bottom - 30)) tree.scrollTop += r.top - b.top - tree.clientHeight / 2;
  addEventListener('pagehide', () => { try { sessionStorage.setItem(TREE, JSON.stringify({ id, y: tree.scrollTop })); } catch { /* storage is off */ } });
  // Collapsed, an icon says its page's name.
  tree.addEventListener('pointerover', (e) => {
    const a = e.target.closest('a'); if (!a || !('fold' in root.dataset) || narrow.matches) return;
    const r = a.getBoundingClientRect(); show(`<b>${esc(a.textContent.trim())}</b>`, 'tip', { left: r.right + 14, bottom: r.top - 9, top: r.top });
  });
  tree.addEventListener('pointerleave', () => { if ('fold' in root.dataset) hide(); });
}
const fold = $('.fold');
function folded(on) {
  if (on) root.dataset.fold = ''; else delete root.dataset.fold;
  const w = on ? 'Show the menu' : 'Collapse the menu'; fold.dataset.tip = w; fold.setAttribute('aria-label', w);
}
if (fold) { folded('fold' in root.dataset); fold.onclick = () => { const on = !('fold' in root.dataset); folded(on); keep.set('purowser-docs-fold', on ? '1' : ''); hide(); }; }

/* ---- Which part is being read ---- */
const heads = $$('h2,h3,h4', article).filter((h) => h.id), marks = heads.map((h) => $(`a[href="#${CSS.escape(h.id)}"]`, toc));
let tops = [], spotAt = -2, held = -1, landed = null;
heads.reduce(([two, three], h, i) => { const l = +h.tagName[1]; h.up = l === 4 ? (three >= 0 ? three : two) : l === 3 ? two : -1; return l === 2 ? [i, -1] : l === 3 ? [two, i] : [two, three]; }, [-1, -1]);
// A part that was asked for (in the contents, the search, an address) stays marked until the reader moves on from it,
// however short it is.
const hold = (e) => { held = heads.indexOf(e); landed = null; };
for (const t of ['wheel', 'touchmove']) addEventListener(t, () => { if (landed === null) held = -1; }, { passive: true });
const measure = () => { tops = heads.map((h) => h.getBoundingClientRect().top + scrollY); };
function spot(force) {
  // The line being read is near the top, and moves down over the last screen so that the last headings get their turn.
  const vh = innerHeight, most = root.scrollHeight - vh, head = parseFloat(getComputedStyle(root).getPropertyValue('--top')) || 0, tail = Math.min(vh * .7, Math.max(1, most));
  const at = Math.min(180, vh * .22), line = scrollY + head + at + Math.max(0, 1 - (most - scrollY) / tail) * (vh - head - at - 20);
  let n = -1; for (let i = 0; i < tops.length && tops[i] <= line; i++) n = i;
  if (held >= 0) {
    if (landed === null) { if (Math.abs(Math.min(most, tops[held] - parseFloat(getComputedStyle(root).scrollPaddingTop)) - scrollY) < 3) landed = scrollY; }
    else if (Math.abs(scrollY - landed) > 40) held = -1;
    if (held >= 0) n = held;
  }
  if (n === spotAt && !force) return;
  const back = n < spotAt, open = n < 0 ? -1 : heads[n].tagName === 'H4' ? heads[n].up : n; spotAt = n;
  marks.forEach((a, i) => { if (!a) return; if (i === n) a.setAttribute('aria-current', 'location'); else a.removeAttribute('aria-current'); if (heads[i].tagName === 'H4') a.classList.toggle('open', heads[i].up === open); });
  const c = marks[n], bar = $('.at', toc);
  if (bar) { bar.style.setProperty('--h', c ? c.offsetHeight + 'px' : '0px'); if (c) bar.style.setProperty('--y', c.offsetTop + 'px'); }
  if (c && toc.scrollHeight > toc.clientHeight + 4) {
    const r = c.getBoundingClientRect(), b = toc.getBoundingClientRect(), edge = Math.min(120, b.height * .25);
    if (r.top < b.top + edge || r.bottom > b.bottom - edge) toc.scrollTo({ top: toc.scrollTop + r.top - b.top - b.height * .4, behavior: still.matches ? 'instant' : 'smooth' });
  }
  said(n < 0 ? '' : heads[n].dataset.t, back);
}
// The part being read is the last word of the address, and rolls the way you scroll.
function said(text, back) {
  const part = $('.part'); if (part) part.textContent = text;
  const el = $('.now', field), old = el && $('span:not(.out)', el); if (!old || old.textContent === text) return;
  $$('.out', el).forEach((o) => o.remove()); el.classList.toggle('back', back);
  if (old.textContent) { old.className = 'out'; setTimeout(() => old.remove(), 300); } else old.remove();
  el.insertAdjacentHTML('beforeend', `<span>${esc(text)}</span>`);
}
addEventListener('scroll', () => { spot(); hide(); }, { passive: true });
new ResizeObserver(() => { measure(); spot(true); }).observe(article);
const asked = () => { let e = null; try { e = document.getElementById(decodeURIComponent(location.hash.slice(1))); } catch { /* a broken address is no address */ } if (e) { hold(e); spot(true); } };
addEventListener('hashchange', asked); asked();
// Within a page a near part is glided to, and a far one jumped to. The address and the way back stay the browser's.
document.addEventListener('click', (e) => {
  const a = e.target.closest('a[href^="#"]'); if (!a || e.metaKey || e.ctrlKey || e.shiftKey) return;
  delete root.dataset.open; shut(); const to = document.getElementById(decodeURIComponent(a.getAttribute('href').slice(1))); if (!to) return;
  if (!still.matches && Math.abs(to.getBoundingClientRect().top) < innerHeight * 3) { root.style.scrollBehavior = 'smooth'; clearTimeout(root.t); root.t = setTimeout(() => { root.style.scrollBehavior = ''; }, 900); }
  hold(to);
});

/* ---- One thing said several ways: choosing one chooses it everywhere, on the next page too ---- */
const WAYS = 'purowser-docs-ways', sets = $$('.tabbed-set'); let ways = []; try { ways = JSON.parse(keep.get(WAYS)) || []; } catch { /* none */ }
for (const s of sets) {
  const inputs = $$(':scope>input', s), labels = $$('.tabbed-labels>label', s), names = labels.map((l) => l.textContent.trim()), plate = document.createElement('i');
  $('.tabbed-labels', s).append(plate); s.classList.add('glides');
  s.aim = () => { const l = labels[inputs.findIndex((i) => i.checked)]; if (l) { plate.style.setProperty('--w', l.offsetWidth + 'px'); plate.style.setProperty('--x', l.offsetLeft + 'px'); } };
  s.best = () => { const n = ways.map((w) => names.indexOf(w)).find((n) => n >= 0); if (n >= 0) inputs[n].checked = true; s.aim(); };
  inputs.forEach((r, n) => r.addEventListener('change', () => {
    const y = s.getBoundingClientRect().top; ways = [names[n], ...ways.filter((w) => w !== names[n])].slice(0, 12); keep.set(WAYS, JSON.stringify(ways));
    for (const o of sets) o.best(); scrollBy({ top: s.getBoundingClientRect().top - y, behavior: 'instant' });
  }));
  s.best(); new ResizeObserver(s.aim).observe(s);
}

/* ---- Words that name something in the picture point at it ---- */
for (const w of $$('.at-word')) {
  const pics = $$('.shot'), pic = pics.filter((p) => p.compareDocumentPosition(w) & 4).pop() || pics[0], ring = pic && $('.ring', pic); if (!ring) continue;
  const own = ring.style.cssText, on = () => { const v = w.dataset.at.split(' '); ['left', 'top', 'width', 'height'].forEach((k, i) => { ring.style[k] = v[i] + '%'; }); }, off = () => { ring.style.cssText = own; };
  w.tabIndex = 0; w.onpointerenter = w.onfocus = on; w.onpointerleave = w.onblur = off;
}

/* ---- Finding ---- */
let finder, list = [], sel = 0, index = null, coming = null;
const load = () => (coming ??= fetch(new URL('search.json', base)).then((r) => r.json()).then((d) => { index = d; }).catch(() => { coming = null; }));
for (const b of $$('[data-find]')) b.addEventListener('pointerenter', load, { once: true });
function find(q) {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean), hits = [];
  for (const i of index.items) {
    const t = i.t.toLowerCase(), x = i.x.toLowerCase(); let n = 0;
    for (const w of words) {
      const a = t.indexOf(w), b = x.indexOf(w); if (a < 0 && b < 0) { n = 0; break; }
      n += (t === w ? 8 : 0) + (a === 0 ? 12 : a > 0 ? (/[\s._-]/.test(t[a - 1]) ? 9 : 5) : 0) + (b >= 0 ? 2 : 0);
    }
    // A page before its parts, and a type of the protocol after what is written for people.
    if (n) hits.push({ ...i, n: n + (i.l === 1 ? 8 : 0) - (i.h.startsWith('type-') ? 8 : 0) });
  }
  return hits.sort((a, b) => b.n - a.n).slice(0, 10);
}
function lit(text, q) {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean).map((w) => esc(w).replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  return words.length ? esc(text).replace(new RegExp('(' + words.join('|') + ')', 'gi'), '<mark>$1</mark>') : esc(text);
}
function bit(text, q) {
  const at = Math.max(0, ...q.toLowerCase().split(/\s+/).filter(Boolean).map((w) => text.toLowerCase().indexOf(w)));
  const from = at > 40 ? text.lastIndexOf(' ', at - 24) + 1 : 0; return (from ? '… ' : '') + text.slice(from, from + 130);
}
let before = null;
function seek() {
  if (finder) return; hide(); leave(); delete root.dataset.open; before = document.activeElement;
  finder = document.createElement('div');
  finder.innerHTML = `<div class="veil"></div><div class="finder" role="dialog" aria-modal="true" aria-label="Search the docs"><label>${$('svg', $('[data-find]')).outerHTML}<input type="text" placeholder="Search the docs" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Search the docs"></label><div class="hits"></div></div>`;
  document.body.append(finder); const input = $('input', finder); input.oninput = fill;
  // On a wide window it opens in the field itself.
  if (!narrow.matches && field) { const r = field.getBoundingClientRect(), f = $('.finder', finder); f.classList.add('here'); f.style.cssText = `left:${r.left}px;top:${r.top - 3}px;width:${r.width}px`; }
  input.focus(); fill(); if (!index) load().then(() => finder && fill());
}
function shut() { if (!finder) return; finder.remove(); finder = null; before?.focus?.({ preventScroll: true }); }
function fill() {
  const q = $('input', finder).value.trim(), hits = $('.hits', finder); sel = 0;
  if (!index) { hits.innerHTML = `<p>${coming ? 'One moment…' : 'The search couldn’t be loaded.'}</p>`; list = []; return; }
  const row = (i) => `<a href="${new URL(i.p + (i.h ? '#' + i.h : ''), base).href}">${/^[a-z]+\.\w+$/.test(i.t) ? `<code>${lit(i.t, q)}</code>` : lit(i.t, q)}${i.l > 1 ? ` <span>in ${esc(index.pages[i.p])}</span>` : ''}<small>${lit(bit(i.x, q), q)}</small></a>`;
  const r = q ? find(q) : index.often.map((p) => index.items.find((i) => i.p === p && i.l === 1));
  hits.innerHTML = (q ? '' : '<p>Often opened</p>') + (r.length ? r.map(row).join('') : `<p>Nothing here says “${esc(q)}”.</p>`);
  list = $$('a', hits); mark(); hits.scrollTop = 0;
}
function mark() { list.forEach((a, i) => a.classList.toggle('sel', i === sel)); list[sel]?.scrollIntoView({ block: 'nearest' }); }
document.addEventListener('pointermove', (e) => { const a = finder && e.target.closest('.hits a'); if (a && list[sel] !== a) { sel = list.indexOf(a); mark(); } });
addEventListener('keydown', (e) => {
  if ((e.key === 'k' && (e.metaKey || e.ctrlKey)) || (e.key === '/' && !finder && !/INPUT|TEXTAREA/.test(document.activeElement.tagName))) { e.preventDefault(); return seek(); }
  if (e.key === 'Escape') { shut(); hide(); leave(); delete root.dataset.open; return; }
  if (!finder) return;
  if (e.key === 'Tab') { e.preventDefault(); return; }
  if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && list.length) { e.preventDefault(); sel = (sel + (e.key === 'ArrowDown' ? 1 : list.length - 1)) % list.length; mark(); }
  if (e.key === 'Enter' && list[sel]) { e.preventDefault(); list[sel].click(); }
});

/* ---- A small card: what a link leads to, or what a type is ---- */
let card, wait;
function hide() { clearTimeout(wait); card?.remove(); card = null; }
function show(html, cls, r) {
  hide(); card = document.createElement('div'); card.className = 'peek ' + cls; card.innerHTML = html; document.body.append(card);
  card.style.left = Math.max(12, Math.min(innerWidth - card.offsetWidth - 12, r.left - 6)) + 'px';
  card.style.top = (r.bottom + 8 + card.offsetHeight > innerHeight - 8 ? Math.max(8, r.top - card.offsetHeight - 8) : r.bottom + 7) + 'px';
}
function type(a) {
  const h = document.getElementById(a.hash.slice(1)); if (!h) return; let html = `<b>${esc(h.dataset.t)}</b>`;
  for (let e = h.nextElementSibling; e && !/^H\d$/.test(e.tagName); e = e.nextElementSibling) html += e.matches('p') ? `<div>${e.innerHTML}</div>` : `<pre>${esc($('code', e)?.textContent || '')}</pre>`;
  show(html, 'what', a.getBoundingClientRect());
}
document.addEventListener('pointerover', (e) => {
  if (e.pointerType !== 'mouse') return; clearTimeout(wait);
  if (e.target.closest('.peek') || ('fold' in root.dataset && e.target.closest('.tree'))) return;
  const t = e.target.closest('.type'), a = !t && e.target.closest('article a[data-peek]');
  if (t) wait = setTimeout(() => type(t), 140);
  else if (a) wait = setTimeout(() => { const [n, d] = a.dataset.peek.split('\n'); show(`<b>${esc(n)}</b>${esc(d)}`, '', a.getBoundingClientRect()); }, 260);
  else if (card) wait = setTimeout(hide, 160);
});
document.addEventListener('focusin', (e) => { if (e.target.matches?.('.type') && !('hand' in root.dataset)) type(e.target); });

/* ---- Resting on a tab shows its pages ---- */
const tabs = $('.tabs'); let sub, soon, gone;
function leave() { clearTimeout(soon); sub?.remove(); sub = null; }
tabs?.addEventListener('pointerover', (e) => {
  const t = e.target.closest('.tab'); if (!t || e.pointerType !== 'mouse') return; clearTimeout(gone); clearTimeout(soon);
  soon = setTimeout(() => {
    leave(); sub = document.createElement('div'); sub.className = 'sub';
    for (const g of $$('.grp', $$('.area', tree)[$$('.tab', tabs).indexOf(t)])) sub.append(g.cloneNode(true));
    sub.style.left = t.getBoundingClientRect().left + 'px'; document.body.append(sub);
    sub.onpointerenter = () => clearTimeout(gone); sub.onpointerleave = () => { gone = setTimeout(leave, 140); };
  }, sub ? 40 : 260);
});
tabs?.addEventListener('pointerleave', () => { clearTimeout(soon); gone = setTimeout(leave, 140); });

/* ---- Buttons ---- */
document.addEventListener('click', (e) => {
  const on = (s) => e.target.closest(s);
  if (on('[data-find]')) return seek();
  if (on('.veil')) return shut();
  if (on('.copy')) return copy($('code', on('.copy').parentElement).textContent.replace(/\n$/, ''), on('.copy'));
  if (on('[data-copy]')) return copy(pageMarkdown(), on('[data-copy]'));
  if (on('[data-shade]')) { keep.set(LOOK, root.dataset.theme === 'dark' ? 'light' : 'dark'); root.dataset.theme = root.dataset.theme === 'dark' ? 'light' : 'dark'; return; }
  if (on('.shot')) return on('.shot').classList.toggle('whole');
  const o = on('[data-sheet]'); if (o) { if (root.dataset.open === o.dataset.sheet) delete root.dataset.open; else root.dataset.open = o.dataset.sheet; return; }
  if (!on('.peek')) hide();
});
// Back to a page kept as it was left: nothing of its menus stays open.
addEventListener('pageshow', (e) => { if (!e.persisted) return; delete root.dataset.open; shut(); hide(); leave(); light(); measure(); spot(true); });
