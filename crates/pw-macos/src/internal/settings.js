// purowser://settings: the browser's settings in groups. Each control shows the browser's state and asks for the
// value it wants; the page then draws what the browser says. A change that widens what agents may do (sharing
// saved passwords, an approval set to Allow) is confirmed by the browser itself, on the window: until then the page
// keeps showing the setting as it is.
'use strict';
// (After shell.js: $, S, api, el, loadStrings.)

let state = null;

async function load() {
  try {
    state = await api('/api/state', {});
  } catch (e) {
    return;
  }
  render();
}

async function set(setting, value, extra) {
  // Drawn as it is until the browser says otherwise (a widening change waits for its sheet).
  render();
  try {
    await api('/api/set', Object.assign({ setting, value }, extra || {}));
  } catch (e) {
    return;
  }
  load();
}

function section(title, rows) {
  const s = el('section', 'group');
  s.appendChild(el('h2', 'group-title', title));
  const card = el('div', 'card');
  for (const r of rows) if (r) card.appendChild(r);
  s.appendChild(card);
  return s;
}

// A row: what it is on the left (and a hint under it), the control on the right.
function row(label, control, hint, cls) {
  const r = el('div', 'set-row' + (cls ? ' ' + cls : ''));
  const text = el('div', 'set-text');
  const l = el('div', 'set-label', label);
  text.appendChild(l);
  if (hint) text.appendChild(el('div', 'set-hint', hint));
  r.appendChild(text);
  if (control) {
    const c = el('div', 'set-control');
    c.appendChild(control);
    r.appendChild(c);
  }
  return r;
}

let ids = 0;
function toggle(label, key, on, hint, disabled) {
  const input = el('input', 'switch');
  input.type = 'checkbox';
  input.setAttribute('role', 'switch');
  input.checked = !!on;
  input.disabled = !!disabled;
  input.id = 'sw' + (++ids);
  input.dataset.key = key;
  input.addEventListener('change', () => set(key, input.checked));
  const r = row(label, input, hint);
  const l = r.querySelector('.set-label');
  const lab = el('label', '', label);
  lab.htmlFor = input.id;
  l.replaceChildren(lab);
  return r;
}

function segmented(key, value, options, disabled) {
  const g = el('div', 'segmented');
  g.setAttribute('role', 'radiogroup');
  for (const [v, label] of options) {
    const b = el('button', 'seg', label);
    b.type = 'button';
    b.disabled = !!disabled;
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-checked', String(v === value));
    b.dataset.value = v;
    b.dataset.key = key + ':' + v;
    b.addEventListener('click', () => { if (v !== value) set(key, v); });
    g.appendChild(b);
  }
  return g;
}

function select(options, value, onChange, label) {
  const s = el('select', 'menu');
  for (const [v, text] of options) {
    const o = el('option', '', text);
    o.value = v;
    o.selected = v === value;
    s.appendChild(o);
  }
  if (label) s.setAttribute('aria-label', label);
  s.addEventListener('change', () => onChange(s.value));
  return s;
}

// A row of colour swatches: the first is the system's (or none), then the browser's, then one of the user's own
// (the system's colour picker; its middle shows the colour while it is in force).
function swatches(key, current, firstValue, firstLabel, firstCss) {
  // The tint's are drawn as small windows (a frame of that color round a page), the accent's as dots.
  const box = el('div', 'swatches' + (key === 'tint' ? ' frames' : ''));
  box.setAttribute('role', 'radiogroup');
  box.setAttribute('aria-label', key === 'accent' ? S.accent : S.tint);
  const chosen = current || firstValue;
  const add = (value, label, cssColor, extraCls) => {
    const b = el('button', 'swatch' + (extraCls ? ' ' + extraCls : ''));
    b.type = 'button';
    b.title = label;
    b.setAttribute('aria-label', label);
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-checked', String(value === chosen));
    // Its own key: the accent's and the tint's swatches have the same names.
    b.dataset.key = key + ':' + value;
    if (cssColor) b.style.setProperty('--c', cssColor);
    b.addEventListener('click', () => { if (value !== chosen) set(key, value); });
    box.appendChild(b);
  };
  add(firstValue, firstLabel, firstCss, firstValue === 'none' ? 'none' : 'system');
  for (const sw of state.swatches) add(sw.value, sw.label, sw.css);
  // The user's own colour.
  const own = current && current.startsWith('#') ? current : null;
  const wrap = el('label', 'swatch own');
  wrap.title = S.swatch_custom;
  wrap.setAttribute('aria-checked', String(!!own));
  if (own) wrap.style.setProperty('--c', own);
  const picker = el('input');
  picker.type = 'color';
  picker.value = own || '#3478f6';
  picker.setAttribute('aria-label', S.swatch_custom);
  picker.dataset.key = key + ':own';
  picker.addEventListener('change', () => set(key, picker.value));
  wrap.appendChild(picker);
  box.appendChild(wrap);
  const name = el('div', 'swatch-name', own ? S.swatch_custom : (
    chosen === firstValue ? firstLabel : (state.swatches.find((s) => s.value === chosen) || {}).label || ''));
  const col = el('div', 'swatch-col');
  col.appendChild(box);
  col.appendChild(name);
  return col;
}

