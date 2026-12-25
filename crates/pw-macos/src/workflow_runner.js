// The workflow runner: interprets a saved step list in the script sandbox, as the agent running it. Every
// step checks what it expects; anything else ends the run as `diverged` (never a guess). Its result is a RunOutcome:
// `done`, `needs_input` (an `input` step, or a side effect the caller hasn't allowed) or `diverged`.
const { workflow, version, state, answer, allow_side_effects } = args;
// Workflows a `run` step may call (the host checked they neither ask nor have side effects).
const subs = args.subs || {};
// A spawned run's item (workflow++): what a site answers is checked; a saved workflow's run goes as before.
const strict = !!args.strict;
// In a spawned run: each page and data request (kind, url, status, title), for the item's expectations.
const trace = [];
// Variables a `read` step filled with the page's plain text (not Markdown): a pattern that finds nothing there says so.
const plainText = new Set();
const steps = workflow.steps;
let vars = Object.assign({}, state.vars);
let page = state.page ? browser.page(state.page) : null;
// Where the workflow's tab was opened or navigated to (after its redirects): its steps act and read only there.
// Kept in the run's state, so a resumed run is held to it too.
let origin = state.origin || null;
let i = state.step;
const sideEffects = Array.isArray(state.side_effects) ? state.side_effects.slice() : [];
// The answer belongs to the step the run paused on.
let answered = answer === null || answer === undefined ? undefined : answer;

class Diverged extends Error {}
// The site asks to wait (429, or 503 after two tries): the run waits for its caller, with no retry of its own.
class Busy extends Error {}

// What a page's own answer says, in a spawned run (the floor for a page): an error status or an error page
// diverges. A page the site refused (429, 503), or whose own data request it refused, has been asked for again by
// the browser already, twice, at a slower pace: still refused, the run waits for its caller.
const ERROR_TITLE = /^\s*(404|410|not found|page not found|404 not found|error 404|page not available)\s*$/i;
const RETRIES = 2;
const waitSecs = (s) => Math.min(Math.max(s || 2, 0), 10);

async function arrived(p) {
  if (!strict) return;
  const info = (await p.info()) || {};
  const status = info.status;
  trace.push({ step: i, kind: 'page', url: info.url || null, status: status || null, title: info.title || null,
    refused: info.refused || null });
  const times = `${RETRIES + 1} times, each slower`;
  if (status === 429) throw new Busy(`the site answered 429 (too many requests) ${times}: wait, then resume`);
  if (status === 503) throw new Busy(`the site answered 503 (unavailable) ${times}: wait, then resume`);
  if (info.refused) {
    throw new Busy(`the site refused the page's own data requests (429 or 503) ${times}: wait, then resume`);
  }
  if (status >= 400) throw new Diverged(`the page answered ${status}`);
  if (ERROR_TITLE.test(info.title || '')) throw new Diverged(`the page is an error page ("${info.title}")`);
}
// How long a `find` waits for its element, in ms.
const FIND_WAIT = 3000;
// Errors that come before an action is sent: the step didn't act.
const NOT_ACTED = new Set(['ref_not_found', 'ref_stale', 'not_actionable', 'invalid_request', 'forbidden',
  'paused_by_user', 'needs_confirmation', 'challenge_pending', 'stale_state']);
let recaptured = false;

const get = (obj, path) =>
  String(path).split('.').filter((k) => k !== '').reduce((o, k) => (o === null || o === undefined ? undefined : o[k]), obj);

const lookup = (name) => {
  const [head, ...rest] = name.split('.');
  if (!(head in vars)) throw new Diverged(`no value for {${name}}`);
  return rest.length ? get(vars[head], rest.join('.')) : vars[head];
};

// `{name}` / `{name.field}` filled in; a template that is exactly one `{name}` keeps the value's type.
const fill = (t) => {
  if (t === null || t === undefined) return t;
  const whole = /^\{([A-Za-z0-9_.-]+)\}$/.exec(t);
  if (whole) return lookup(whole[1]);
  return String(t).replace(/\{([A-Za-z0-9_.-]+)\}/g, (_, n) => {
    const v = lookup(n);
    if (v === null || v === undefined) return '';
    return typeof v === 'object' ? JSON.stringify(v) : String(v);
  });
};
// A result's value: a text is filled; an object's or a list's texts are, each in its place.
const fillDeep = (v) => {
  if (typeof v === 'string') return fill(v);
  if (Array.isArray(v)) return v.map(fillDeep);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, fillDeep(x)]));
  return v;
};
const text = (t) => {
  const v = fill(t);
  return v === null || v === undefined ? '' : typeof v === 'object' ? JSON.stringify(v) : String(v);
};

