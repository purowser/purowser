// The Agent Inspector's panel. The browser tells it what an agent is given of the page (`window.pwInspector`, called
// from Rust); it writes that down and says what the user points at. Everything it shows of a page is set as text:
// nothing a site wrote is ever markup here.
'use strict';
(() => {
  const root = { side: document.getElementById('side'), under: document.getElementById('under'), missed: document.getElementById('missed') };
  let words = {};
  // What is shown: `state` (whose tab it is, or why there is nothing), `look` (the elements and the text), `given`
  // (the answers an agent got, and which one is shown).
  let state = null;
  let look = null;
  let given = { list: [], at: null, live: true };
  let touched = null;
  let hot = null;
  let pinned = null;
  let place = null;
  let tab = 'elements';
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
    checked: 'M3.5 8.5l3 3 6-7',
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
    p.setAttribute('d', SIGNS[name]);
    s.append(p);
    return s;
  };
  const signOf = (e) => (e.role === 'combobox' || e.role === 'listbox' ? 'menu' : e.kind);

  // ── What it says about an element ──
  const listed = () => (look ? look.elements.filter((e) => e.kind !== 'group') : []);
  const byRef = (ref) => (look && ref !== null ? look.elements.find((e) => e.ref === ref) : undefined);
  const agent = () => (state && state.agent) || '';
  // Whether a click on the page keeps an element here. Else the page is the user's to use, and has their clicks.
  const keeps = () => picking || !(state && state.usable);
  const live = () => given.live;
  const kindName = (e) => {
    const name = { combobox: w('popup'), listbox: w('popup'), searchbox: w('search_field'), textbox: w('text_field'), radio: w('radio'), checkbox: w('checkbox'), tab: w('tab'), frame: w('frame'), alert: w('message'), status: w('message'), log: w('message') }[e.role] || w(e.kind);
    return e.checked ? fill(w('with_state'), { kind: name, state: w('checked') }) : name;
  };
  const isTouched = (e) => !!touched && touched.ref === e.ref;
  // [sign, words, how it looks]
  const states = (e) => {
    const out = [];
    if (e.covered) out.push(['covered', w('covered'), 'warn']);
    if (e.off) out.push(['off', w('off'), 'warn']);
    if (e.sends && !e.off) out.push(['hand', fill(w({ asks: 'asks', goes: 'goes', refused: 'refused' }[look.sends] || 'asks'), { why: w('why_' + e.sends) }), look.sends === 'goes' ? 'plain' : 'warn']);
    if (!e.told) out.push(['more', w('late'), 'plain']);
    if (isTouched(e)) out.push(['spark', w('touched', { agent: touched.agent }), 'mine']);
    if (e.frame) out.push(['frame', w('in_frame', { site: e.frame }), 'plain']);
    if (live() ? e.place !== 'on' : !(e.at && e.at.length)) out.push(['where', live() ? w(e.place === 'above' ? 'above' : 'below') : w('gone'), 'plain']);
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

  // The page's words, as an answer to a reading, name no elements: there is only the text to show.
  const answer = () => (live() ? null : given.list.find((g) => g.id === given.at));
  const isReading = () => { const a = answer(); return !!a && a.kind === 'reading'; };
  const way = () => (isReading() ? 'text' : tab);

  const head = () => {
    const ways = segment(w('ways'), [['elements', w('elements')], ['text', w('text')]], way(), (v) => { tab = v; draw(); });
    ways.firstChild.disabled = isReading();
    const pick = button('icon', w('pick'), 'pick', () => setPicking(!picking));
    pick.setAttribute('aria-pressed', String(picking));
    // A page an agent works on isn't the user's to press until they take it over: a click there always keeps.
    pick.hidden = !state || !state.usable;
    return el('div', 'head', el('h1', '', w('title')), ways, pick, button('icon', w('close'), 'close', () => say('close')));
  };

  const setPicking = (on) => { picking = on; say('pick', { on }); draw(); };

  const clock = (at) => new Date(at).toLocaleTimeString(lang(), { hour: 'numeric', minute: '2-digit', second: '2-digit' });
  const source = () => {
    if (!given.list.length) return null;
    const at = given.list.findIndex((g) => g.id === given.at);
    const go = (by) => () => say('answer', { id: given.list[at + by].id });
    const back = button('icon', w('answer_before'), 'back', go(-1));
    const next = button('icon', w('answer_after'), 'next', go(1));
    back.disabled = at <= 0;
    next.disabled = at < 0 || at >= given.list.length - 1;
    return el('div', 'source',
      segment(w('source'), [['live', w('live')], ['last', w('last_answer')]], live() ? 'live' : 'last', (v) => say('mode', { live: v === 'live' })),
      !live() && el('div', 'steps', back, el('span', '', w('answer_of', { n: number(at + 1), all: number(given.list.length) })), next));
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
    const all = listed();
    const told = all.filter((e) => e.told).length;
    const covered = all.filter((e) => e.covered && e.told).length;
    const row = answer();
    let first;
    let when = null;
    if (live()) {
      const some = told < all.length;
      first = agent() ? counted(some ? 'agent_some' : 'agent_sees', told, { agent: agent(), all: number(all.length) })
        : counted(some ? 'would_see_some' : 'would_see', told, { all: number(all.length) });
    } else {
      const kind = row ? row.kind : 'view';
      first = kind === 'reading' ? w('given_reading') : typeof kind === 'object' ? counted('given_found', told, { words: kind.found })
        : counted({ changes: 'given_changes', appeared: 'given_appeared' }[kind] || 'given_view', told);
      when = el('div', 'when', w('given_when', { agent: row ? row.agent : agent(), time: row ? clock(row.at) : '' }));
    }
    if (covered) first = w('with_covered', { first, n: number(covered) });
    const rule = look.policy && w({ ask: 'policy_ask', 'read-only': 'policy_read_only' }[look.policy]);
    return el('div', 'sum', when, el('b', '', first), el('div', '', sizeOf(look.text)), look.cut && el('div', '', w('given_cut')), rule && el('div', '', rule));
  };

  const matches = (e) => {
    const q = query.trim().toLocaleLowerCase(lang());
    return !q || `${e.name} ${kindName(e)} ${e.ref} ${e.heading || ''}`.toLocaleLowerCase(lang()).includes(q);
  };
  const item = (e) => {
    const name = el('span', e.name ? '' : 'no', e.name || w('no_name'));
    const row = el('div', `item k-${e.kind}${e.told ? '' : ' late'}`, sign(signOf(e)), name,
      ...states(e).filter((s) => s[2] === 'warn' || s[0] === 'spark').map((s) => sign(s[0], s[0] === 'spark' ? 'flag mine' : 'flag')),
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
    const kinds = new Map(look.elements.map((e) => [e.ref, e.kind]));
    const box = el('div', 'raw', ...look.text.split('\n').map((line) => {
      const m = /^\s*\[(\d+)\]/.exec(line);
      const row = el('div', m ? `k-${kinds.get(+m[1]) || 'group'}` : '', line);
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

  const listBox = () => root.side.querySelector('.list, .raw');
  const drawList = () => {
    const old = listBox();
    const at = old ? old.scrollTop : 0;
    const now = way() === 'text' ? text() : elements();
    if (old) old.replaceWith(now); else root.side.append(now);
    now.scrollTop = at;
    paint();
  };
  const draw = () => {
    drawMissed();
    const typing = document.activeElement && document.activeElement.closest('.find') ? document.activeElement : null;
    const caret = typing ? [typing.selectionStart, typing.selectionEnd] : null;
    const listed = !!(document.activeElement && document.activeElement.matches('.list, .raw'));
    const old = listBox();
    const at = old ? old.scrollTop : 0;
    root.side.replaceChildren(head());
    if (!state || state.why) {
      root.side.append(el('div', 'none', el('b', '', state ? w('why_' + state.why) : ''), el('p', '', state ? state.note || w(`why_${state.why}_more`) : '')));
      return drawUnder();
    }
    const from = source();
    if (from) root.side.append(from);
    if (!look) return drawUnder();
    root.side.append(summary());
    if (way() === 'elements') root.side.append(find());
    const now = way() === 'text' ? text() : elements();
    root.side.append(now);
    now.scrollTop = at;
    if (typing) { const f = root.side.querySelector('.find input'); if (f) { f.focus(); f.setSelectionRange(...caret); } }
    if (listed) now.focus();
    paint();
    drawUnder();
  };

  // ── Under the page: the element pointed at, or how to read the frames ──
  const card = (e) => {
    const c = el('div', `card k-${e.kind}`, el('h2', '', e.name || w('no_name')), el('span', 'num', String(e.ref)),
      el('div', 'row', sign(signOf(e)), el('span', '', e.heading ? w('kind_under', { kind: kindName(e), heading: e.heading }) : kindName(e))),
      ...states(e).map(([s, says, how]) => el('div', `row ${how}`, sign(s), el('span', '', says))));
    if (e.line) c.append(el('code', '', e.line));
    if (state && state.usable && live() && !(e.at && e.at.length) && e.place !== 'on' && !e.frame) c.append(button('go', w('bring'), null, () => say('bring', { ref: e.ref })));
    return c;
  };
  // A place on the page with nothing of the agent's list in it.
  const nothing = (p) => el('div', 'card k-group', el('h2', '', w('nothing_here')),
    el('div', 'row plain', sign('more'), el('span', '', w(p.picture ? 'nothing_picture' : p.text ? (p.heading ? 'nothing_heading' : 'nothing_text') : p.presses ? 'nothing_press' : 'nothing_at_all'))),
    p.text ? el('code', '', p.text) : null, p.tag ? el('div', 'row plain', sign('group'), el('span', '', w('nothing_tag', { tag: p.tag }))) : null);
  const hint = () => {
    if (!look) return '';
    const all = listed();
    const key = el('div', 'key', ...['link', 'button', 'field', 'choice'].map((k) => [k, all.filter((e) => e.kind === k).length]).filter(([, n]) => n)
      .map(([k, n]) => el('span', 'k-' + k, el('i'), w('n_' + k, { n: number(n) }))),
    all.some((e) => !e.told && e.at && e.at.length) && el('span', 'later', el('i'), w('key_late')),
    all.some((e) => e.covered) && el('span', 'cov', el('i'), w('key_covered')),
    all.some((e) => e.sends) && el('span', 'asks', sign('hand'), w('key_asks')));
    const alt = el('p', '');
    // The key stands where the pack put it.
    const [before, after] = w('hint_xray').split('{key}');
    alt.append(before, el('kbd', '', '⌥'), after || '');
    return el('div', 'hint', key, el('p', '', w(keeps() ? 'hint_point' : 'hint_use')), alt);
  };
  const drawUnder = () => {
    const e = byRef(pinned) || byRef(hot);
    root.under.replaceChildren(!state || state.why || !look ? '' : e ? card(e) : place && pinned === null ? nothing(place) : hint());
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
    if (e.key === 'Escape') { say('close'); return; }
    if (e.target.closest('input')) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); step(e.key === 'ArrowDown' ? 1 : -1); }
    if (e.key === 'Enter' && e.target.matches('.list') && hot !== null) { e.preventDefault(); keep(pinned === hot ? null : hot); }
  });

  // ── What the browser tells ──
  window.pwInspector = {
    // The pack's words, once.
    words: (v) => { words = v.words; document.documentElement.lang = v.lang; draw(); },
    // Where the page is laid (`hole`: width and height) and how wide the list is.
    layout: ({ hole, side }) => {
      const s = document.documentElement.style;
      s.setProperty('--left', hole[0] + 'px');
      s.setProperty('--hole', hole[1] + 'px');
      s.setProperty('--side', side + 'px');
    },
    // Another tab, or another reason there is nothing: what was shown goes.
    state: (v) => {
      state = v;
      if (!v.same) { look = null; given = { list: [], at: null, live: true }; touched = null; hot = null; pinned = null; place = null; parts = 1; }
      if (v.picking !== undefined) picking = v.picking;
      draw();
    },
    // What an agent is given now, or was: `given` says which.
    show: (v) => {
      look = v.look;
      given = v.given;
      touched = v.touched || null;
      if (pinned !== null && !byRef(pinned)) { pinned = null; say('pin', { ref: null }); }
      draw();
    },
    point: (ref) => { place = null; point(ref); },
    pin: (ref) => { pinned = ref; place = null; paint(); drawUnder(); },
    nothing: (p) => { pinned = null; place = p; paint('panel'); drawUnder(); },
    missed: (v) => { missed = v; missedWaits(); drawMissed(); },
    // For the browser's tests: what is on it.
    told: () => JSON.stringify({ tab: way(), state, hot, pinned, place, live: given.live, at: given.at, answers: given.list.length, rows: Array.from(root.side.querySelectorAll('.list [data-ref]'), (r) => +r.dataset.ref), text: look && look.text, side: root.side.innerText, under: root.under.innerText, missed: missed && root.missed.textContent }),
    press: (what) => { const b = Array.from(document.querySelectorAll('#side button, #under button, #missed.on button')).find((x) => x.textContent === what || x.title === what); if (b) b.click(); return !!b; },
    search: (v) => { query = v; drawList(); },
  };
  say('ready');
})();
