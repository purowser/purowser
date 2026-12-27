// What a script sees: `browser`, `Page`, `log`, `assert`, `result`, `args`, `sleep`, `setTimeout` and
// `clearTimeout` (no interval: wait for the page with `waitFor`). Every call becomes a protocol call the host runs as
// the script's agent. The worker defines `__pw_call`, `__pw_log`, `__pw_sleep` and `__pw_wait`; they are hidden here
// so the script only has the documented names.
(() => {
  const rawCall = globalThis.__pw_call;
  const rawLog = globalThis.__pw_log;
  const rawSleep = globalThis.__pw_sleep;
  const rawWait = globalThis.__pw_wait;
  delete globalThis.__pw_call;
  delete globalThis.__pw_log;
  delete globalThis.__pw_sleep;
  delete globalThis.__pw_wait;

  // Timers as models write them (`await new Promise(r => setTimeout(r, 2000))`): a timeout's function runs after
  // its wait, and the script goes on meanwhile; no wait outlasts the script's time. A page is better waited for by
  // what it will show (`waitFor`), which takes only as long as the page does. No interval: a loop that waits for a
  // condition says what it waits for.
  let timerSeq = 0;
  const timers = new Set();
  const setTimeoutFn = (fn, ms, ...rest) => {
    const id = ++timerSeq;
    timers.add(id);
    rawWait(Number(ms) || 0).then(() => {
      if (timers.delete(id) && typeof fn === 'function') fn(...rest);
    });
    return id;
  };
  const clearTimeoutFn = id => { timers.delete(id); };

  class PurowserError extends Error {
    constructor(error) {
      // What lies over an element that can't be pressed is said apart from the message.
      const over = error.data && error.data.over;
      super(over ? `${error.message} (over it: ${over})` : error.message);
      this.name = 'PurowserError';
      this.kind = (error.data && error.data.kind) || 'invalid_request';
      this.data = error.data || {};
    }
  }

  // When the script last did something on a page (its id → the time).
  const acted = new Map();
  async function call(method, params) {
    const reply = JSON.parse(await rawCall(method, JSON.stringify(params === undefined ? {} : params)));
    if (/^act\.|^page\.(navigate|back|forward|reload)$/.test(method) && params) acted.set(params.page, Date.now());
    if (reply.error) throw new PurowserError(reply.error);
    return reply.result;
  }

  // A function prints as itself (`page.url` without its await says how to read it).
  const text = v => (typeof v === 'string' ? v : typeof v === 'function' ? String(v) : JSON.stringify(v));
  const lower = s => String(s || '').toLowerCase();

  // A node by role and name: exact name first, then a name containing it (case-insensitive).
  function pick(nodes, role, name, all) {
    const byRole = nodes.filter(n => !role || n.role === role);
    if (name === undefined) return all ? byRole : byRole[0];
    const exact = byRole.filter(n => n.name === name);
    const loose = byRole.filter(n => lower(n.name).includes(lower(name)));
    if (all) return exact.length ? exact : loose;
    return exact[0] || loose[0];
  }

  // `target` as the protocol wants it: a node (or its ref) or a CSS selector.
  function target(t) {
    if (t && typeof t.then === 'function') {
      throw new TypeError('target is a Promise: await it first (`const b = await page.find("button", "Send")`)');
    }
    if (typeof t === 'number') return { ref: t };
    if (typeof t === 'string') {
      // A ref as the views show it: `114`, `[114]`, `[ref="114"]`.
      const ref = t.trim().match(/^\[?(?:ref=["']?)?(\d+)["']?\]?$/);
      if (ref) return { ref: Number(ref[1]) };
      return { selector: t };
    }
    if (t && t.ref !== undefined) {
      // `{ref: 27}`, or as a view writes it: `{ref: "27"}`, `{ref: "[27]"}`.
      const ref = typeof t.ref === 'number' ? t.ref : String(t.ref).trim().match(/^\[?(\d+)\]?$/);
      if (typeof ref === 'number') return { ref };
      if (ref) return { ref: Number(ref[1]) };
      throw new TypeError(`target: ref ${JSON.stringify(t.ref)} is no ref number (a view's [27] is ref 27)`);
    }
    // A point of the viewport, for what has no element of its own (a chart).
    if (t && Number.isFinite(t.x) && Number.isFinite(t.y)) return { point: [t.x, t.y] };
    throw new TypeError(`target: a node from find(), a ref number, a CSS selector, or a point {x, y}; this is ${t === null || t === undefined ? t : text(t).slice(0, 80)}`);
  }

  // A node from find() / findAll() acts by itself (`(await page.find('button', 'Send')).click()`), as models expect;
  // the methods aren't enumerable, so the node still prints and serializes as the view gave it.
  const found = new WeakSet(); // those of find()
  const NODE_ACTIONS = ['click', 'dblclick', 'hover', 'focus', 'fill', 'type', 'press', 'select', 'check', 'scroll'];
  function acting(page, node) {
    if (!node || typeof node !== 'object') return node;
    for (const a of NODE_ACTIONS) {
      Object.defineProperty(node, a, { value: (...rest) => page[a](node, ...rest), enumerable: false, configurable: true });
    }
    return node;
  }

  // How long after an action `find` still waits for an element that isn't there, in ms.
  const COMES_WITHIN = 1500;
  const PICTURE = ['full', 'name', 'format', 'max_width', 'save'];

  // The elements to pick from. Plain text is listed only for its words.
  const among = async (page, role, name) =>
    (await viewed(page.id, role === 'text' && name ? { find: name, budget_bytes: 0 } : { budget_bytes: 0 })).nodes;

  // A view as text, a line for an element under its heading, much as `view` shows it to an agent.
  const linesOf = view => {
    const out = [];
    let under;
    for (const n of view.nodes || []) {
      if (n.heading !== under && (view.headings || [])[n.heading]) out.push(`## ${view.headings[n.heading]}`);
      under = n.heading;
      const { enabled, checked, aria = [] } = n.state || {};
      const marks = [enabled === false && 'disabled', checked === true && 'checked', ...aria].filter(Boolean);
      out.push(`[${n.ref}] ${n.role}${n.name ? ` "${n.name}"` : ''}${n.value ? ` value="${n.value}"` : ''}` +
        `${marks.length ? ` (${marks.join(', ')})` : ''}${n.url ? ` → ${n.url}` : ''}${n.description ? ` — "${n.description}"` : ''}`);
    }
    return out.join('\n');
  };
  // Cut or searched as text (`(await page.view()).slice(0, 4000)`), a view is that text; its elements are in `.nodes`.
  const AS_TEXT = ['slice', 'substring', 'substr', 'split', 'match', 'matchAll', 'search', 'includes', 'indexOf',
    'startsWith', 'endsWith', 'replace', 'replaceAll', 'trim', 'toLowerCase', 'toUpperCase'];
  const alsoText = view => {
    for (const k of AS_TEXT) Object.defineProperty(view, k, { value: (...how) => linesOf(view)[k](...how) });
    return view;
  };

  // A look that shows nothing says why, in the script's log: the text itself is the script's (`""` of a page that
  // refused was taken for a page with nothing on it). Once for each document (the state token's first part) and reason:
  // a script that goes through addresses in one tab hears of each.
  const saidWhy = new Set();
  const say = (page, r, said) => {
    const once = `${page} ${String(r.state).split('.')[0]} ${said}`;
    if (said && !saidWhy.has(once)) {
      saidWhy.add(once);
      rawLog(`page ${page} ${said}`);
    }
    return r;
  };
  const why = (page, r) => {
    const shows = r.nodes ? r.nodes.length > 0 || !!r.delta : !r.no_text;
    const wordless = /^(image|video|audio)\//.exec(r.document || '');
    return say(page, r, r.still_loading ? `is still loading: still waiting for ${r.still_loading}`
      : shows ? '' : r.status ? `shows nothing: the site answered with error ${r.status}`
      : wordless ? `is ${r.document}: there is no text in it${wordless[1] === 'image' ? ' (page.screenshot() shows it)' : ''}`
      : r.nodes && r.document ? `has no elements: it is ${r.document}, not a web page (page.read() gives its text)`
      : r.no_text ? 'shows no text now' : '');
  };
  // What each element a script saw was: its role, name, address and key (the id or form name the markup gives it), and the
  // site. For finding it again once the page has changed (`act` below). Kept from every view it takes, the last ones when
  // they are many.
  const known = new Map(); // page id → { doc, origin, whole, refs: ref → what it was }
  const REMEMBERED = 20000;
  // The scheme and host (the engine has no `URL`).
  const originOf = u => { const m = /^([a-z][a-z0-9+.-]*:\/\/[^/?#]*)/i.exec(String(u || '')); return m ? m[1].toLowerCase() : ''; };
  const originNow = async page => {
    try { return originOf((await call('page.list', {})).pages.find(p => p.page === page).url); } catch (_) { return ''; }
  };
  const remember = async (page, v, whole) => {
    // (The state token's first part is the document's: asked where it is once for each.)
    const doc = String(v.state).split('.')[0];
    let of = known.get(page);
    if (!of || of.doc !== doc) {
      const origin = await originNow(page);
      if (!of || of.origin !== origin) known.set(page, of = { origin, refs: new Map() });
      of.doc = doc;
    }
    of.whole = of.whole || whole;
    // `only`: nothing else on the page was like it. A part of a page doesn't tell.
    const like = n => JSON.stringify([n.role, n.name, n.key]);
    const alike = new Map();
    if (whole) for (const n of v.nodes) alike.set(like(n), (alike.get(like(n)) || 0) + 1);
    for (const n of v.nodes) {
      const ref = Number(n.ref);
      const before = of.refs.get(ref);
      const only = whole ? alike.get(like(n)) === 1 : !!before && before.only && before.name === n.name;
      of.refs.delete(ref);
      of.refs.set(ref, { role: n.role, name: n.name, url: n.url, key: n.key, only });
    }
    for (const ref of of.refs.keys()) {
      if (of.refs.size <= REMEMBERED) break;
      of.refs.delete(ref);
    }
  };
  // (What changed `since` a view comes as that, without keys.)
  const viewed = async (page, o) => {
    const v = why(page, await call('tree.view', { ...o, ...(o.since ? {} : { keys: true }), page }));
    if (!v.delta) await remember(page, v, !o.find && !v.truncated);
    if (!o.keys) for (const n of v.nodes) delete n.key;
    return v;
  };

  // What a call was given beside its own arguments goes to the browser whole, so that a name it has no field for is
  // said in the log (`{timeout: 5000}` for `timeout_ms`) and not dropped here. Something else than `{…}` is said here.
  const options = o => {
    if (o && typeof o === 'object' && !Array.isArray(o)) return o;
    if (o !== undefined && o !== null) rawLog(`ignored: ${text(o).slice(0, 80)} (options are an object, like {timeout_ms: 5000})`);
    return {};
  };

  // An address that gives a file: the tab shows what it did before (a new one nothing), and the script hears of the file.
  const cameAs = (page, r) => {
    const file = r.readiness && r.readiness.downloaded;
    if (file) {
      rawLog(`${page}: the address gave a file, not a page: ${file.path} (${file.error ? `it didn't come: ${file.error}`
        : file.done ? `${file.bytes} bytes` : `still coming, ${file.bytes} bytes so far`})`);
    }
    return r;
  };

  class Page {
    constructor(id) { this.id = id; }
    info() { return call('page.list', {}).then(r => r.pages.find(p => p.page === this.id)); }
    async url() { return (await this.info()).url; }
    async title() { return (await this.info()).title; }
    // `view()`, or `view({find: 'words'})`: the elements with those words.
    async view(opts) {
      const o = typeof opts === 'string' ? { find: opts } : options(opts);
      const v = await viewed(this.id, o);
      if (o.find && !v.nodes.length && !v.still_loading) {
        say(this.id, v, `has no element with ${JSON.stringify(o.find)} in its name (page.read({find}) looks in its text)`);
      }
      return alsoText(v);
    }
    // `read()`, `read('markdown')`, or `read({find: 'words', format})`: the parts with those words, as markdown by
    // default (a table's matching row stays whole; plain text splits it into cells and loses which row a cell is in).
    async read(opts) {
      const { find, max_bytes: most, ...rest } =
        typeof opts === 'string' ? (opts === 'text' || opts === 'markdown' ? { format: opts } : { find: opts }) : options(opts);
      const format = rest.format || (find ? 'markdown' : 'text');
      const r = why(this.id, await call('tree.read', {
        ...rest, page: this.id, format, ...(find ? { find } : {}),
        // `max_bytes: 0` is how scripts ask for all of it; to the protocol it is none of it.
        ...(most ? { max_bytes: most } : {}),
      }));
      if (r.blob) say(this.id, r, `has more text: read gave the first ${most} of ${r.blob.bytes} bytes (max_bytes)`);
      return r.text;
    }
    // Kinds as arguments or as one list (`extract('forms')`, `extract(['forms', 'tables'])`).
    extract(...kinds) {
      const k = kinds.flat();
      return call('tree.extract', { page: this.id, kinds: k.length ? k : undefined });
    }
    async find(role, name) {
      let nodes = await among(this, role, name);
      let node = pick(nodes, role, name, false);
      // What an action brings (the suggestions under a field, a dialog) may still be on its way.
      while (!node && Date.now() < (acted.get(this.id) || 0) + COMES_WITHIN) {
        await rawWait(100);
        nodes = await among(this, role, name);
        node = pick(nodes, role, name, false);
      }
      if (!node) {
        // What there is of that role: the next try uses one of these names, not another guess.
        const all = role ? pick(nodes, role, undefined, true).map(n => n.name).filter(Boolean) : [];
        const named = [...new Set(all)].slice(0, 8).map(n => JSON.stringify(n));
        const there = named.length ? `; ${role} names here: ${named.join(', ')}` : '';
        throw new PurowserError({ message: `no ${role || 'element'}${name === undefined ? '' : ` named "${name}"`} on the page${there}`, data: { kind: 'ref_not_found' } });
      }
      found.add(node);
      return acting(this, node);
    }
    async findAll(role, name) {
      return pick(await among(this, role, name), role, name, true).map(n => acting(this, n));
    }
    async exists(role, name) { return !!pick((await this.view({ budget_bytes: 0 })).nodes, role, name, false); }
    // A button that sends, posts, buys or deletes is held (`needs_confirmation`): check `e.data.preview`, then click
    // again with `{confirm: e.data.confirm}`.
    click(t, opts) { return call('act.click', { ...options(opts), page: this.id, target: target(t) }); }
    dblclick(t, opts) { return call('act.dblclick', { ...options(opts), page: this.id, target: target(t) }); }
    hover(t, opts) { return call('act.hover', { ...options(opts), page: this.id, target: target(t) }); }
    focus(t, opts) { return call('act.focus', { ...options(opts), page: this.id, target: target(t) }); }
    fill(t, value, opts) { return call('act.fill', { ...options(opts), page: this.id, target: target(t), value }); }
    // `{submit: true}` presses Enter after it (below).
    type(t, textValue, opts) {
      return call('act.type', { ...options(opts), page: this.id, target: t === null ? undefined : target(t), text: textValue });
    }
    // `press('Enter')`, or in an element: `press(t, 'Enter')`.
    press(...a) {
      const t = typeof a[1] === 'string' ? a.shift() : undefined;
      const [key, opts] = a;
      if (typeof key !== 'string') throw new TypeError("press: a key (`press('Enter')`), or an element and a key (`press(t, 'Enter')`)");
      return call('act.press', { ...options(opts), page: this.id, key, ...(t === undefined ? {} : { target: target(t) }) });
    }
    select(t, label, opts) { return call('act.select', { ...options(opts), page: this.id, target: target(t), label }); }
    check(t, checked, opts) { return call('act.check', { ...options(opts), page: this.id, target: target(t), checked: checked !== false }); }
    scroll(t) { return call('act.scroll', t === undefined ? { page: this.id, dy: 600 } : { page: this.id, target: target(t) }); }
    async navigate(url, opts) { return cameAs(this.id, await call('page.navigate', { ...options(opts), page: this.id, url })); }
    back() { return call('page.back', { page: this.id }); }
    forward() { return call('page.forward', { page: this.id }); }
    reload() { return call('page.reload', { page: this.id }); }
    // `waitFor('Order confirmed')`: until the page shows the words. `waitFor(500)`: a plain wait of that many ms, at
    // most 10 s (as `sleep`); a page is better waited for by what it will show.
    waitFor(textValue, opts) {
      if (typeof textValue === 'number') {
        const ms = Math.max(0, Math.min(textValue, 10000));
        rawSleep(ms);
        return Promise.resolve({ waited_ms: ms });
      }
      return call('wait.text', { ...options(opts), page: this.id, text: textValue });
    }
    waitForSelector(selector, opts) {
      return call('wait.selector', { ...options(opts), page: this.id, selector });
    }
    // Into a file in the agent's folder: `{path, width, height, …}`. `full`: the whole page. `name`: `.png` or `.jpg`.
    screenshot(opts) {
      const o = opts || {};
      const none = Object.keys(o).find(k => !PICTURE.includes(k));
      if (none) throw new TypeError(`screenshot: no option \`${none}\` (${PICTURE.slice(0, 4).join(', ')}); a picture is as wide as the window`);
      return call('page.screenshot', { page: this.id, save: true, format: /\.png$/i.test(o.name || '') ? 'png' : 'jpeg', ...o });
    }
    close() { return call('page.close', { page: this.id }); }
    // Seconds without a call before the tab sleeps; null: never on a timer.
    sleepAfter(secs) { return call('page.sleep_after', { page: this.id, secs: secs === undefined ? null : secs }); }
    awake() { return call('page.awake', { page: this.id }); }
  }

  // Errors thrown after an `await` lose the script's frame: each API call notes where the script called it, and an
  // error coming out of it reports that place.
  const traced = f => async function (...a) {
    const site = new Error();
    try {
      return await f.apply(this, a);
    } catch (e) {
      if (e instanceof Error && !e.__site) {
        try { e.stack = site.stack; e.__site = true; } catch (_) { /* frozen */ }
      }
      throw e;
    }
  };
  // An action on an element from before the page changed (a pick that loaded another page, a list drawn anew) is done on
  // the same element on the page as it is now, once, and the log says so; when it can't be told for sure, the action
  // fails as before. A node from find() is found as find() finds it. Any other (a ref, a node of a view) is known by what
  // it was when the script last saw it, or, for a ref it was given, when it first acted on that page, and is taken again
  // only on the same site, and only when exactly one element there now matches:
  // - the same role and name, and the same key when it had one (of several, the one with the same address);
  // - or, when the name changed (a list whose label counts its rows), the same role and key, shown. Not for a click
  //   (a press may send or buy, so it acts only on what is surely the same thing).
  // One that wasn't the only one of its kind when it was seen is taken by its address alone: of a list's many "Delete"
  // buttons the one that is left may be another row's.
  // A selector is taken as given.
  const look = page => page.view({ budget_bytes: 0, keys: true, peek: true }).then(v => v.nodes, () => []);
  const PRESSES = new Set(['click', 'dblclick', 'press']);
  const refOf = t => {
    if (found.has(t)) return undefined;
    try { return target(t).ref; } catch (_) { return undefined; }
  };
  for (const name of NODE_ACTIONS) {
    const act = Page.prototype[name];
    Page.prototype[name] = async function (t, ...rest) {
      if (name === 'press' && typeof rest[0] !== 'string') return act.call(this, t, ...rest);
      const ref = refOf(t);
      if (ref !== undefined && !(known.get(this.id) || {}).whole) {
        // Before anything this script does can take the page elsewhere; once, whatever comes of it.
        await look(this);
        if (!known.has(this.id)) known.set(this.id, { origin: '', refs: new Map() });
        known.get(this.id).whole = true;
      }
      try {
        const done = await act.call(this, t, ...rest);
        if (done && done.already) {
          rawLog(`${name}: the list shows that option already, so nothing was picked and the page heard no change ` +
            `(if the page should act on it, pick another option first, then this one)`);
        }
        return done;
      } catch (e) {
        if (!(e instanceof PurowserError) || e.kind !== 'ref_stale') throw e;
        let fresh;
        let how = '';
        if (found.has(t)) {
          fresh = pick(await look(this), t.role, t.name, false);
        } else {
          const page = ref !== undefined && known.get(this.id);
          const was = page && page.refs.get(ref);
          if (!was || !page.origin || await originNow(this.id) !== page.origin) throw e;
          const nodes = await look(this);
          let same = nodes.filter(n => n.role === was.role && n.name === was.name && (!was.key || n.key === was.key));
          if (!was.only && !was.url) throw e;
          if (was.url && (!was.only || same.length > 1)) same = same.filter(n => n.url === was.url);
          if (same.length === 1) {
            fresh = same[0];
          } else if (same.length === 0 && was.only && was.key && !PRESSES.has(name)) {
            const keyed = nodes.filter(n => n.role === was.role && n.key === was.key && n.state && n.state.visible);
            if (keyed.length === 1) {
              fresh = keyed[0];
              how = ` (its name was ${JSON.stringify(was.name)}; the same ${was.key.replace(':', ' ')})`;
            }
          }
        }
        if (!fresh) throw e;
        rawLog(`${name}: the page changed since ${ref === undefined ? 'that element was found' : `ref ${ref} was seen`}; ` +
          `acted on the ${fresh.role} ${JSON.stringify(fresh.name)} there now [${fresh.ref}]${how}`);
        return act.call(this, fresh, ...rest);
      }
    };
  }
  // `type(t, text, {submit: true})`: Enter once the text is in, where the keyboard is. A press of its own, after the
  // typing is over with: an Enter that fails or is held never has the text typed again.
  const typed = Page.prototype.type;
  Page.prototype.type = async function (t, textValue, opts) {
    const { submit, ...rest } = options(opts);
    const done = await typed.call(this, t, textValue, rest);
    if (!submit) return done;
    try {
      return await this.press('Enter');
    } catch (e) {
      if (e instanceof PurowserError && e.kind === 'needs_confirmation') {
        e.message += " (the text is typed already: page.press('Enter', {confirm: e.data.confirm}) sends it)";
      }
      throw e;
    }
  };
  for (const name of Object.getOwnPropertyNames(Page.prototype)) {
    if (name !== 'constructor') Page.prototype[name] = traced(Page.prototype[name]);
  }
  // `await page.url()` and `await page.url` both give the address (models write either); used as a string without
  // the await, it says so instead of printing a function.
  for (const name of ['url', 'title']) {
    const read = Page.prototype[name];
    Object.defineProperty(Page.prototype, name, {
      configurable: true,
      get() {
        const page = this;
        const f = function () { return read.call(page); };
        const misuse = () => {
          throw new TypeError(`page.${name} is read from the browser: use \`await page.${name}()\``);
        };
        f.then = (ok, bad) => read.call(page).then(ok, bad);
        f.toString = misuse;
        f[Symbol.toPrimitive] = misuse;
        return f;
      },
    });
  }

  // `browser.call` takes the protocol's methods; a tool's name (what an MCP client calls) gets the method it means.
  const TOOL_METHODS = {
    open_page: 'page.open', list_pages: 'page.list', close_page: 'page.close', navigate: 'page.navigate',
    wake_page: 'page.awake', sleep_after: 'page.sleep_after', screenshot: 'page.screenshot', dialog: 'page.dialog',
    view: 'tree.view', read: 'tree.read', extract: 'tree.extract', wait_for: 'wait.text', click: 'act.click',
    type: 'act.type', press: 'act.press', hover: 'act.hover', select: 'act.select', check: 'act.check',
    scroll: 'act.scroll', fill_form: 'act.fill_form', drag: 'act.drag', upload: 'act.upload', paste: 'act.paste',
    copy_image: 'act.copy_image', history: 'page.back', send_request: 'net.send', network: 'net.list',
    network_settings: 'net.config', replay_request: 'net.replay', intercept: 'net.intercept', resolve_request: 'net.resolve',
    block_resources: 'resources.block', save_file: 'net.save', notes: 'notes.list', request_tab: 'page.fork_request',
    request_access: 'page.access_request', ask_user_to_fill: 'act.fill_secret', ask_user_help: 'page.ask_help',
    sign_in_field: 'act.fill_credential', save_sign_in: 'credential.add', credentials: 'credential.list',
  };
  // Tools that do their work beside a script, not in one.
  const TOOLS_ALONE = ['run_script', 'read_pages', 'site_files', 'workflows', 'save_workflow', 'learn_workflow', 'run_workflow',
    'spawn_workflow', 'background_run'];
  function protocolCall(method, params) {
    if (typeof method === 'string' && !method.includes('.')) {
      const meant = TOOL_METHODS[method];
      throw new PurowserError({
        message: `browser.call takes a protocol method (like "act.click"), not a tool name: ` +
          (meant ? `"${method}" is "${meant}"`
            : TOOLS_ALONE.includes(method) ? `"${method}" is called as a tool, outside of scripts` : `"${method}" is none`) +
          `; a page's own methods are simpler (page.click(ref), page.type(ref, text), page.read(), page.view())`,
        data: { kind: 'invalid_request' },
      });
    }
    return call(method, params).then(r => netSays(method, r));
  }
  // What the network's answers don't show by themselves, in the script's log: a body that is cut, and a list with nothing to
  // read in it because HTTPS is sealed.
  let saidSealed = false;
  function netSays(method, r) {
    const body = r && r.response_body;
    if (body && body.truncated) {
      rawLog(`${method}: response_body is only the first part of ${body.size} bytes (net.save puts all of them in a file)`);
    }
    if (method === 'net.list' && !saidSealed && !(r.watching || []).length && !r.exchanges.some(e => e.decrypted)) {
      saidSealed = true;
      rawLog('net.list: HTTPS is sealed, a CONNECT line for a site at most, under the page that connected first. ' +
        "To read what a page requests from now on: browser.call('net.watch', {page}); its load too: net.capture " +
        '(both need net.config {contents: true})');
    }
    return r;
  }

  // What the script gave: `result()` called more than once gives every value, in order.
  const results = [];
  Object.defineProperties(globalThis, {
    Page: { value: Page },
    PurowserError: { value: PurowserError },
    browser: {
      value: Object.freeze({
        // `{reuse: true}`: the agent's tab already on that URL comes back instead of a new one.
        open: traced(async (url, opts) => {
          const opened = await call('page.open', { ...options(opts), ...(url === undefined ? {} : { url }) });
          return new Page(cameAs(opened.page, opened).page);
        }),
        pages: traced(async () => (await call('page.list', {})).pages.map(p => new Page(p.page))),
        page(id) {
          if (typeof id !== 'string') throw new TypeError('browser.page(id): a page id string like "p1.2" (from browser.open or browser.pages)');
          return new Page(id);
        },
        // What the script collected, into a new file in the agent's folder: `{path, bytes}`. Text as it is, anything else
        // as JSON.
        save: traced(async (name, value) => {
          const text = typeof value === 'string' ? value : JSON.stringify(value);
          if (typeof name !== 'string' || text === undefined) throw new TypeError("save: a file's name and what goes into it (`browser.save('rows.csv', text)`)");
          return call('file.save', { name, text: text.toWellFormed() });
        }),
        call: traced(protocolCall),
      }),
    },
    // (Half of a character, which a cut can leave, is no text for the host.)
    log: { value: (...parts) => rawLog(parts.map(text).join(' ').toWellFormed()) },
    assert: {
      value: (condition, message) => {
        if (!condition) throw new Error('assertion failed' + (message ? ': ' + message : ''));
      },
    },
    result: {
      value: v => {
        if (typeof v === 'function') String(v); // `page.url` without its await: says how to read it
        results.push(v === undefined ? null : v);
      },
    },
    // A plain wait, at most 10 s (a site's `Retry-After`); for the page, wait with `waitFor`.
    sleep: { value: ms => { rawSleep(Number(ms) || 0); } },
    setTimeout: { value: setTimeoutFn },
    clearTimeout: { value: clearTimeoutFn },
    __pw_result: { value: () => JSON.stringify(results.length > 1 ? results : results.length ? results[0] : null) },
  });
})();
