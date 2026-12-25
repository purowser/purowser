// purowser://workflows: every agent's saved workflows, those for the site the user came from first. Choose one,
// fill its inputs, Run: it runs as its agent in that agent's tabs, and its result, question or stop shows here.
// The browser keeps the run: a reload finds it again. A step that changes something outside the page goes on
// only after the browser's own confirmation. Everything from a workflow (names, steps, results) is set as text.
'use strict';
// (After shell.js.)

let rows = [];
let here = '';
let chosen = null; // { agent, name }
let values = {};   // inputs typed, by workflow, by input
let runs = {};     // run id by workflow
let opened = new Set(); // workflows whose whole description is shown
let counted = null; // the run whose end the list was read again for (its count of runs)
let searchTimer = 0;
let pollTimer = 0;

const keyOf = (w) => w.agent + '\u0000' + w.name;

function fill(template, words) {
  return template.replace(/\{(\w+)\}/g, (m, k) => (k in words ? String(words[k]) : m));
}

// What a run gives back, in a line: a text as it is, of an object its fields.
function given(value) {
  if (typeof value === 'string') return value;
  return value && !Array.isArray(value) && typeof value === 'object' ? Object.keys(value).join(', ') : JSON.stringify(value);
}

// A step in the user's words. `found`: the names of the elements the steps before it stored, by variable.
function stepLine(step, found) {
  const li = el('li');
  const span = el('span');
  let text;
  switch (step.kind) {
    case 'open': text = fill(S.step.open, { url: step.url }); break;
    case 'navigate': text = fill(S.step.navigate, { url: step.url }); break;
    case 'wait': text = fill(S.step.wait, { text: step.text }); break;
    case 'find':
      text = fill(step.under ? S.step.find_under : S.step.find, { role: step.role, name: step.name || step.url_contains || '', under: step.under });
      break;
    case 'act':
      text = fill(S.step[step.action] || S.step.act, {
        action: step.action, target: found.get(step.target) || step.target, text: step.text || '', key: step.key || '',
      });
      break;
    case 'read': text = fill(S.step.read, { url: step.url || '' }); break;
    case 'data': text = S.step.data; break;
    case 'pick': text = fill(S.step.pick, { from: step.from, contains: step.contains }); break;
    case 'input': text = fill(S.step.input, { question: step.question }); break;
    case 'transform': text = fill(S.step.transform, { into: step.into }); break;
    case 'match': text = fill(S.step.match, { from: step.from }); break;
    case 'extract': text = S.step.extract; break;
    case 'run': text = fill(S.step.run, { workflow: step.workflow }); break;
    case 'result': text = fill(S.step.result, { value: given(step.value) }); break;
    default: text = fill(S.step.other, { kind: step.kind });
  }
  span.textContent = text;
  if (step.kind === 'act' && step.side_effect) span.appendChild(el('span', 'outside', S.outside));
  li.appendChild(span);
  return li;
}

function drawList() {
  const list = $('list');
  list.replaceChildren();
  $('empty').hidden = true;
  if (!rows.length) {
    $('empty').textContent = $('q').value.trim() ? fill(S.no_match, { query: $('q').value.trim() }) : S.empty;
    $('empty').hidden = false;
    return;
  }
  let group = null;
  for (const w of rows) {
    const g = w.here ? 'here' : 'others';
    if (g !== group) {
      group = g;
      const hasHere = rows.some((r) => r.here);
      if (hasHere) list.appendChild(el('h2', 'day', g === 'here' ? fill(S.here, { site: here }) : S.others));
    }
    const b = el('button', 'wf-row');
    b.type = 'button';
    if (chosen && keyOf(chosen) === keyOf(w)) b.setAttribute('aria-current', 'true');
    const tile = el('span', 'tile', (w.name.match(/[\p{L}\p{N}]/u) || ['·'])[0]);
    tile.style.setProperty('--hue', String(hueOf(w.name)));
    tile.setAttribute('aria-hidden', 'true');
    b.appendChild(tile);
    const words = el('span');
    words.appendChild(el('span', 'name', w.name));
    const meta = el('span', 'meta', fill(S.by, { agent: w.agent, site: w.site }));
    if (runs[keyOf(w)]) meta.prepend(el('span', 'running', '● '));
    words.appendChild(meta);
    b.appendChild(words);
    b.addEventListener('click', () => choose(w));
    list.appendChild(b);
  }
}

function choose(w) {
  keepValues();
  chosen = { agent: w.agent, name: w.name };
  drawList();
  drawDetail();
}