// Add Language…: a small window that asks which one, and has what the user copies for an agent and the folder the
// language goes into.
let languagesFolder = '';
let nameAsked = 0;

async function addLanguage() {
  let answer;
  try {
    answer = await api('/api/language_add', {});
  } catch (e) {
    return;
  }
  languagesFolder = answer.folder || '';
  for (const id of ['add-which', 'add-name', 'add-copy']) $(id).hidden = !!answer.failed;
  $('add-folder').parentElement.hidden = !languagesFolder;
  $('add-name').value = '';
  nameAsked++;
  named({});
  if (answer.failed) $('add-how').textContent = S.language_add_failed.replace('{why}', () => answer.failed);
  $('add-how').style.minHeight = '';
  if (!$('add').open) $('add').showModal();
  // (A shorter text in its place doesn't move the button under the pointer.)
  $('add-how').style.minHeight = $('add-how').offsetHeight + 'px';
}

// What the browser says about the name in the field: the file it would be, or why it can't be one.
function named(answer) {
  const no = answer.built_in ? S.language_add_built_in.replace('{language}', () => answer.built_in)
    : answer.letters ? S.language_add_letters : '';
  $('add-how').textContent = no || S.language_add_how;
  $('add-how').classList.toggle('no', !!no);
  $('add-name').setAttribute('aria-invalid', String(!!no));
  $('add-copy').disabled = !answer.file;
  $('add-folder').textContent = languagesFolder + (answer.file ? '/' + answer.file : '');
}

async function checkName(e) {
  // (A letter that is still being composed isn't one yet.)
  if (e.isComposing) return;
  const n = ++nameAsked;
  const answer = await api('/api/language_name', { name: $('add-name').value }).catch(() => ({}));
  if (n === nameAsked) named(answer);
}

function readyToAdd() {
  $('add-title').textContent = S.language_add_title;
  $('add-which').textContent = S.language_add_which;
  $('add-copy').textContent = S.language_add_copy;
  $('add-show').textContent = S.show_in_finder;
  $('add-done').textContent = S.language_add_done;
  $('add-name').addEventListener('input', checkName);
  $('add-name').addEventListener('compositionend', checkName);
  $('add-name').addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.isComposing) $('add-copy').click();
  });
  let copied = 0;
  $('add-copy').addEventListener('click', async () => {
    const answer = await api('/api/language_copy', { name: $('add-name').value }).catch(() => ({}));
    if (!answer.copied) return;
    $('add-copy').textContent = S.copied;
    clearTimeout(copied);
    copied = setTimeout(() => { $('add-copy').textContent = S.language_add_copy; }, 1600);
  });
  $('add-show').addEventListener('click', () => api('/api/language_folder', {}).catch(() => {}));
  $('add-done').addEventListener('click', () => $('add').close());
  // A click beside it closes it, as Escape does.
  $('add').addEventListener('click', (e) => { if (e.target === $('add')) $('add').close(); });
}