const snapshot = () => {
  const s = { version, run: state.run, step: i, vars };
  if (page) s.page = page.id;
  if (origin) s.origin = origin;
  if (sideEffects.length) s.side_effects = sideEffects;
  return s;
};

// `scheme://host[:port]` of a URL (QuickJS has no URL class), lowercased; `null` for one without (about:blank).
const originOf = (url) => {
  const m = /^([a-z][a-z0-9+.-]*):\/\/(?:[^/?#@]*@)?([^/?#]*)/i.exec(url || '');
  return m ? `${m[1]}://${m[2]}`.toLowerCase() : null;
};

// The tab's origin now: where the workflow is.
const pin = async () => {
  origin = page ? originOf(await page.url()) : null;
};

// The tab is still where the workflow put it; elsewhere (a click left for another site, a redirect) the run stops
// before acting or reading there.
// The same site: the same scheme, and the same host or one inside the other (`www.` aside): a sign-in that goes from
// shop.example.com to example.com stays. Another site, or http after https, doesn't.
const sameSite = (a, b) => {
  if (a === b) return true;
  if (!a || !b) return false;
  const [sa, ha] = a.split('://');
  const [sb, hb] = b.split('://');
  if (sa !== sb) return false;
  const bare = (h) => h.replace(/:\d+$/, '').replace(/^www\./, '');
  const x = bare(ha);
  const y = bare(hb);
  return x === y || x.endsWith('.' + y) || y.endsWith('.' + x);
};

const stayed = async () => {
  if (!page || !origin) return;
  const now = originOf(await page.url());
  if (!sameSite(now, origin)) {
    throw new Diverged(
      `the page moved from ${origin} to ${now || 'a page without an origin'}: the workflow acts only where it opened or navigated its tab`,
    );
  }
};
// The steps that act on or read the workflow's tab.
const ON_PAGE = new Set(['act', 'find', 'wait', 'data']);

const needPage = () => {
  if (!page) throw new Diverged('no page yet: the workflow must open one first');
  return page;
};

// `url` with query parameter `name` set to `value` (QuickJS has no URL class).
const withParam = (url, name, value) => {
  const [head, query = ''] = url.split('?');
  const pairs = query.split('&').filter((p) => p !== '' && p.split('=')[0] !== name);
  pairs.push(`${name}=${encodeURIComponent(value)}`);
  return `${head}?${pairs.join('&')}`;
};

// A data request: from the workflow's page through the engine when there is one (sites see the browser itself,
// with its cookies), else, or when the page can't send it (CORS, CSP), through the proxy. A placeholder the
// session doesn't know fails either way, as `forbidden`.
async function send(params) {
  if (page) {
    try {
      const f = await browser.call('net.fetch', Object.assign({ page: page.id }, params));
      return { status: f.status, response_body: { text: f.body } };
    } catch (err) {
      if (err.data && err.data.kind === 'forbidden') throw err;
    }
  }
  return browser.call('net.send', params);
}

// A data request in a spawned run, with the same rules as a page: 429 waits for the caller; 503 is sent again at most
// twice.
async function sendPatiently(params) {
  for (let tries = 0; ; tries++) {
    const e = await send(params);
    if (!strict) return e;
    trace.push({ step: i, kind: 'data', url: params.url, status: e.status || null });
    if (e.status === 503 && tries < RETRIES) {
      const h = (e.response_headers || []).find((x) => (x.name || '').toLowerCase() === 'retry-after');
      sleep(waitSecs(h && parseInt(h.value, 10)) * 1000);
      continue;
    }
    if (e.status === 429) throw new Busy('the data request answered 429 (too many requests): wait, then resume');
    if (e.status === 503) throw new Busy(`the data request answered 503 (unavailable) ${RETRIES + 1} times: wait, then resume`);
    return e;
  }
}

// The first run of a version checks a data step against the page: some of the first items' text must show there.
// None showing means the request fetches something else than the page shows (another list, another user).
async function crossCheck(items) {
  const values = [];
  for (const item of (Array.isArray(items) ? items : []).slice(0, 10)) {
    for (const v of Object.values(item || {})) {
      if (typeof v === 'string' && v.trim().length >= 4) values.push(v.trim().toLowerCase());
    }
  }
  if (!values.length) return;
  const shown = (await page.read('text')).toLowerCase();
  if (!values.some((v) => shown.includes(v.slice(0, 60)))) {
    throw new Diverged(
      "on this version's first run, none of the data step's first items shows on the page: the request may fetch "
        + 'something else than the page shows; check it (or read the page with a `read` step)',
    );
  }
}

async function data(d) {
  const items = [];
  let cursor = '';
  const max = d.max_pages || 10;
  for (let n = 0; n < max; n++) {
    let url = text(d.url);
    if (d.cursor && n > 0) url = withParam(url, d.cursor.param, cursor);
    const headers = (d.headers || []).map((h) => ({ name: h.name, value: text(h.value) }));
    const params = { method: d.method || 'GET', url, headers };
    if (d.body !== undefined && d.body !== null) params.body = text(d.body);
    let e;
    try {
      e = await sendPatiently(params);
    } catch (err) {
      if (err instanceof Busy) throw err;
      // After a restart the session no longer knows the cookies and tokens the placeholders stand for: the
      // workflow's page is loaded again with its traffic recorded (once), and the request retried.
      const unknown = err.data && err.data.kind === 'forbidden' && /isn't a secret this session/.test(err.message || '');
      if (!unknown || !page || recaptured) throw new Diverged(`the data request couldn't be sent: ${err.message}`);
      recaptured = true;
      try {
        await browser.call('net.capture', { page: page.id });
        // The run needs the page's tokens, not its later requests.
        await browser.call('net.watch', { page: page.id, on: false });
        e = await sendPatiently(params);
      } catch (again) {
        throw new Diverged(`the data request couldn't be sent: ${again.message}`);
      }
    }
    if (e.status !== 200) throw new Diverged(`the data request answered ${e.status}`);
    let json;
    try {
      json = JSON.parse((e.response_body && e.response_body.text) || '');
    } catch (_) {
      throw new Diverged('the data request no longer answers JSON');
    }
    // No `list`: the answer itself is the item list, or the one item when it is an object (an oEmbed answer).
    const at = d.list ? get(json, d.list) : json;
    const list = Array.isArray(at) ? at : !d.list && at && typeof at === 'object' ? [at] : null;
    if (!list) {
      const where = d.list ? `at \`${d.list}\`` : 'at the top of the answer';
      const keys = at && typeof at === 'object' ? ` (an object with ${Object.keys(at).slice(0, 8).join(', ')})` : '';
      throw new Diverged(`no item list ${where}${keys}`);
    }
    // Lists mix kinds of entries (posts, cursors, ads): those without the fields are skipped; none having them
    // means the site changed.
    let kept = 0;
    const seen = new Set();
    const pick = (obj) => {
      // No fields named: the item as it is.
      if (!d.fields || !Object.keys(d.fields).length) return obj && typeof obj === 'object' ? obj : null;
      const out = {};
      for (const [name, path] of Object.entries(d.fields)) {
        const v = get(obj, path);
        if (v === undefined || v === null) return null;
        out[name] = v;
      }
      return out;
    };
    const add = (out) => {
      const key = JSON.stringify(out);
      if (seen.has(key)) return;
      seen.add(key);
      items.push(out);
      kept++;
    };
    // `deep`: every object nested in an entry that has the fields is an item (threads, quoted posts).
    const visit = (obj, depth) => {
      if (!obj || typeof obj !== 'object' || depth > 40) return;
      const out = pick(obj);
      if (out) add(out);
      for (const v of Object.values(obj)) visit(v, depth + 1);
    };
    for (const it of list) {
      if (d.deep) {
        visit(it, 0);
      } else {
        const out = pick(it);
        if (out) add(out);
      }
    }
    if (list.length && !kept) {
      throw new Diverged(`no item at ${d.list} has ${Object.keys(d.fields).join(', ')}`);
    }
    if (d.until) {
      const want = text(d.until.contains).toLowerCase();
      if (items.some((it) => String(it[d.until.field]).toLowerCase().includes(want))) break;
    }
    if (!d.cursor) break;
    cursor = get(json, d.cursor.path);
    if (cursor === undefined || cursor === null || cursor === '') break;
  }
  return items;
}

// What the page says went wrong (a refused form's message), for a divergence's reason.
async function alerts() {
  try {
    const v = await needPage().view({ budget_bytes: 0 });
    const said = v.nodes.filter((n) => n.role === 'alert' && n.name).map((n) => `"${n.name}"`);
    return said.length ? `; the page says ${said.join(', ')}` : '';
  } catch (_) {
    return '';
  }
}

async function find(s) {
  const p = needPage();
  const role = s.role.toLowerCase();
  const name = s.name === undefined || s.name === null ? null : text(s.name).toLowerCase();
  const url = s.url_contains === undefined || s.url_contains === null ? null : text(s.url_contains);
  let inside = null;
  if (s.within) {
    const item = vars[s.within];
    if (!item || item.ref === undefined) throw new Diverged(`{${s.within}} isn't an element found by a find step`);
    inside = item.ref;
  }
  const under = s.under === undefined || s.under === null ? null : text(s.under).toLowerCase();
  const low = (t) => (t || '').toLowerCase();
  // Words that are exactly the ones asked for come before those that only contain them ("Post" before "Schedule
  // post").
  const fitting = (nodes, words, want, only) => {
    const same = nodes.filter((n) => low(words(n)) === want);
    return same.length || only ? same : nodes.filter((n) => low(words(n)).includes(want));
  };
  // What an earlier step asked for may take a moment to come.
  const until = Date.now() + FIND_WAIT;
  for (let attempt = 0; ; attempt++) {
    // Text that is no control is listed only for its words.
    const v = await p.view({ budget_bytes: 0, ...(role === 'text' && name ? { find: name } : {}) });
    const near = v.nodes.filter(
      (n) =>
        n.role.toLowerCase() === role &&
        (url === null || (n.url || '').includes(url)) &&
        (inside === null || n.within === inside),
    );
    let fits = name === null ? near : fitting(near, (n) => n.name, name, s.exact);
    if (under !== null) fits = fitting(fits, (n) => (v.headings || [])[n.heading], under);
    const n = fits[(s.nth || 1) - 1];
    if (n) return { ref: n.ref, name: n.name, url: n.url || null };
    if (attempt < (s.scroll || 0)) await p.scroll();
    else if (Date.now() > until) break;
    else await sleep(200);
  }
  const what = [s.role, name !== null ? `named "${name}"` : '', url !== null ? `linking to …${url}…` : '', inside !== null ? `in {${s.within}}` : '', under !== null ? `under "${under}"` : '', s.nth > 1 ? `(number ${s.nth} of them)` : ''].filter(Boolean).join(' ');
  throw new Diverged(`no ${what} on the page`);
}

// An `act` step in words: `click "Send"`, `press Enter "Search"`.
const acting = (s) =>
  [s.action, s.key, s.target && JSON.stringify((vars[s.target] || {}).name || s.target)].filter(Boolean).join(' ');

async function step(s) {
  switch (s.kind) {
    case 'open': {
      const url = text(s.url);
      page = await browser.open(url);
      await pin();
      await arrived(page);
      return;
    }
    case 'navigate': {
      const url = text(s.url);
      await needPage().navigate(url);
      await pin();
      await arrived(page);
      return;
    }
    case 'wait':
      try {
        await needPage().waitFor(text(s.text), { timeout_ms: s.timeout_ms || 10000 });
      } catch (err) {
        throw new Diverged(`"${text(s.text)}" didn't appear (${err.message})${await alerts()}`);
      }
      return;
    case 'find':
      vars[s.into] = await find(s);
      return;
    case 'read':
      if (s.markdown) plainText.delete(s.into);
      else plainText.add(s.into);
      if (s.url) {
        const url = text(s.url);
        const other = await browser.open(url);
        try {
          await arrived(other);
          vars[s.into] = await other.read(s.markdown ? 'markdown' : 'text');
        } finally {
          await other.close();
        }
      } else {
        vars[s.into] = await needPage().read(s.markdown ? 'markdown' : 'text');
      }
      return;
    case 'data':
      vars[s.into] = await data(s);
      if (args.first_run && page) await crossCheck(vars[s.into]);
      return;
    case 'run': {
      const sub = subs[s.workflow];
      if (!sub) throw new Diverged(`no workflow ${s.workflow} to run`);
      const params = {};
      for (const [k, v] of Object.entries(s.params || {})) params[k] = fill(v);
      // Its own variables; its tab becomes the workflow's tab if there is none yet, and is closed otherwise.
      const outer = { vars, page, origin };
      vars = params;
      page = null;
      origin = null;
      let out = null;
      try {
        for (const t of sub.steps) {
          if (t.kind === 'result') {
            out = fillDeep(t.value);
            break;
          }
          await step(t);
        }
      } catch (err) {
        throw new Diverged(`in ${s.workflow}: ${err.message || err}`);
      } finally {
        const inner = page;
        vars = outer.vars;
        page = outer.page || inner;
        // The workflow's tab keeps its origin; a tab the sub-workflow opened, when it becomes the tab, keeps its own.
        if (outer.page) origin = outer.origin;
        if (outer.page && inner) {
          try {
            await inner.close();
          } catch (_) {}
        }
      }
      vars[s.into] = out;
      return;
    }
    case 'pick': {
      const list = lookup(s.from);
      if (!Array.isArray(list)) throw new Diverged(`{${s.from}} isn't a list`);
      const want = text(s.contains).toLowerCase();
      const it = list.find((x) => String(get(x, s.field) ?? '').toLowerCase().includes(want));
      if (it === undefined) throw new Diverged(`no item of {${s.from}} has a ${s.field} containing "${text(s.contains)}"`);
      vars[s.into] = it;
      return;
    }
    case 'act': {
      const p = needPage();
      if (s.action === 'press') {
        await p.press(text(s.key));
        return;
      }
      const el = vars[s.target];
      if (!el || el.ref === undefined) throw new Diverged(`{${s.target}} isn't an element found by a find step`);
      if (s.action === 'click') await p.click(el.ref);
      else if (s.action === 'dblclick') await p.dblclick(el.ref);
      else if (s.action === 'hover') await p.hover(el.ref);
      else if (s.action === 'focus') await p.focus(el.ref);
      else if (s.action === 'type') await p.type(el.ref, text(s.text), { clear: !!s.clear });
      else if (s.action === 'check') await p.check(el.ref);
      else if (s.action === 'uncheck') await p.check(el.ref, false);
      else if (s.action === 'select') await p.select(el.ref, text(s.text));
      return;
    }
    case 'match': {
      const from = lookup(s.from);
      const hay = typeof from === 'string' ? from : JSON.stringify(from);
      let re;
      try {
        re = new RegExp(s.pattern, 'm');
      } catch (err) {
        throw new Diverged(`the pattern ${s.pattern} isn't a regular expression (${err.message})`);
      }
      const m = re.exec(hay);
      if (!m) {
        // The read tool shows an agent Markdown (tables with `|`); a read step gives plain text unless asked.
        const hint = plainText.has(s.from)
          ? ` ({${s.from}} is the page's plain text: the read tool shows Markdown, as a read step with markdown: true gives)`
          : '';
        throw new Diverged(`nothing in {${s.from}} matches ${s.pattern}${hint}`);
      }
      vars[s.into] = m.length > 1 && m[1] !== undefined ? m[1] : m[0];
      return;
    }
    case 'extract': {
      const params = { page: needPage().id };
      if (s.kinds && s.kinds.length) params.kinds = s.kinds;
      if (s.max_items) params.max_items = s.max_items;
      const got = await browser.call('tree.extract', params);
      const out = {};
      for (const [k, v] of Object.entries(got || {})) if (k !== 'state') out[k] = v;
      vars[s.into] = out;
      return;
    }
    case 'transform': {
      // Its code runs alone (`__pw_transform`): no page, network or browser; only what `inputs` gives it.
      const inputs = s.inputs === undefined || s.inputs === null ? {} : fillDeep(s.inputs);
      const answer = JSON.parse(__pw_transform(String(s.code), JSON.stringify(inputs)));
      if (answer.error !== undefined) throw new Diverged(`the transform failed: ${answer.error}`);
      vars[s.into] = JSON.parse(answer.ok);
      return;
    }
    default:
      throw new Diverged(`unknown step kind ${s.kind}`);
  }
}

async function run() {
  for (; i < steps.length; i++) {
    const s = steps[i];
    if (s.kind === 'input') {
      if (answered === undefined) {
        const list = s.choices ? lookup(s.choices) : null;
        if (s.choices && !Array.isArray(list)) throw new Diverged(`{${s.choices}} isn't a list`);
        const choices = list ? list.map((c) => (s.show ? get(c, s.show) : c)) : undefined;
        const out = { status: 'needs_input', step: i, question: text(s.question), state: snapshot() };
        if (choices) out.choices = choices;
        return out;
      }
      if (s.choices) {
        const list = lookup(s.choices);
        const shown = list.map((c) => (s.show ? get(c, s.show) : c));
        const at = typeof answered === 'number' ? answered : shown.findIndex((c) => JSON.stringify(c) === JSON.stringify(answered));
        if (!(at >= 0 && at < list.length)) {
          return { status: 'needs_input', step: i, question: `${text(s.question)} (the answer must be one of the choices)`, choices: shown, state: snapshot() };
        }
        vars[s.into] = list[at];
      } else {
        vars[s.into] = answered;
      }
      answered = undefined;
      continue;
    }
    if (s.kind === 'act' && s.side_effect && !allow_side_effects) {
      return {
        status: 'needs_input',
        step: i,
        question: `Step ${i + 1} (${acting(s)}) changes something outside the page. Run it with allow_side_effects to go on.`,
        state: snapshot(),
      };
    }
    if (s.kind === 'result') {
      const out = { status: 'done', result: fillDeep(s.value) };
      if (strict) out.trace = trace;
      if (page) out.page = page.id;
      return out;
    }
    // Still where the workflow is, before the step acts or reads (a side effect is then known not to have happened).
    if (ON_PAGE.has(s.kind) || (s.kind === 'read' && !s.url)) {
      try {
        await stayed();
      } catch (err) {
        return diverged(err);
      }
    }
    if (s.kind === 'act' && s.side_effect) {
      if (sideEffects.includes(i)) {
        return diverged(new Error(`step ${i + 1} (a side effect) already ran or may have: it isn't repeated`));
      }
      // Recorded on disk before it happens: after a crash it counts as done, never as not yet done.
      try {
        await browser.call('workflow.mark', { run: state.run, step: i });
      } catch (err) {
        // Another runner of this run marked it first (or the mark couldn't be kept): never done twice.
        return diverged(err);
      }
      sideEffects.push(i);
      try {
        await step(s);
      } catch (err) {
        // Refused before it acted (no page, no such element, not actionable, a check of the step's own): it didn't
        // happen, and that is known. Still never run again by this run.
        if (err instanceof Diverged || NOT_ACTED.has(err.kind)) {
          sideEffects.pop();
          await browser.call('workflow.mark', { run: state.run, step: i, done: true }).catch(() => {});
          return diverged(err);
        }
        // It started acting: what it does may have happened. Never retried, never called done.
        return unknownOutcome(i, err);
      }
      await browser.call('workflow.mark', { run: state.run, step: i, done: true });
      continue;
    }
    try {
      await step(s);
    } catch (err) {
      if (err instanceof Busy) return { status: 'needs_input', step: i, question: err.message, state: snapshot() };
      return diverged(err);
    }
  }
  const out = { status: 'done', result: null };
  if (strict) out.trace = trace;
  if (page) out.page = page.id;
  return out;
}

function unknownOutcome(i, err) {
  const s = workflow.steps[i];
  return {
    status: 'unknown_outcome',
    step: i,
    what: `step ${i + 1}: ${acting(s)} (${err.message || String(err)})`,
    how_to_check: 'look on the site for what this step makes (the order, the post, the message) before anything else',
    state: Object.assign(snapshot(), { step: i }),
  };
}

function diverged(err) {
  let reason = err.message || String(err);
  if (sideEffects.length) {
    reason += `; step${sideEffects.length > 1 ? 's' : ''} ${sideEffects.map((n) => n + 1).join(', ')} already ran (a side effect): don't run the workflow again, continue by hand`;
  }
  const out = { status: 'diverged', step: i, reason, state: snapshot() };
  if (sideEffects.length) out.side_effects_done = sideEffects;
  return out;
}

try {
  result(await run());
} catch (err) {
  result(diverged(err));
}