function current() {
  return chosen && rows.find((r) => keyOf(r) === keyOf(chosen));
}

function keepValues() {
  const w = current();
  if (!w) return;
  const kept = values[keyOf(w)] || (values[keyOf(w)] = {});
  for (const input of $('detail').querySelectorAll('.inputs input')) kept[input.name] = input.value;
}

// The description, its first three lines at first; More shows the rest (kept open across redraws).
function about(w) {
  const box = el('div', 'about-box');
  const p = el('p', 'about', w.description);
  const more = el('button', 'more');
  more.type = 'button';
  const show = () => {
    const open = opened.has(keyOf(w));
    p.classList.toggle('folded', !open);
    more.textContent = open ? S.less : S.more;
    more.setAttribute('aria-expanded', String(open));
  };
  more.addEventListener('click', () => {
    if (!opened.delete(keyOf(w))) opened.add(keyOf(w));
    show();
  });
  show();
  box.append(p, more);
  return box;
}

// More only for a text longer than the fold (measured where it is drawn, at its width).
function fold(box) {
  const p = box.querySelector('.about');
  const open = !p.classList.contains('folded');
  p.classList.add('folded');
  box.querySelector('.more').hidden = p.scrollHeight <= p.clientHeight + 1;
  p.classList.toggle('folded', !open);
}

function drawDetail(run) {
  const d = $('detail');
  const w = current();
  d.replaceChildren();
  if (!w) {
    d.appendChild(el('p', 'none', rows.length ? S.none : ''));
    return;
  }
  d.appendChild(el('h2', '', w.name));
  d.appendChild(el('p', 'by', fill(S.by, { agent: w.agent, site: w.site })));
  // What it is at a glance: its steps, its inputs, how many times it ran.
  const facts = el('div', 'facts');
  for (const [label, n] of [[S.steps, w.steps.length], [S.inputs, w.params.length], [S.runs, w.runs || 0]]) {
    const f = el('span', 'fact');
    f.append(el('span', 'fact-label', label), el('span', 'fact-n', String(n)));
    facts.appendChild(f);
  }
  d.appendChild(facts);
  if (w.description) {
    const box = about(w);
    d.appendChild(box);
    fold(box);
  }

  d.appendChild(el('h3', '', S.inputs));
  const kept = values[keyOf(w)] || {};
  const busy = run && run.status === 'running';
  if (w.params.length) {
    const form = el('div', 'inputs');
    for (const p of w.params) {
      const id = 'in-' + p;
      const label = el('label', '', p);
      label.htmlFor = id;
      const input = el('input');
      input.id = id;
      input.name = p;
      input.value = kept[p] || '';
      input.disabled = busy;
      input.addEventListener('keydown', (e) => { if (e.key === 'Enter') start(); });
      form.append(label, input);
    }
    d.appendChild(form);
  } else {
    d.appendChild(el('p', 'none', S.no_params));
  }

  const bar = el('div', 'run-bar');
  const go = el('button', 'go', S.run);
  go.type = 'button';
  go.disabled = busy || (run && (run.status === 'asking' || run.status === 'confirming'));
  go.addEventListener('click', start);
  bar.appendChild(go);
  if (busy) {
    bar.appendChild(el('span', 'spinner'));
    bar.appendChild(el('span', 'status', S.running));
  }
  d.appendChild(bar);
  if (run) d.appendChild(runCard(run));

  d.appendChild(el('h3', '', S.steps));
  const steps = el('ol', 'steps');
  const found = new Map();
  for (const step of w.steps) {
    steps.appendChild(stepLine(step, found));
    if (step.kind === 'find') found.set(step.into, step.name);
  }
  d.appendChild(steps);
}