function languages(st) {
  // (No language's code.)
  const ADD = '+';
  const known = [['system', st.language_system]].concat(st.languages.map((x) => [x.code, x.name]));
  // (A language the user added is the system's again once its file is gone.)
  const now = known.some(([code]) => code === st.language) ? st.language : 'system';
  const list = select(known, now, (v) => {
    if (v !== ADD) return set('language', v);
    // It is no language: the list stays on the one it was on.
    list.value = now;
    addLanguage();
  }, S.ui_language);
  list.dataset.key = 'language';
  const add = el('option', '', S.language_add);
  add.value = ADD;
  list.append(el('hr'), add);
  const hints = st.language_waits ? [] : [S.language_hint];
  if (st.language_missing) {
    // (What its file is named by: written so, it is the same file again.)
    hints.push(S.language_missing.replace('{n}', () => st.language_missing)
      .replace('{name}', () => st.language_in_force.replaceAll('_', ' ')));
  }
  if (st.languages_refused.length) {
    hints.push(S.language_refused.replace('{files}', () => st.languages_refused.join(', ')));
  }
  const wish = el('a', 'plain link', S.language_wish_open);
  wish.href = st.language_issue;
  wish.target = '_blank';
  wish.rel = 'noopener';
  const choice = row(S.ui_language, list, hints.join(' '));
  if (st.language_waits) {
    // (In the language chosen, not the page's.)
    const waits = el('div', 'set-waits', st.language_waits.text);
    if (st.language_waits.lang) waits.lang = st.language_waits.lang;
    waits.setAttribute('role', 'status');
    choice.querySelector('.set-label').after(waits);
  }
  return section(S.language, [choice, row(S.language_wish, wish)]);
}

