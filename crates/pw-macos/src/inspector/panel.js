// The Agent Inspector's panel. The browser tells it what an agent is given of the page (`window.pwInspector`, called
// from Rust); it writes that down and says what the user points at. Everything it shows of a page is set as text:
// nothing a site wrote is ever markup here.
'use strict';
(() => {
  const root = Object.fromEntries(['side', 'foot', 'film', 'under', 'missed'].map((id) => [id, document.getElementById(id)]));
  let words = {};
  // What is shown: `state` (whose tab it is, or why there is nothing), `look` (the elements and the text of the page as
  // it is now).
  let state = null;
  let look = null;
  // What agents did on the page, step by step, and what that comes to.
  let rows = [];
  let work = null;
  // The step the user went back to (`null`: the page is shown as it is now), whether they want it after the step, and
  // the newest step there was as they went. `past`: that moment, once the browser told it.
  let chosen = null;
  let wanted = false;
  // The side they chose themselves.
  let choice = null;
  let seen = 0;
  let past = null;
  // The step the pointer is on.
  let pointed = null;
  // What was made of the steps (code, a test), or why it wasn't; whether it is being made; and the card that asks for a
  // workflow's name.
  let made = null;
  let making = false;
  let naming = null;
  let touched = null;
  let hot = null;
  let pinned = null;
  let place = null;
  // What stands beside the page: the agent's `steps` (they stand under it as well then), the `elements` or the `text`;
  // and which of those two it was last.
  let view = 'elements';
  let list = 'elements';
  let query = '';
  let picking = false;
  // A press on the page was kept from it (`free`: nothing is asked in the bar over an agent's page).
  let missed = null;
  // Rows for elements past the first answer: many on a big page, shown in parts.
  const PART = 200;
  let parts = 1;

  const say = (kind, more = {}) => window.webkit.messageHandlers.pwInspectorPanel.postMessage(JSON.stringify({ kind, ...more }));
  const el = (tag, cls, ...kids) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    e.append(...kids.filter((k) => k !== null && k !== undefined && k !== false));
    return e;
  };
  // `{name}` in a pack's words.
  const fill = (text, values) => String(text || '').replace(/\{(\w+)\}/g, (m, k) => (k in values ? values[k] : m));
  const w = (key, values) => fill(words[key], values || {});
  // Words about `n` things: the pack has some for one of its own.
  const counted = (key, n, values) => w(n === 1 && words[key + '_one'] ? key + '_one' : key, { n: number(n), ...values });
  const lang = () => document.documentElement.lang || 'en';
  const number = (n) => Number(n).toLocaleString(lang());

  // ── Signs ──
  const SIGNS = {
    link: 'M6.6 9.4l2.8-2.8M7.4 4.6l1.2-1.2a2.83 2.83 0 014 4l-1.2 1.2M8.6 11.4l-1.2 1.2a2.83 2.83 0 01-4-4l1.2-1.2',
    button: 'M3.75 4.5h8.5a2 2 0 012 2v3a2 2 0 01-2 2h-8.5a2 2 0 01-2-2v-3a2 2 0 012-2zM5.5 8h5',
    field: 'M2.75 4.5h10.5a1 1 0 011 1v5a1 1 0 01-1 1H2.75a1 1 0 01-1-1v-5a1 1 0 011-1zM4.5 6.75v2.5',
    choice: 'M8 2.25a5.75 5.75 0 110 11.5 5.75 5.75 0 010-11.5zM5.5 8.25l1.75 1.75 3.25-3.75',
    group: 'M2.5 4.5h11M2.5 8h11M2.5 11.5h7',
    menu: 'M2.75 4.5h10.5a1 1 0 011 1v5a1 1 0 01-1 1H2.75a1 1 0 01-1-1v-5a1 1 0 011-1zM9.25 7.25L10.75 9l1.5-1.75',
    covered: 'M2.25 2.25h7.5v7.5h-7.5zM6.25 11.75v2h7.5v-7.5h-2',
    off: 'M8 2.25a5.75 5.75 0 110 11.5 5.75 5.75 0 010-11.5zM4 12l8-8',
    hand: 'M5 8V4.1a1 1 0 012 0V7m0-3.9V3a1 1 0 012 0v4m0-3.2a1 1 0 012 0V8m0-2.2a1 1 0 012 0v3.7a4.25 4.25 0 01-4.25 4.25h-.5a4.5 4.5 0 01-3.6-1.8L3 9.9a1.05 1.05 0 011.6-1.35L5 9',
    more: 'M7 2.75a4.25 4.25 0 110 8.5 4.25 4.25 0 010-8.5zM10.25 10.25l3.25 3.25',
    check: 'M3.5 8.5l3 3 6-7',
    no: 'M8 2.25a5.75 5.75 0 110 11.5 5.75 5.75 0 010-11.5zM8 5v3.75M8 11v.01',
    down: 'M8 3v9.5M4 8.75l4 4 4-4',
    send: 'M8 13V3.5M4 7.25l4-4 4 4',
    person: 'M8 2.5a2.6 2.6 0 110 5.2 2.6 2.6 0 010-5.2zM3 13.5a5 5 0 0110 0',
    key: 'M13 4v3.25a1.75 1.75 0 01-1.75 1.75H3.25M5.75 6.25L3 9l2.75 2.75',
    play: 'M5 3.25l7.5 4.75L5 12.75z',
    code: 'M6 4.5L2.5 8 6 11.5M10 4.5L13.5 8 10 11.5',
    spark: 'M8 2.5l1.35 4.15L13.5 8l-4.15 1.35L8 13.5l-1.35-4.15L2.5 8l4.15-1.35z',
    frame: 'M2.25 3.25h11.5v9.5H2.25zM2.25 6h11.5',
    where: 'M8 14s4.5-4.1 4.5-7.25a4.5 4.5 0 10-9 0C3.5 9.9 8 14 8 14zM8 8.25a1.5 1.5 0 100-3 1.5 1.5 0 000 3z',
    close: 'M4 4l8 8M12 4l-8 8',
    back: 'M9.75 3.5L5.25 8l4.5 4.5',
    next: 'M6.25 3.5L10.75 8l-4.5 4.5',
    pick: 'M13.75 6.5V3.25a1 1 0 00-1-1h-9.5a1 1 0 00-1 1v9.5a1 1 0 001 1H6.5M8 8l5.75 2.1-2.55 1.1-1.1 2.55z',
  };
  const sign = (name, cls) => {
    const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    s.setAttribute('viewBox', '0 0 16 16');
    s.setAttribute('aria-hidden', 'true');
    if (cls) s.setAttribute('class', cls);
    const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    p.setAttribute('d', SIGNS[name] || SIGNS.button);
    s.append(p);
    return s;
  };
  const signOf = (e) => (e.role === 'combobox' || e.role === 'listbox' ? 'menu' : e.kind);

  // ── What it says about an element ──
  // What the list and the text are of: the moment gone back to, or the page as it is now. (Of a moment the elements
  // aren't always known.)
  const shown = () => past || look;
  const all = () => (shown() && shown().elements) || [];
  const listed = () => all().filter((e) => e.kind !== 'group');
  const byRef = (ref) => (ref === null ? undefined : all().find((e) => e.ref === ref));
  const agent = () => (state && state.agent) || '';
  // Whether a click on the page keeps an element here. Else the page is the user's to use, and has their clicks.
  const keeps = () => !!past || picking || !(state && state.usable);
  const kindName = (e) => {
    const name = { combobox: w('popup'), listbox: w('popup'), searchbox: w('search_field'), textbox: w('text_field'), radio: w('radio'), checkbox: w('checkbox'), tab: w('tab'), frame: w('frame'), alert: w('message'), status: w('message'), log: w('message') }[e.role] || w(e.kind);
    const states = [...(e.checked ? ['checked'] : []), ...(e.says || [])];
    return states.reduce((kind, state) => fill(w('with_state'), { kind, state: w(state) }), name);
  };
  const isTouched = (e) => !past && !!touched && touched.ref === e.ref;
  // The step gone back to is about it; it came with that step.
  const isOwn = (e) => !!past && past.mine === e.ref;
  const isFresh = (e) => !!past && past.fresh.includes(e.ref);
  // [sign, words, how it looks]
  const states = (e) => {
    const out = [];
    if (e.covered) out.push(['covered', w('covered'), 'warn']);
    if (e.off) out.push(['off', w('off'), 'warn']);
    if (e.sends && !e.off) out.push(['hand', fill(w({ asks: 'asks', goes: 'goes', refused: 'refused' }[shown().sends] || 'asks'), { why: w('why_' + e.sends) }), shown().sends === 'goes' ? 'plain' : 'warn']);
    if (!e.told) out.push(['more', w('late'), 'plain']);
    if (isTouched(e)) out.push(['spark', w('touched', { agent: touched.agent }), 'mine']);
    if (e.frame) out.push(['frame', w('in_frame', { site: e.frame }), 'plain']);
    if (e.place !== 'on') out.push(['where', w(e.place === 'above' ? 'above' : 'below'), 'plain']);
    return out;
  };

  // ── The panel ──
  const button = (cls, label, sig, press) => {
    const b = el('button', cls, sig ? sign(sig) : label);
    b.type = 'button';
    if (sig) { b.title = label; b.setAttribute('aria-label', label); }
    b.addEventListener('click', press);
    return b;
  };
  const segment = (label, options, now, set) => {
    const s = el('div', 'seg', ...options.map(([v, text]) => {
      const b = button('', text, null, () => set(v));
      b.setAttribute('aria-pressed', String(v === now));
      return b;
    }));
    s.setAttribute('role', 'group');
    s.setAttribute('aria-label', label);
    return s;
  };

  // Whether an agent works here, or one did something here.
  const stepped = () => rows.length > 0 || !!agent();
  const head = () => {
    const ways = segment(w('ways'), [['steps', w('steps_view')], ['elements', w('elements')], ['text', w('text')]], view, show);
    // On while a click on the page keeps what it lands on. So it does on the page as it was, and on one an agent works on
    // until the user takes it over: pressed there, the browser says who has the page.
    const locked = !!state && !state.usable;
    const pick = button('icon', w('pick'), 'pick', () => (locked ? say('pick', { on: true }) : setPicking(!picking)));
    pick.setAttribute('aria-pressed', String(keeps()));
    pick.hidden = !state || !!state.why;
    pick.disabled = chosen !== null;
    return el('div', 'head', el('h1', '', w('title')), ways, pick, button('icon', w('close'), 'close', () => say('close')));
  };

  const setPicking = (on) => { picking = on; say('pick', { on }); draw(); };
  // The steps, the elements or the text. At a step they are that moment's, and nothing is chosen for later by it.
  const show = (what) => {
    if (what === view) return;
    view = what;
    if (what !== 'steps') list = what;
    forget();
    // (Where there are none, the elements are what one looks at: that says nothing about an agent's tab.)
    if (chosen === null && (what === 'steps' || stepped())) say('steps', { on: what === 'steps' });
    draw();
    drawFilm(true);
  };

  const clock = (at) => new Date(at).toLocaleTimeString(lang(), { hour: 'numeric', minute: '2-digit', second: '2-digit' });
  // How long something took.
  const lasts = (ms) => {
    const n = (v, digits = 0) => v.toLocaleString(lang(), { maximumFractionDigits: digits, minimumFractionDigits: digits });
    if (ms < 95) return w('milliseconds', { n: n(ms) });
    if (ms < 59500) return w('seconds', { n: n(ms / 1000, ms < 9950 ? 1 : 0) });
    const s = Math.round(ms / 1000);
    return w('minutes', { m: n(Math.floor(s / 60)), s: n(s % 60) });
  };

  // How many tokens a text is, near enough to compare pages: by the shapes of its words. Measured against a real
  // tokenizer on 115 answers agents got: the middle one is right, eight in ten within 6%.
  const tokens = (text) => {
    let n = 0;
    for (const [m] of text.matchAll(/[A-Za-z]+|\d+|[^\sA-Za-z\d]+|\n+/g)) {
      if (/^[A-Za-z]/.test(m)) n += 1 + (m.length > 9) + (m.length > 14);
      else if (/^\d/.test(m)) n += Math.ceil(m.length / 3);
      else if (m[0] === '\n') n += .6;
      else if (/^[\x00-\x7f]*$/.test(m)) n += Math.ceil(m.length / 3) * .9;
      else n += new TextEncoder().encode(m).length / 2.6;
    }
    return n * 1.05;
  };
  const rounded = (n) => {
    const step = 10 ** Math.max(0, Math.floor(Math.log10(Math.max(1, n))) - 1);
    return Math.round(n / step) * step;
  };
  const sizeOf = (text) => w('size', { bytes: number(new TextEncoder().encode(text).length), tokens: number(rounded(tokens(text))) });

  const summary = () => {
    const box = (first, ...more) => el('div', 'sum', el('b', '', first), ...more.filter(Boolean).map((text) => el('div', '', text)));
    // Of a step the text is an answer: its own, or the last one its agent had before it.
    if (past && view === 'text') {
      const t = past.text;
      return box(t.of, t.words && t.at && w('given_when', { agent: past.agent, time: clock(t.at) }), t.words && sizeOf(t.words), t.cut && w('given_cut'));
    }
    if (past && !past.elements) return box(w('had_none'), past.at && clock(past.at));
    const found = listed();
    const told = found.filter((e) => e.told).length;
    const covered = found.filter((e) => e.covered && (past || e.told)).length;
    const some = told < found.length;
    let first = past ? counted('had', found.length)
      : agent() ? counted(some ? 'agent_some' : 'agent_sees', told, { agent: agent(), all: number(found.length) })
        : counted(some ? 'would_see_some' : 'would_see', told, { all: number(found.length) });
    if (covered) first = w('with_covered', { first, n: number(covered) });
    const rule = shown().policy;
    return box(first, past ? clock(past.at) : sizeOf(look.text), !past && look.cut && w('given_cut'), rule && w({ ask: 'policy_ask', 'read-only': 'policy_read_only' }[rule]));
  };

  const matches = (e) => {
    const q = query.trim().toLocaleLowerCase(lang());
    return !q || `${e.name} ${kindName(e)} ${e.ref} ${e.heading || ''}`.toLocaleLowerCase(lang()).includes(q);
  };
  const item = (e) => {
    const name = el('span', e.name ? '' : 'no', e.name || w('no_name'));
    const row = el('div', `item k-${e.kind}${e.told ? '' : ' late'}${isOwn(e) ? ' own' : ''}`, sign(signOf(e)), name,
      ...states(e).filter((s) => s[2] === 'warn').map((s) => sign(s[0], 'flag')),
      (isTouched(e) || isOwn(e) || isFresh(e)) && sign('spark', 'flag mine'),
      el('u', '', String(e.ref)));
    row.dataset.ref = e.ref;
    row.id = 'e' + e.ref;
    row.setAttribute('role', 'option');
    return row;
  };
  const elements = () => {
    const found = listed().filter(matches);
    const box = el('div', 'list');
    let last = null;
    for (const e of found.filter((x) => x.told)) {
      const h = e.frame ? w('in_frame', { site: e.frame }) : e.heading || w('top');
      if (h !== last) box.append(el('h2', '', h));
      last = h;
      box.append(item(e));
    }
    const late = found.filter((e) => !e.told);
    if (late.length) {
      box.append(el('h2', '', w('late_title', { n: number(late.length) })));
      for (const e of late.slice(0, PART * parts)) box.append(item(e));
      if (late.length > PART * parts) box.append(button('more', w('show_more', { n: number(Math.min(PART, late.length - PART * parts)) }), null, () => { parts += 1; draw(); }));
    }
    if (!found.length) box.append(el('p', 'empty', query ? w('none_found', { words: query }) : w('no_elements')));
    box.tabIndex = 0;
    box.setAttribute('role', 'listbox');
    box.setAttribute('aria-label', w('elements'));
    return box;
  };
  const text = () => {
    const known = new Map(all().map((e) => [e.ref, e]));
    // Many at once are the page itself: nothing stands out among them.
    const few = !!past && past.fresh.length < 5;
    const box = el('div', 'raw', ...(past ? past.text.words : look.text).split('\n').map((line) => {
      const m = /^\s*\[(\d+)\]/.exec(line);
      const e = m && known.get(+m[1]);
      const row = el('div', m ? `k-${e ? e.kind : 'group'}${e && (isOwn(e) || (few && isFresh(e))) ? ' own' : ''}` : '', line);
      if (m) row.dataset.ref = m[1];
      return row;
    }));
    box.tabIndex = 0;
    return box;
  };
  const find = () => {
    const input = el('input');
    input.type = 'search';
    input.value = query;
    input.placeholder = w('find');
    input.setAttribute('aria-label', w('find'));
    input.addEventListener('input', () => { query = input.value; parts = 1; drawList(); });
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && query) { e.stopPropagation(); query = ''; input.value = ''; drawList(); }
      if (e.key === 'ArrowDown') { e.preventDefault(); listBox().focus(); step(1); }
    });
    return el('label', 'find', sign('more'), input);
  };

  // ── The steps in words ──
  // They stay as they are while an agent goes on, as their signs do under the page: one that is being pressed isn't
  // replaced.
  const lines = el('div', 'list lines');
  const line = (r) => {
    const b = el('button', `item k-${r.kind}${r.state === 'waits' || r.state === 'going' ? ' wait' : ''}`, sign(r.sign), el('span', '', r.line),
      r.flag && (!r.asked || r.state === 'failed') && sign('no', 'flag'), r.asked && sign('hand', 'flag'), r.took !== undefined && el('u', '', lasts(r.took)));
    b.type = 'button';
    b.title = r.whole || r.title;
    b.dataset.step = r.id;
    b.addEventListener('click', () => choose(r.id));
    return b;
  };
  const setLines = (from, more) => {
    for (const b of Array.from(lines.querySelectorAll('.item')).slice(from)) b.remove();
    while (lines.lastElementChild && lines.lastElementChild.matches('h2')) lines.lastElementChild.remove();
    let on = Array.from(lines.querySelectorAll('h2')).pop()?.dataset.on;
    for (const r of more) {
      if (r.on !== on) {
        const page = el('h2', '', el('span', '', r.on), el('time', '', clock(r.at)));
        on = page.dataset.on = r.on;
        lines.append(page);
      }
      lines.append(line(r));
    }
  };
  lines.addEventListener('pointerover', (e) => { const b = e.target.closest('.item'); pointStep(b ? +b.dataset.step : null); });
  lines.addEventListener('pointerleave', () => pointStep(null));
  const atEnd = () => lines.scrollTop + lines.clientHeight > lines.scrollHeight - 30;
  // The step gone back to is marked; what is marked, or with `toEnd` the newest one, comes in sight.
  const markLines = (toEnd, still = false) => {
    let now = null;
    for (const b of lines.querySelectorAll('.item')) if (+b.dataset.step === chosen) { now = b; b.setAttribute('aria-current', 'true'); } else b.removeAttribute('aria-current');
    if (!now) { if (toEnd) lines.scrollTop = lines.scrollHeight; return; }
    if (still) return;
    const top = now.offsetTop - lines.offsetTop;
    if (top < lines.scrollTop + 26 || top > lines.scrollTop + lines.clientHeight - 40) lines.scrollTop = top - lines.clientHeight / 2;
  };
  // Of steps that are hours apart it says nothing how long they took together.
  const LONG = 3600000;
  // What they come to, with the way to the first one worth a look.
  const tally = () => {
    if (!work || !work.steps) return null;
    const first = (text, which) => button('jump', text, null, () => { const r = rows.find(which); if (r) choose(r.id); });
    return el('div', 'sum', el('b', '', counted('did', work.steps, { agent: work.agent })), el('div', 'did',
      work.asked > 0 && first(counted('did_asked', work.asked), (r) => r.asked),
      work.failed > 0 && first(counted('did_failed', work.failed), (r) => r.state === 'failed'),
      work.took > 0 && work.took < LONG && el('span', '', w('did_took', { time: lasts(work.took) }))));
  };
  const drawSteps = () => {
    const old = root.side.querySelector('.sum');
    const now = tally();
    if ((old && old.innerHTML) !== (now && now.innerHTML)) { if (old) old.remove(); if (now) root.side.querySelector('.head').after(now); }
    const none = root.side.querySelector('.empty');
    if (rows.length) { if (none) none.remove(); } else if (!none) lines.before(el('p', 'empty', agent() ? w('no_steps', { agent: agent() }) : w('no_agent')));
  };

  const listBox = () => root.side.querySelector('.list, .raw');
  const drawList = () => {
    const old = listBox();
    const at = old ? old.scrollTop : 0;
    const now = view === 'text' ? text() : elements();
    if (old) old.replaceWith(now); else root.side.append(now);
    now.scrollTop = at;
    paint();
  };
  // The row a step is about, or after it the first one that is new, stands in the middle of the list.
  const bring = () => {
    const box = listBox();
    const first = past && ((past.after && past.fresh.find((ref) => byRef(ref))) || past.mine);
    const row = box && first !== undefined && first !== null && box.querySelector(`[data-ref="${first}"]`);
    if (row) box.scrollTop = row.offsetTop - box.offsetTop - box.clientHeight / 2;
  };
  // The page has frames for all its elements beside their list and their text; beside the steps, for what they are about.
  let framed = null;
  const tellView = () => { if (framed !== view) { framed = view; say('view', { steps: view === 'steps' }); } };
  // Why there is nothing of the page.
  const why = () => [el('b', '', w('why_' + state.why)), el('p', '', state.note || '')];
  const draw = () => {
    tellView();
    drawMissed();
    const typing = document.activeElement && document.activeElement.closest('.find') ? document.activeElement : null;
    const caret = typing ? [typing.selectionStart, typing.selectionEnd] : null;
    const listed = !!(document.activeElement && document.activeElement.matches('.list, .raw'));
    const old = listBox();
    const at = old ? old.scrollTop : 0;
    if (view === 'steps' && (stepped() || (state && !state.why))) {
      const here = lines.parentNode === root.side;
      for (const c of Array.from(root.side.children)) if (c !== lines) c.remove();
      root.side.prepend(head());
      if (!here) root.side.append(lines);
      drawSteps();
      markLines(!here);
      return drawUnder();
    }
    root.side.replaceChildren(head());
    if (!past && (!state || state.why)) {
      root.side.append(el('div', 'none', ...(state ? why() : [])));
      return drawUnder();
    }
    if (!shown()) return drawUnder();
    root.side.append(summary());
    // Nothing is known of them: said above.
    if (past && !(view === 'text' ? past.text.words : past.elements)) return drawUnder();
    if (view === 'elements') root.side.append(find());
    const now = view === 'text' ? text() : elements();
    root.side.append(now);
    now.scrollTop = at;
    if (typing) { const f = root.side.querySelector('.find input'); if (f) { f.focus(); f.setSelectionRange(...caret); } }
    if (listed) now.focus();
    paint();
    drawUnder();
  };

  // ── Under the page: the element pointed at, or how to read the frames ──
  const begins = (text) => { const [first = ''] = text; return first.toLocaleUpperCase(lang()) + text.slice(first.length); };
  const what = (e) => el('div', 'row', sign(signOf(e)), el('span', '', begins(e.heading ? w('kind_under', { kind: kindName(e), heading: e.heading }) : kindName(e))));
  const card = (e) => {
    const c = el('div', `card k-${e.kind}`, el('h2', '', e.name || w('no_name')), el('span', 'num', String(e.ref)), what(e),
      ...states(e).map(([s, says, how]) => el('div', `row ${how}`, sign(s), el('span', '', says))));
    if (e.line) c.append(el('code', '', e.line));
    if (state && state.usable && !past && !(e.at && e.at.length) && e.place !== 'on' && !e.frame) c.append(button('go', w('bring'), null, () => say('bring', { ref: e.ref })));
    return c;
  };
  // A place on the page with nothing of the agent's list in it.
  const nothing = (p) => el('div', 'card k-group', el('h2', '', w('nothing_here')),
    el('div', 'row plain', sign('more'), el('span', '', w(p.picture ? 'nothing_picture' : p.text ? (p.heading ? 'nothing_heading' : 'nothing_text') : p.presses ? 'nothing_press' : 'nothing_at_all'))),
    p.text ? el('code', '', p.text) : null, p.tag ? el('div', 'row plain', sign('group'), el('span', '', w('nothing_tag', { tag: p.tag }))) : null);
  // What can be done with the page beside the steps, where there are none yet.
  const hintPage = () => [el('div', 'tips', el('p', '', w('hint_page')), hintDark())];
  const hintDark = () => {
    const alt = el('p', '');
    // The key stands where the pack put it.
    const [before, after] = w('hint_xray').split('{key}');
    alt.append(before, el('kbd', '', '⌥'), after || '');
    return alt;
  };
  const hint = () => {
    const found = listed();
    const key = el('div', 'key', ...['link', 'button', 'field', 'choice'].map((k) => [k, found.filter((e) => e.kind === k).length]).filter(([, n]) => n)
      .map(([k, n]) => el('span', 'k-' + k, el('i'), w('n_' + k, { n: number(n) }))),
    found.some((e) => !e.told && e.at && e.at.length) && el('span', 'later', el('i'), w('key_late')),
    found.some((e) => e.covered) && el('span', 'cov', el('i'), w('key_covered')),
    found.some((e) => e.sends) && el('span', 'asks', sign('hand'), w('key_asks')));
    return [key, el('div', 'tips', el('p', '', w(keeps() ? 'hint_point' : 'hint_use')), hintDark())];
  };
  // Under the page with the steps: what one can do with them.
  const did = () => (work && work.steps > 0
    ? [el('p', '', w('hint_steps', { agent: work.agent })), ...(work.again ? again() : []), aged()] : []);
  // How long the journal of what was done here is kept, and a way to keep it for good.
  let age = null;
  const left = () => {
    const minutes = Math.floor((age.ends - Date.now()) / 60000);
    if (minutes < 1) return w('age_soon');
    const [d, h, m] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24, minutes % 60];
    const parts = [d && counted('days', d), h && counted('hours', h), !d && m && counted('mins', m)];
    return w('age_ends', { time: parts.filter(Boolean).join(' ') });
  };
  const aged = () => age && (age.ends || age.kept) && el('div', 'age', el('span', '', age.kept ? w('age_kept') : left()),
    button('go', w(age.kept ? 'age_let' : 'age_keep'), null, () => say('keep_journal', { on: !age.kept })),
    button('jump', w('all_journals'), null, () => say('journal_page')));
  setInterval(() => { const said = root.under.querySelector('.age span'); if (said && !age.kept) said.textContent = left(); }, 60000);
  // The steps, to be taken again: as a workflow, a test or a program.
  const MAKES = ['workflow', 'test', 'python', 'typescript'];
  const again = () => {
    const make = (what) => { if (!making) { making = true; made = null; say('make', { what }); drawUnder(); } };
    const row = el('div', 'make', ...MAKES.map((what) => button('go', w('make_' + what), null, () => make(what))));
    row.setAttribute('role', 'group');
    row.setAttribute('aria-label', w('make', { agent: work.agent }));
    const said = made && el('div', 'made', ...madeOf(made).map((text) => el('p', '', text)), made.kept && button('jump', w('name_show'), null, () => say('workflows')));
    if (said) said.setAttribute('role', 'status');
    return said ? [row, said] : [row];
  };
  const madeOf = (v) => {
    if (v.kept) return [w('name_kept', { name: v.kept })];
    if (v.why) return [w('made_' + v.why)];
    return [v.file ? w('made_file', { name: v.file }) : w('made_copied'), ...lacks(v, 'made_left')];
  };
  // What the user should know of it: what is to be filled in, and what it doesn't do.
  const lacks = (v, left) => [v.blank > 0 && left === 'made_left' && counted('made_blank', v.blank), v.left > 0 && counted(left, v.left), v.tabs && w('made_tabs'), v.gap && w('made_gap')].filter(Boolean);
  // Asks for the workflow's name. It stands in the place of all else there, and stays as it is while the agent goes on.
  const nameIt = (v) => {
    const field = el('input');
    field.value = v.name;
    field.maxLength = 64;
    field.spellcheck = false;
    field.setAttribute('aria-label', w('name'));
    const no = el('p', 'no');
    no.setAttribute('role', 'alert');
    const keep = () => { if (field.value.trim()) say('keep', { name: field.value }); };
    field.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) keep(); });
    field.addEventListener('input', () => no.replaceChildren());
    const asks = v.asks.length > 0 && w('name_asks', { list: v.asks.join(', ') });
    naming = el('div', 'card naming', el('h2', '', w('name')), el('div', 'name', field, button('go blue', w('name_save'), null, keep), button('go', w('name_cancel'), null, unname)),
      no, ...[w('name_what'), asks, ...lacks(v, 'made_out')].filter(Boolean).map((text) => el('p', '', text)));
    drawUnder();
    field.focus();
    field.select();
  };
  const unname = () => { naming = null; drawUnder(); };
  // Another page's steps, or none shown: what was made of these is over.
  const forget = () => { made = null; making = false; naming = null; };
  const row = (r) => rows.find((x) => x.id === r);
  const stepCard = (r, kids) => el('div', `card k-${r.kind}`, el('h2', '', r.whole || r.title), r.took !== undefined && el('span', 'num ms', lasts(r.took)), ...kids);
  const fact = (s, says, how) => el('div', `row ${how}`, sign(s), el('span', '', says));
  // The step gone back to: what is worth knowing of it at that moment, the call, and what its answer begins with.
  // Before it, what kind of element it was about stands after what was wrong there.
  const chosenCard = (r) => {
    const facts = past.facts.map((f) => fact(f.sign, f.text, f.how));
    const mine = !past.after && byRef(past.mine);
    if (mine) facts.splice(past.facts.filter((f) => f.how === 'warn').length, 0, what(mine));
    return stepCard(r, [...facts,
      past.note && fact('frame', fill(past.note, { time: past.at ? clock(past.at) : '' }), 'plain'),
      el('code', 'call', el('div', '', past.call), past.head && el('div', '', past.head)), aged()]);
  };
  // While something there is pressed it isn't replaced: the press would be lost.
  let pressing = false;
  root.under.addEventListener('pointerdown', () => { pressing = true; });
  for (const ends of ['pointerup', 'pointercancel']) window.addEventListener(ends, () => { if (pressing) setTimeout(() => { pressing = false; drawUnder(); }); });
  // Under the page while nothing is pointed at.
  const standing = () => {
    const steps = view === 'steps' && stepped() ? [...(state && state.why ? why() : []), ...did()] : [];
    return steps.length ? steps : !state || state.why || !look ? [] : view === 'steps' ? hintPage() : hint();
  };
  const drawUnder = () => {
    if (pressing) return;
    if (naming) { if (root.under.firstChild !== naming) root.under.replaceChildren(naming); return; }
    const had = root.under.contains(document.activeElement) && document.activeElement;
    const active = had && had.textContent;
    const inAge = had && had.closest('.age');
    const e = byRef(pinned) || byRef(hot);
    const on = pointed !== null && pointed !== chosen && row(pointed);
    const at = past && row(past.id);
    root.under.replaceChildren(
      on ? stepCard(on, [fact(on.sign, clock(on.at), '')])
        : e ? card(e)
          : at ? chosenCard(at)
            : place && pinned === null ? nothing(place)
              : el('div', 'hint', ...standing()));
    // The button that had the keyboard keeps it.
    if (had) (inAge ? root.under.querySelector('.age button') : Array.from(root.under.querySelectorAll('button')).find((b) => b.textContent === active))?.focus();
  };

  // ── The strip under the page: what agents did there, step by step ──
  // Its parts stay for good, so that one that is being pressed isn't replaced as an agent goes on.
  const film = {};
  const makeFilm = () => {
    film.earlier = button('icon', w('step_earlier'), 'back', () => walk(-1));
    film.later = button('icon', w('step_later'), 'next', () => walk(1));
    film.reel = el('div', 'reel');
    film.reel.setAttribute('role', 'group');
    film.reel.setAttribute('aria-label', w('steps'));
    film.sides = segment(w('moment'), [[false, w('before')], [true, w('after')]], null, (v) => { choice = v; choose(chosen); });
    film.count = el('em');
    film.back = button('go blue', w('to_live'), null, toLive);
    film.back.append(film.count);
    film.dot = el('i', 'dot');
    film.now = el('div', 'now', film.dot, el('b', '', w('live')));
    root.film.replaceChildren(el('div', 'two', film.earlier, film.later), film.reel, el('div', 'tail', film.sides, film.back, film.now));
    // A wheel that only turns up and down goes along it too.
    film.reel.addEventListener('wheel', (e) => { if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) { e.preventDefault(); film.reel.scrollLeft += e.deltaY; } }, { passive: false });
    film.reel.addEventListener('pointerover', (e) => { const c = e.target.closest('.cel'); pointStep(c ? +c.dataset.step : null); });
    film.reel.addEventListener('pointerleave', () => pointStep(null));
    film.reel.addEventListener('scroll', fades, { passive: true });
    new ResizeObserver(fades).observe(film.reel);
  };
  // Where there is more of it, it fades out.
  const fades = () => {
    const { scrollLeft: at, clientWidth: shows, scrollWidth: all } = film.reel;
    film.reel.classList.toggle('left', at > 2);
    film.reel.classList.toggle('right', at + shows < all - 2);
  };
  const pointStep = (id) => {
    if (id === pointed) return;
    pointed = id;
    for (const b of document.querySelectorAll('.cel, .lines .item')) b.classList.toggle('hot', +b.dataset.step === id);
    drawUnder();
  };
  const cel = (r) => {
    const c = button(`cel k-${r.kind}${r.state === 'waits' || r.state === 'going' ? ' wait' : ''}`, r.title, r.sign, () => choose(r.id));
    if (r.whole) c.title = r.whole;
    if (r.flag) c.append(el('u'));
    c.dataset.step = r.id;
    return c;
  };
  // The steps from the one at `from` on are these now. Those before it are left as they are.
  const setRows = (from, more) => {
    const toEnd = film.reel.scrollLeft + film.reel.clientWidth > film.reel.scrollWidth - 30;
    rows = rows.slice(0, from).concat(more);
    setLines(from, more);
    for (const c of Array.from(film.reel.querySelectorAll('.cel')).slice(from)) {
      const page = c.closest('.on');
      c.remove();
      if (!page.querySelector('.cel')) page.remove();
    }
    for (const r of more) {
      let page = film.reel.lastElementChild;
      if (!page || page.dataset.on !== r.on) {
        page = el('div', 'on', el('p', '', r.on), el('span'));
        page.dataset.on = r.on;
        film.reel.append(page);
      }
      page.lastChild.append(cel(r));
    }
    fades();
    return toEnd;
  };
  const drawFilm = (toEnd) => {
    // (Gone back to a step it stays, whatever stands beside the page: it says so, and leads out again.)
    const on = rows.length > 0 && (view === 'steps' || chosen !== null);
    root.film.hidden = !on;
    root.foot.classList.toggle('steps', on);
    if (!on) return;
    const back = chosen !== null;
    const at = rows.findIndex((r) => r.id === chosen);
    root.film.classList.toggle('past', back);
    film.earlier.disabled = back && at <= 0;
    film.later.disabled = !back;
    film.sides.hidden = film.back.hidden = !back;
    film.now.hidden = back;
    film.dot.classList.toggle('on', rows.some((r) => r.state === 'going' || r.state === 'waits'));
    // Until the browser told of it: as it was asked for.
    const is = past && past.id === chosen ? past : { after: wanted, sides: [true, true] };
    Array.from(film.sides.children).forEach((b, i) => { b.setAttribute('aria-pressed', String(i === Number(is.after))); b.disabled = !is.sides[i]; });
    const came = rows.filter((r) => r.id > seen).length;
    film.count.hidden = !came;
    film.count.textContent = came ? w('n_new', { n: number(came) }) : '';
    const typed = document.activeElement && document.activeElement.matches('.cel');
    const reel = film.reel;
    const cells = Array.from(reel.querySelectorAll('.cel'));
    let now = null;
    for (const c of cells) {
      if (+c.dataset.step === chosen) { now = c; c.setAttribute('aria-current', 'true'); } else c.removeAttribute('aria-current');
      c.tabIndex = -1;
    }
    (now || cells[cells.length - 1]).tabIndex = 0;
    if (typed && now) now.focus({ preventScroll: true });
    if (!now) { if (toEnd) reel.scrollLeft = reel.scrollWidth; return; }
    const left = now.offsetLeft - reel.offsetLeft;
    if (left < reel.scrollLeft + 20 || left > reel.scrollLeft + reel.clientWidth - 50) reel.scrollLeft = left - reel.clientWidth / 2;
  };
  const newest = () => (rows.length ? rows[rows.length - 1].id : 0);
  const letGo = () => { hot = null; place = null; if (pinned !== null) { pinned = null; say('pin', { ref: null }); } };
  // To a step.
  const choose = (id) => {
    if (chosen === null) seen = newest();
    const r = row(id);
    // What came of it; of one that didn't work, or wasn't let, the page it stood before: there is to be seen why. Once
    // the user chose a side it is that one, until they are back at the page as it is.
    const after = choice !== null ? choice : !!r && r.state === 'done';
    [chosen, wanted] = [id, after];
    forget();
    letGo();
    say('step', { id, after });
    drawFilm();
    markLines();
    paint();
    drawUnder();
  };
  const toLive = () => { if (chosen !== null) { leave(); say('live'); } };
  // Back to where it was chosen: among the steps.
  const leave = () => { chosen = null; past = null; choice = null; view = 'steps'; letGo(); draw(); drawFilm(true); };
  const walk = (by) => {
    if (root.film.hidden) return;
    if (chosen === null) { if (by < 0) choose(newest()); return; }
    const at = rows.findIndex((r) => r.id === chosen) + by;
    if (at >= rows.length) toLive(); else if (at >= 0) choose(rows[at].id);
  };

  // Over that, for a while after a press the page didn't get: why, and the button that gives it the next ones. It goes
  // at once when nothing keeps them any more.
  const MISSED_STAYS = 6000;
  let missedEnds = 0;
  const missedWaits = () => {
    clearTimeout(missedEnds);
    missedEnds = setTimeout(() => { missed = null; drawMissed(); }, MISSED_STAYS);
  };
  const drawMissed = () => {
    const why = !missed || !state || state.why || !keeps() ? null : state.usable ? 'picking' : 'agent';
    root.missed.classList.toggle('on', !!why);
    if (!why) { missed = null; clearTimeout(missedEnds); return; }
    const theirs = why === 'agent';
    const says = theirs ? w('missed_agent', { agent: agent() }) : w('missed_picking');
    const go = theirs ? missed.free && button('go', w('take_over'), null, () => say('take_over')) : button('go', w('use_page'), null, () => setPicking(false));
    const row = el('div', `missed${theirs ? ' theirs' : ''}`, sign(theirs ? 'spark' : 'pick'), el('span', '', says), go);
    // Said again, it stays as it is: a button being pressed isn't replaced.
    if (!root.missed.firstChild || root.missed.firstChild.firstChild.outerHTML !== row.outerHTML) root.missed.replaceChildren(el('div', '', row));
  };
  root.missed.addEventListener('pointerenter', () => clearTimeout(missedEnds));
  root.missed.addEventListener('pointerleave', missedWaits);

  // Which rows are lit: the one pointed at, the one kept.
  const paint = (from) => {
    const box = listBox();
    if (!box) return;
    for (const r of box.querySelectorAll('.hot, .pin')) r.classList.remove('hot', 'pin');
    const at = (ref) => (ref === null ? null : box.querySelector(`[data-ref="${ref}"]`));
    const [h, p] = [at(hot), at(pinned)];
    if (p) p.classList.add('pin');
    if (h) h.classList.add('hot');
    if (box.matches('.list')) box.setAttribute('aria-activedescendant', (h || p || {}).id || '');
    const row = h || p;
    if (!row || from === 'panel') return;
    const top = row.offsetTop - box.offsetTop;
    if (top < box.scrollTop + 26 || top > box.scrollTop + box.clientHeight - 40) box.scrollTop = top - box.clientHeight / 2;
  };
  const point = (ref, from) => {
    if (ref === hot) return;
    hot = ref;
    paint(from);
    drawUnder();
    if (from) say('hover', { ref });
  };
  const keep = (ref) => { pinned = ref; paint('panel'); drawUnder(); say('pin', { ref }); };

  root.side.addEventListener('pointermove', (e) => {
    const row = e.target.closest('.list [data-ref], .raw [data-ref]');
    point(row ? +row.dataset.ref : null, 'panel');
  });
  root.side.addEventListener('pointerleave', () => point(null, 'panel'));
  root.side.addEventListener('click', (e) => {
    const row = e.target.closest('.list [data-ref]');
    if (row) keep(pinned === +row.dataset.ref ? null : +row.dataset.ref);
  });
  const step = (by) => {
    const rows = Array.from(root.side.querySelectorAll('.list [data-ref]'));
    if (!rows.length) return;
    const now = rows.findIndex((r) => +r.dataset.ref === (hot === null ? pinned : hot));
    const row = rows[Math.max(0, Math.min(rows.length - 1, now + by))];
    point(+row.dataset.ref, 'keys');
  };
  document.addEventListener('keydown', (e) => {
    // From a step back to the page as it is, and from there out.
    if (e.key === 'Escape') { if (naming) unname(); else if (chosen !== null) toLive(); else say('close'); return; }
    if (e.target.closest('input')) return;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { e.preventDefault(); walk(e.key === 'ArrowRight' ? 1 : -1); }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); (view === 'steps' ? walk : step)(e.key === 'ArrowDown' ? 1 : -1); }
    if (e.key === 'Enter' && e.target.matches('.list') && hot !== null) { e.preventDefault(); keep(pinned === hot ? null : hot); }
  });

  // ── What the browser tells ──
  window.pwInspector = {
    // The pack's words, once.
    words: (v) => { words = v.words; document.documentElement.lang = v.lang; makeFilm(); draw(); },
    // Where the page is laid (`hole`: width and height) and how wide the list is.
    layout: ({ hole, side }) => {
      const s = document.documentElement.style;
      s.setProperty('--left', hole[0] + 'px');
      s.setProperty('--hole', hole[1] + 'px');
      s.setProperty('--side', side + 'px');
    },
    // Another tab, or another reason there is nothing: what was shown goes. (The steps are told on their own.)
    state: (v) => {
      state = v;
      if (!v.same) { forget(); age = null; look = null; touched = null; parts = 1; if (!past) { hot = null; pinned = null; place = null; } }
      if (v.picking !== undefined) picking = v.picking;
      draw();
    },
    // What an agent is given now.
    show: (v) => {
      look = v.look;
      touched = v.touched || null;
      if (past) return;
      if (pinned !== null && !byRef(pinned)) { pinned = null; say('pin', { ref: null }); }
      if (view === 'steps') { drawMissed(); drawUnder(); } else draw();
    },
    // What agents did here: the steps from the one at `from` on. Come to a page (`fresh`), they show where there are any,
    // or an agent is at work, unless the user looked at something else last. On a page looked at nothing is swapped.
    steps: (v) => {
      const shows = root.film.hidden;
      const low = atEnd();
      work = v.work;
      const toEnd = setRows(v.from, v.rows);
      if (v.fresh) view = v.open && stepped() ? 'steps' : list;
      if (v.fresh) draw(); else { if (view === 'steps') drawSteps(); drawUnder(); }
      drawFilm(toEnd || shows);
      // (Where the user is in the list, they stay.)
      markLines(low, true);
    },
    // How long the journal of them is kept.
    age: (v) => { age = v; drawUnder(); },
    // What was made of the steps.
    made: (v) => { if (making) { making = false; made = Object.keys(v).length ? v : null; drawUnder(); } },
    name: (v) => { if (making) { making = false; nameIt(v); } },
    kept: (v) => {
      if (!naming) return;
      if (v.why) naming.querySelector('.no').textContent = w('name_' + v.why, { agent: work.agent }); else { naming = null; made = v; drawUnder(); }
    },
    // The step gone back to, as it is known now; nothing: the page as it is.
    past: (v) => {
      if (!v) { if (chosen !== null || past) leave(); return; }
      if (chosen !== null && v.id !== chosen) return;
      const other = !past || past.id !== v.id || past.after !== v.after;
      if (chosen === null) [chosen, wanted, seen] = [v.id, v.after, newest()];
      past = v;
      if (pinned !== null && !byRef(pinned)) { pinned = null; say('pin', { ref: null }); }
      draw();
      if (other) bring();
      drawFilm();
    },
    point: (ref) => { place = null; point(ref); },
    pin: (ref) => { pinned = ref; place = null; paint(); drawUnder(); },
    nothing: (p) => { pinned = null; place = p; paint('panel'); drawUnder(); },
    missed: (v) => { missed = v; missedWaits(); drawMissed(); },
    // For the browser's tests: what is on it. (Of the step chosen it knows nothing until the browser told of it.)
    told: () => {
      const is = past && past.id === chosen ? past : { after: null, sides: null };
      return JSON.stringify({
        view, state, hot, pinned, place,
        steps: view === 'steps' ? Array.from(lines.querySelectorAll('.item'), (b) => b.querySelector('span').textContent) : null,
        rows: Array.from(root.side.querySelectorAll('.list [data-ref]'), (r) => +r.dataset.ref),
        text: past ? past.text.words : look && look.text,
        side: root.side.innerText, under: root.under.innerText, missed: missed && root.missed.textContent,
        strip: root.film.hidden ? null : { steps: rows.map((r) => r.title), chosen, after: is.after, sides: is.sides, tail: root.film.lastChild.innerText },
      });
    },
    press: (what) => {
      const all = document.querySelectorAll('#side button, #film button, #under button, #missed.on button');
      // (By its own words where it counts something after them.)
      const b = Array.from(all).find((x) => [x.textContent, x.title, x.firstChild && x.firstChild.textContent].includes(what) && x.offsetParent && !x.disabled);
      if (b) b.click();
      return !!b;
    },
    search: (v) => { query = v; drawList(); },
  };
  say('ready');
})();