function runCard(run) {
  if (run.status === 'done') {
    const c = el('div', 'card');
    c.appendChild(el('p', 'label', S.result));
    c.appendChild(el('p', 'text', run.result || ''));
    const actions = el('div', 'row-actions');
    const copy = el('button', 'plain', S.copy);
    copy.type = 'button';
    copy.addEventListener('click', () => {
      const box = $('copybox');
      box.value = run.result || '';
      box.select();
      if (document.execCommand('copy')) {
        copy.textContent = S.copied;
        setTimeout(() => { copy.textContent = S.copy; }, 1600);
      }
      window.getSelection().removeAllRanges();
    });
    actions.appendChild(copy);
    c.appendChild(actions);
    return c;
  }
  if (run.status === 'stopped') {
    const c = el('div', 'card');
    c.appendChild(el('p', 'text stopped', run.why || ''));
    return c;
  }
  if (run.status === 'confirming') {
    const c = el('div', 'card warn ask');
    c.appendChild(el('p', 'label', run.question || ''));
    c.appendChild(el('p', 'text', S.confirming));
    return c;
  }
  if (run.status === 'asking') {
    const c = el('div', run.side_effect ? 'card warn ask' : 'card ask');
    c.appendChild(el('p', 'label', run.question || ''));
    let field = null;
    if (!run.side_effect) {
      if (run.choices) {
        field = el('select');
        run.choices.forEach((choice, i) => {
          const o = el('option', '', choice);
          o.value = String(i);
          field.appendChild(o);
        });
      } else {
        field = el('input');
        field.addEventListener('keydown', (e) => { if (e.key === 'Enter') goOn(); });
      }
      c.appendChild(field);
    }
    const actions = el('div', 'row-actions');
    const go = el('button', run.side_effect ? 'danger' : 'go', run.side_effect ? S.allow : S.continue);
    go.type = 'button';
    const goOn = async () => {
      const id = runs[keyOf(current())];
      if (!run.side_effect) drawDetail({ status: 'running' });
      if (run.side_effect) {
        await api('/api/allow', { id });
      } else {
        const answer = run.choices ? Number(field.value) : field.value;
        await api('/api/answer', { id, answer });
      }
      poll();
    };
    go.addEventListener('click', goOn);
    const stop = el('button', 'plain', S.cancel);
    stop.type = 'button';
    stop.addEventListener('click', async () => {
      await api('/api/cancel', { id: runs[keyOf(current())] });
      poll();
    });
    actions.append(go, stop);
    c.appendChild(actions);
    setTimeout(() => (field || go).focus(), 0);
    return c;
  }
  return el('div');
}

async function start() {
  const w = current();
  if (!w) return;
  keepValues();
  const params = values[keyOf(w)] || {};
  // At once: the last run's card goes, the new run shows as running.
  drawDetail({ status: 'running' });
  const { id } = await api('/api/run', { agent: w.agent, name: w.name, params });
  if (!id) return;
  runs[keyOf(w)] = id;
  poll();
}

// The chosen workflow's run, asked again until it settles (waiting for the user counts as settled).
async function poll() {
  clearTimeout(pollTimer);
  const w = current();
  const id = w && runs[keyOf(w)];
  if (!id) {
    drawDetail();
    return;
  }
  let run;
  try {
    run = await api('/api/state', { id });
  } catch (e) {
    return;
  }
  if (run.status === 'gone') {
    delete runs[keyOf(w)];
    drawDetail();
    return;
  }
  keepValues();
  drawDetail(run);
  drawList();
  if (run.status === 'running' || run.status === 'confirming') pollTimer = setTimeout(poll, 400);
  else if ((run.status === 'done' || run.status === 'stopped') && counted !== id) recount(id, run);
}

// A run that ended counts: the list read again once for it, so its workflow says how many times it ran.
async function recount(id, run) {
  counted = id;
  let answer;
  try {
    answer = await api('/api/list', { query: $('q').value.trim() });
  } catch (e) {
    return;
  }
  rows = answer.rows;
  here = answer.here;
  keepValues();
  drawList();
  const w = current();
  if (w && runs[keyOf(w)] === id) drawDetail(run);
}

async function load() {
  let answer;
  try {
    answer = await api('/api/list', { query: $('q').value.trim() });
  } catch (e) {
    return;
  }
  rows = answer.rows;
  here = answer.here;
  for (const r of answer.runs) runs[r.agent + '\u0000' + r.name] = r.id;
  if (chosen && !current()) chosen = null;
  if (!chosen && rows.length) chosen = { agent: rows[0].agent, name: rows[0].name };
  drawList();
  if (current() && runs[keyOf(current())]) poll();
  else drawDetail();
}

async function startPage() {
  await loadStrings();
  $('q').placeholder = S.search;
  $('q').setAttribute('aria-label', S.search);
  $('list').setAttribute('aria-label', S.title);
  $('q').addEventListener('input', () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(load, 120);
  });
  window.addEventListener('scroll', () => {
    document.querySelector('.top').classList.toggle('scrolled', window.scrollY > 4);
  }, { passive: true });
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') load();
  });
  window.addEventListener('resize', () => {
    const box = document.querySelector('.about-box');
    if (box) fold(box);
  });
  await load();
}

startPage();