function render() {
  if (!state) return;
  const st = state;
  const main = $('sections');
  // The keyboard stays on the control it was on (each has a key of its own: a name can be on two).
  const focused = document.activeElement;
  const focusKey = focused && (focused.dataset.key || focused.dataset.value || focused.getAttribute('aria-label'));
  main.replaceChildren();

  main.appendChild(section(S.appearance, [
    row(S.mode, segmented('appearance', st.appearance, [
      ['system', S.appearance_system], ['light', S.appearance_light], ['dark', S.appearance_dark]])),
    row(S.accent, swatches('accent', st.accent, 'system', S.swatch_system, st.system_accent), S.accent_hint, 'tall'),
    row(S.tint, swatches('tint', st.tint, 'none', S.swatch_none, null), S.tint_hint, 'tall'),
    toggle(S.translucent, 'translucent', st.translucent),
  ]));

  main.appendChild(section(S.tabs, [
    row(S.tabs_where, segmented('tabs', st.tabs, [['top', S.tabs_top], ['left', S.tabs_left], ['right', S.tabs_right]])),
    // The bars' height is for the tabs on top: beside a column the toolbar is in the title band, as tall as it is.
    row(S.bars, segmented('bars', st.bars, [['compact', S.bars_compact], ['roomy', S.bars_roomy]], st.tabs !== 'top'),
      S.bars_hint),
    toggle(S.tabs_collapse, 'collapsed', st.collapsed, null, st.tabs === 'top'),
  ]));

  main.appendChild(languages(st));

  main.appendChild(section(S.typing, [
    toggle(S.typing_changes, 'typing_changes', st.typing_changes, S.typing_changes_hint),
  ]));

  const open = el('button', 'plain', S.passwords_open);
  open.type = 'button';
  open.addEventListener('click', () => api('/api/passwords', {}).catch(() => {}));
  main.appendChild(section(S.passwords, [
    row(S.saved, open),
    toggle(S.share_passwords, 'share_passwords', st.share_passwords, S.share_passwords_hint),
    toggle(S.private_passwords, 'private_passwords', st.private_passwords),
  ]));

  // Another browser's bookmarks and history: one row per profile found, with what its import did.
  const imports = (st.imports || []).map((src) => {
    const b = el('button', 'plain', S.import_button);
    b.type = 'button';
    b.dataset.key = 'import:' + src.id;
    let hint = S.import_hint;
    const o = src.outcome;
    if (o && o.running) {
      hint = S.import_running;
      b.disabled = true;
    } else if (o && o.needs_access) {
      hint = S.import_needs_access;
    } else if (o && o.failed) {
      // Replaced by a function: a reason's own `$&` or `$1` is text, never a pattern.
      hint = S.import_failed.replace('{why}', () => o.failed);
    } else if (o && o.undone) {
      hint = S.import_undone.replace('{bookmarks}', () => o.bookmarks).replace('{pages}', () => o.pages);
    } else if (o) {
      hint = S.import_done.replace('{bookmarks}', () => o.bookmarks).replace('{pages}', () => o.pages);
    }
    b.addEventListener('click', () => api('/api/import', { id: src.id }).catch(() => {}).then(load));
    if (o && o.needs_access) {
      // Full Disk Access first: System Settings opens there; Import tries again.
      const open = el('button', 'plain', S.import_open_privacy);
      open.type = 'button';
      open.dataset.key = 'import-privacy:' + src.id;
      open.addEventListener('click', () => api('/api/open_privacy', {}).catch(() => {}));
      const both = el('span', 'buttons');
      both.append(open, b);
      return row(src.label, both, hint);
    }
    if (!src.undoable || (o && o.running)) return row(src.label, b, hint);
    // What its imports added and the user left as it was can be taken away again.
    const undo = el('button', 'plain', S.import_undo);
    undo.type = 'button';
    undo.dataset.key = 'import-undo:' + src.id;
    undo.addEventListener('click', () => api('/api/import_undo', { id: src.id }).catch(() => {}).then(load));
    const both = el('span', 'buttons');
    both.append(undo, b);
    return row(src.label, both, hint);
  });
  const importing = section(S.import, imports.length ? imports : [row(S.import_none, null)]);
  importing.id = 'import';
  main.appendChild(importing);

  const answers = [['ask', S.ask], ['allow', S.allow], ['refuse', S.refuse]];
  const approvals = st.approvals.map((a) => {
    const s = select(answers, a.answer, (v) => set('approval', v, { name: a.name }), a.label);
    s.disabled = a.fixed;
    s.dataset.key = 'approval:' + a.name;
    return row(a.label, s, null, 'approval');
  });
  const agents = section(S.agents, approvals);
  agents.insertBefore(el('p', 'group-intro', S.approvals_intro), agents.querySelector('.card'));
  if (st.approvals.some((a) => a.fixed)) agents.appendChild(el('p', 'group-note', S.approvals_fixed));
  main.appendChild(agents);

  // How long what agents did is kept; a number of the user's own (in the settings file) stands among the usual ones.
  const age = String(st.journal_days);
  const days = [7, 30, 90, 365].concat(age === 'never' ? [] : Number(age));
  const ages = Array.from(new Set(days)).sort((a, b) => a - b)
    .map((n) => [String(n), n === 365 ? S.journal_year : S.journal_n_days.replace('{n}', () => n)]);
  const kept = select(ages.concat([['never', S.journal_never]]), age,
    (v) => set('journal_days', v === 'never' ? v : Number(v)), S.journal_days);
  kept.dataset.key = 'journal_days';
  main.appendChild(section(S.journal, [row(S.journal_days, kept, S.journal_days_hint)]));

  main.appendChild(section(S.experiments, [
    toggle(S.loop_guard, 'loop_guard', st.loop_guard, S.loop_guard_hint),
    toggle(S.pinch_zoom, 'pinch_zoom', st.pinch_zoom, S.pinch_zoom_hint),
  ]));

  if (focusKey) {
    const again = Array.from(main.querySelectorAll('[data-key], [data-value], [aria-label]')).find((e) =>
      (e.dataset.key || e.dataset.value || e.getAttribute('aria-label')) === focusKey);
    if (again) again.focus();
  }
}

async function start() {
  await loadStrings();
  readyToAdd();
  window.addEventListener('scroll', () => {
    document.querySelector('.top').classList.toggle('scrolled', window.scrollY > 4);
  }, { passive: true });
  // Changed elsewhere (the View menu, a sheet the user answered, another window): the browser says so.
  document.addEventListener('pw-changed', () => load());
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') load();
  });
  window.addEventListener('pageshow', (e) => { if (e.persisted) load(); });
  await load();
  // File → Import from Another Browser… opens the page at its import section (`#import`).
  if (location.hash.length > 1) showPart(location.hash.slice(1));
}

start();
