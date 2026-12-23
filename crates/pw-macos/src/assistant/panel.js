// The assistant's panel. A page of the browser's own, served from its own scheme.
// - Every word shown comes from the browser (strings.json); none is written here.
// - Nothing the model writes is ever turned into markup: its text is read and built into nodes by `rich.js`, whose rules
//   stand there. A link is a button that asks the browser to open it.
// - The page asks the browser for everything (what it may read, the model's answer); it holds no credential.
// - The agent itself is pi's (pi.js): its loop, its events. This file draws them.
(async () => {
  const send = (message) => {
    try {
      webkit.messageHandlers.pwAssistant.postMessage(JSON.stringify(message));
    } catch (_) {}
  };
  const el = (tag, cls, text) => {
    const node = document.createElement(tag);
    if (cls) node.className = cls;
    if (text != null) node.textContent = text;
    return node;
  };

  const boot = await (await fetch('strings.json')).json();
  const s = boot.strings;
  if (boot.accent) document.documentElement.style.setProperty('--accent', boot.accent);
  document.title = s.title;
  const panel = document.getElementById('panel');

  // ---- The panel ------------------------------------------------------------------------------------------------
  const head = el('header', 'head');
  head.append(el('h1', null, s.title));
  const modes = el('div', 'modes');
  modes.setAttribute('role', 'group');
  modes.setAttribute('aria-label', s.modes);
  // How far the assistant may go. The browser keeps the choice and enforces it; the page only offers it.
  let mode = 'ask';
  const modeButtons = [];
  for (const m of ['ask', 'agent']) {
    const b = el('button', null, s['mode_' + m]);
    b.type = 'button';
    b.dataset.mode = m;
    b.setAttribute('aria-pressed', String(m === 'ask'));
    if (m !== 'ask') b.title = s['mode_' + m + '_hint'];
    b.addEventListener('click', () => setMode(m));
    modeButtons.push(b);
    modes.append(b);
  }
  const close = el('button', 'icon', '×');
  close.type = 'button';
  close.title = s.close;
  close.setAttribute('aria-label', s.close);
  close.addEventListener('click', () => send({ kind: 'close' }));
  // The conversations: a new one, and the list of those kept (the browser keeps them in the profile).
  const fresh = el('button', 'icon', '+');
  fresh.type = 'button';
  fresh.title = s.chats_new;
  fresh.setAttribute('aria-label', s.chats_new);
  fresh.addEventListener('click', () => newChat());
  const chatsButton = el('button', 'icon list', '\u2630');
  chatsButton.type = 'button';
  chatsButton.title = s.chats;
  chatsButton.setAttribute('aria-label', s.chats);
  chatsButton.addEventListener('click', () => (chatsView.hidden ? showChats() : hideChats()));
  // What this conversation's model calls used: a card under the button, drawn from its messages when it opens.
  const usageButton = el('button', 'icon usage-button');
  usageButton.type = 'button';
  usageButton.title = s.usage;
  usageButton.setAttribute('aria-label', s.usage);
  usageButton.setAttribute('aria-expanded', 'false');
  const usageCard = el('div', 'usage-card');
  usageCard.hidden = true;
  usageCard.setAttribute('role', 'dialog');
  usageCard.setAttribute('aria-label', s.usage);
  usageButton.addEventListener('click', (e) => {
    e.stopPropagation();
    if (usageCard.hidden) showUsage();
    else hideUsage();
  });
  document.addEventListener('click', (e) => {
    if (!usageCard.hidden && !usageCard.contains(e.target)) hideUsage();
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !usageCard.hidden) hideUsage();
  });
  head.append(modes, fresh, chatsButton, usageButton, close, usageCard);

  // The sight line: what the assistant can see.
  const sight = el('section', 'sight');
  const what = el('span', 'what');
  const page = el('div', 'page');
  const site = el('div', 'site');
  sight.append(el('span', 'dot'), what, page, site);

  // The conversation.
  const talk = el('main', 'talk');
  const empty = el('div', 'empty');
  const emptyBody = el('p', null, s.empty_body);
  empty.append(el('h2', null, s.empty_title), emptyBody);
  const starters = el('ul', 'starters');
  const starterButtons = [];
  for (const key of ['starter_about', 'starter_points', 'starter_find']) {
    const b = el('button', null, s[key]);
    b.type = 'button';
    b.addEventListener('click', () => ask(s[key]));
    starterButtons.push(b);
    starters.appendChild(el('li')).append(b);
  }
  empty.append(starters);
  talk.append(empty);

  // The composer.
  const compose = el('footer', 'compose');
  const field = el('div', 'field');
  const input = el('textarea');
  input.rows = 1;
  input.placeholder = s.placeholder;
  input.setAttribute('aria-label', s.placeholder);
  const go = el('button', 'send');
  go.type = 'button';
  // Files for the next question: pictures go to the model as pictures, text files as their text. Picked with the
  // paperclip (the system's chooser), dropped on the panel, or pasted.
  const attachButton = el('button', 'attach');
  attachButton.type = 'button';
  attachButton.title = s.attach;
  attachButton.setAttribute('aria-label', s.attach);
  attachButton.innerHTML = '<svg viewBox="0 0 16 16" width="15" height="15" aria-hidden="true"><path d="M10.5 4.5 5.8 9.2a1.4 1.4 0 0 0 2 2l5-5a2.8 2.8 0 0 0-4-4l-5.2 5.2a4.2 4.2 0 0 0 6 6l4-4" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/></svg>';
  const picker = el('input');
  picker.type = 'file';
  picker.multiple = true;
  picker.hidden = true;
  attachButton.addEventListener('click', () => picker.click());
  picker.addEventListener('change', () => {
    addFiles([...picker.files]);
    picker.value = '';
  });
  field.append(attachButton, input, go, picker);
  const tray = el('div', 'tray');
  tray.hidden = true;
  // In the composer's place while there is no model: what is missing, and the way to it.
  const setup = el('section', 'setup');
  const hint = el('p', 'hint');
  const signIn = el('button', 'signin', s.sign_in);
  signIn.type = 'button';
  signIn.addEventListener('click', () => {
    signing = true;
    failed = false;
    send({ kind: 'sign_in' });
    refresh();
  });
  // Or a key for a provider that takes one: typed in the browser's bar above the page, never here.
  const useKey = el('button', 'signin key', s.key_openrouter);
  useKey.type = 'button';
  useKey.addEventListener('click', () => {
    keying = true;
    send({ kind: 'enter_key', provider: 'openrouter' });
    refresh();
  });
  setup.append(hint, signIn, useKey);
  // Under the composer while there is a model: which model answers and how hard it thinks (the user's to choose; the
  // browser keeps the choice), and, for the user's own sign-in, the way out.
  const account = el('div', 'account');
  // Which provider: those the user signed in with or gave a key for, and the way to add a key.
  const providerPick = el('select', 'provider');
  providerPick.setAttribute('aria-label', s.provider);
  providerPick.title = s.provider;
  providerPick.addEventListener('change', () => {
    if (providerPick.value === '+key') {
      providerPick.value = (modelInfo && modelInfo.provider) || '';
      keying = true;
      send({ kind: 'enter_key', provider: 'openrouter' });
      refresh();
    } else {
      send({ kind: 'choose_provider', provider: providerPick.value });
    }
  });
  const modelPick = el('select', 'model');
  modelPick.setAttribute('aria-label', s.model);
  modelPick.title = s.model;
  const effortPick = el('select', 'effort');
  effortPick.setAttribute('aria-label', s.effort);
  effortPick.title = s.effort;
  // Whether acting asks first (only what can't be taken back ever asks), or not at all.
  const approvalsPick = el('select', 'approvals');
  approvalsPick.setAttribute('aria-label', s.approvals);
  approvalsPick.title = s.approvals;
  for (const [value, label] of [['ask', s.approvals_ask], ['yolo', s.approvals_yolo]]) {
    const o = el('option', null, label);
    o.value = value;
    approvalsPick.append(o);
  }
  // Each conversation keeps its own: a new one starts with Ask First, a kept one opens with what it had (and is
  // kept again at once when it changes). YOLO is marked in its own color, so a conversation opened again shows it.
  approvalsPick.value = 'ask';
  approvalsPick.addEventListener('change', () => {
    approvalsPick.classList.toggle('yolo', approvalsPick.value === 'yolo');
    send({ kind: 'approvals', approvals: approvalsPick.value });
    saveChat();
  });
  // Always told to the browser, which enforces it (no "already so": the browser may have been left otherwise).
  function setApprovals(a) {
    const v = a === 'yolo' ? 'yolo' : 'ask';
    approvalsPick.value = v;
    approvalsPick.classList.toggle('yolo', v === 'yolo');
    send({ kind: 'approvals', approvals: v });
  }
  const signOut = el('button', 'out', s.sign_out);
  signOut.type = 'button';
  signOut.addEventListener('click', () =>
    send(modelInfo && modelInfo.provider === 'openrouter' ? { kind: 'forget_key', provider: 'openrouter' } : { kind: 'sign_out' })
  );
  account.append(providerPick, modelPick, effortPick, approvalsPick, signOut);
  // The models a provider has, as pi lists them (OpenRouter's: those that talk chat completions, as the browser
  // sends only those on).
  const modelsOf = (provider) => {
    const p = globalThis.pwPi;
    if (!p) return {};
    if (provider === 'openrouter') {
      return Object.fromEntries(Object.values(p.openrouter.models).filter((m) => m.api === 'openai-completions').map((m) => [m.id, m]));
    }
    return p.codex.models;
  };
  const LEVELS = ['off', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'];
  // The levels a model takes: those its own map names.
  const levelsOf = (m) => LEVELS.filter((l) => m && m.thinkingLevelMap && m.thinkingLevelMap[l] != null);
  const choose = () => {
    const provider = (modelInfo && modelInfo.provider) || 'chatgpt';
    const m = modelsOf(provider)[modelPick.value];
    const levels = levelsOf(m);
    const thinking = levels.includes(effortPick.value) ? effortPick.value : levels.includes('medium') ? 'medium' : levels[0] || 'medium';
    send({ kind: 'choose_model', provider, id: modelPick.value, thinking });
  };
  modelPick.addEventListener('change', choose);
  effortPick.addEventListener('change', choose);
  // The pickers as the model there is now says.
  const drawPickers = () => {
    const provider = (modelInfo && modelInfo.provider) || 'chatgpt';
    const ready = (modelInfo && modelInfo.available) || [provider];
    providerPick.replaceChildren(...ready.map((p) => {
      const o = el('option', null, s['provider_' + p] || p);
      o.value = p;
      return o;
    }));
    if (!ready.includes('openrouter')) {
      const o = el('option', null, s.key_add);
      o.value = '+key';
      providerPick.append(o);
    }
    providerPick.value = provider;
    const models = modelsOf(provider);
    const id = modelInfo && modelInfo.id;
    const list = Object.values(models).sort((a, b) => String(a.name || a.id).localeCompare(String(b.name || b.id)));
    if (id && !models[id]) list.unshift({ id, name: id });
    modelPick.replaceChildren(...list.map((m) => {
      const o = el('option', null, m.name || m.id);
      o.value = m.id;
      return o;
    }));
    modelPick.value = id || '';
    const levels = levelsOf(models[id]);
    const shown = levels.length ? levels : [modelInfo && modelInfo.thinking].filter(Boolean);
    effortPick.replaceChildren(...shown.map((l) => {
      const o = el('option', null, s['effort_' + l] || l);
      o.value = l;
      return o;
    }));
    effortPick.value = (modelInfo && modelInfo.thinking) || '';
  };
  compose.append(tray, field, setup, account);
  // The list of conversations, in the conversation's place while it is shown.
  const chatsView = el('section', 'chats');
  chatsView.hidden = true;
  panel.append(head, sight, talk, chatsView, compose);

  // ---- The agent ------------------------------------------------------------------------------------------------
  const pi = globalThis.pwPi;
  // Which model the browser set up, and the stand-in for its credential (the browser says so again when it changes).
  let modelInfo = boot.model;
  // A sign-in the user started is under way; the last one didn't work.
  let signing = false;
  let failed = false;
  // The user asked to give a key (the bar above the page asks for it).
  let keying = false;
  let agent = null;
  // The conversation: its id (its file, and the provider's cache key) and when it began. Before the agent is made.
  const newId = () => 's-' + Date.now().toString(36) + '-' + Math.random().toString(36).slice(2, 8);
  let chatId = newId();
  let chatCreated = Date.now();
  // The browser's number of the page beside the panel (0: nothing there to read), of the page the model read last
  // (null: none yet), and of what was there when it last heard that the user has left that one (`ask`).
  let beside = 0;
  let readAt = null;
  let toldAt = null;
  const wasRead = (read) => {
    readAt = read.page;
    toldAt = null;
  };
  let running = false;
  // The files for the next question (see Attachments below).
  let attached = [];
  // The answer being written: its node, its text so far, whether a redraw is due, and how long one waits.
  let answer = null;
  let written = '';
  let due = false;
  let pace = 30;
  // The lines of tool calls under way, by call, and when each started.
  const toolNotes = new Map();
  const toolStarts = new Map();
  // Steps: the tools one part of a turn uses, between two parts of the answer. One step is a line. From the second
  // on they gather in one block: a head that says what is being done (once done, what it came to), what the steps
  // touched (sites, a workflow, code, what didn't work), and how many there were, the lines themselves one click
  // away. `steps` is the part being filled; `stepOf` finds a call's part when its result comes.
  let steps = null;
  const stepOf = new Map();

  const build = () => {
    if (!pi) return null;
    const models = pi.createModels();
    let model = null;
    if (boot.scripted) {
      // A test build's browser handed a script: the model is pi's scripted provider playing it.
      const play = pi.scripted.provider({ tokensPerSecond: boot.scripted.tokens_per_second || 400 });
      models.setProvider(play.provider);
      play.setResponses(
        boot.scripted.responses.map((r) =>
          pi.scripted.message(
            r.blocks.map((b) => (b.tool ? pi.scripted.toolCall(b.tool, b.args || {}) : pi.scripted.text(b.text))),
            r.stop ? { stopReason: r.stop } : undefined
          )
        )
      );
      model = play.getModel();
    }
    // What a request to the model carries beside pi's own options, and the stand-in sent in place of a credential.
    let extra = {};
    let standIn = null;
    let thinking;
    if (!model && modelInfo && modelInfo.provider === 'chatgpt') {
      // ChatGPT: pi's API and model list. The credential is in the browser's keeping: the page has a stand-in, and
      // its requests go to the browser over this page's own scheme, which sends them on.
      const base = new URL('model/chatgpt', location.href).href;
      const browserSignedIn = {
        name: 'ChatGPT',
        login: async () => {
          throw new Error('the browser signs in');
        },
        resolve: async ({ credential }) =>
          credential && credential.key ? { auth: { apiKey: credential.key }, source: 'browser' } : undefined,
      };
      models.setProvider(
        pi.createProvider({
          id: 'openai-codex',
          name: 'ChatGPT',
          baseUrl: base,
          auth: { apiKey: browserSignedIn },
          models: Object.values(pi.codex.models),
          api: pi.codex.api(),
        })
      );
      const found = models.getModel('openai-codex', modelInfo.id);
      if (found) {
        model = { ...found, baseUrl: base };
        // A page can't open the socket pi would rather use (it can't set the headers): a streamed answer instead.
        extra = { transport: 'sse' };
        standIn = modelInfo.stand_in;
        thinking = modelInfo.thinking;
      }
    }
    if (!model && modelInfo && modelInfo.provider === 'openrouter') {
      // OpenRouter with the user's key: pi's chat-completions API and OpenRouter's models, the key in the browser's
      // keeping like ChatGPT's credential.
      const base = new URL('model/openrouter', location.href).href;
      const keyed = {
        name: 'OpenRouter',
        login: async () => {
          throw new Error('the browser keeps the key');
        },
        resolve: async ({ credential }) =>
          credential && credential.key ? { auth: { apiKey: credential.key }, source: 'browser' } : undefined,
      };
      const list = Object.values(modelsOf('openrouter'));
      models.setProvider(
        pi.createProvider({ id: 'openrouter', name: 'OpenRouter', baseUrl: base, auth: { apiKey: keyed }, models: list, api: pi.openrouter.api() })
      );
      const found = models.getModel('openrouter', modelInfo.id);
      if (found) {
        model = { ...found, baseUrl: base };
        standIn = modelInfo.stand_in;
        thinking = modelInfo.thinking;
      }
    }
    if (!model) return null;
    // Reading the page beside the panel. The page only asks the browser: whether the assistant may read, and what
    // it gets (with no credential in it), is the browser's to say. It may first ask the user, here in the panel.
    const readPage = {
      name: 'read_page',
      label: s.tool_read,
      description: 'The content of the web page the user is looking at, as Markdown.',
      parameters: { type: 'object', properties: {}, additionalProperties: false },
      execute: async () => {
        const answer = await fetch('tool/read_page', { method: 'POST' });
        if (answer.status === 403) throw new Error('The user did not allow reading this page.');
        if (!answer.ok) throw new Error('There is no page to read.');
        const read = await answer.json();
        wasRead(read);
        const head = '# ' + read.title + '\nAddress: ' + (read.url || read.site) + '\n\n';
        return {
          content: [{ type: 'text', text: head + read.text + (read.cut ? '\n\n(The page is longer: this is its beginning.)' : '') }],
          details: { bytes: read.bytes },
        };
      },
    };
    // The page's links and buttons, wherever they are, and where they go: what the main content reading leaves out.
    const pageLinks = {
      name: 'page_links',
      label: s.tool_links_read,
      description:
        "The links and buttons of the web page the user is looking at, wherever they are (header, menus, content, " +
        'footer, forms), each with where it goes. Give words to look for to get only the ones holding them.',
      parameters: {
        type: 'object',
        properties: { query: { type: 'string', description: "Words of the link's or button's text or address." } },
        additionalProperties: false,
      },
      execute: async (_id, args) => {
        const answer = await fetch('tool/page_links', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ query: (args && args.query) || '' }),
        });
        if (answer.status === 403) throw new Error('The user did not allow reading this page.');
        if (!answer.ok) throw new Error('There is no page to read.');
        const read = await answer.json();
        wasRead(read);
        const count = read.text.split('\n').filter((l) => l.startsWith('- ')).length;
        const text = 'Page: ' + read.title + ' (' + (read.url || read.site) + ')\n' + read.text;
        return { content: [{ type: 'text', text }], details: { links: count } };
      },
    };
    const made = new pi.Agent({
      // What it is told is not here: `instruct` gives it with the question.
      initialState: { model, ...(thinking ? { thinkingLevel: thinking } : {}) },
      // The conversation's id: providers that cache prompts keep one cache for its requests (OpenAI's prompt cache key).
      sessionId: chatId,
      streamFn: (m, context, options) => models.streamSimple(m, context, { ...options, ...extra }),
      ...(standIn ? { getApiKey: async () => standIn } : {}),
    });
    // One detail of the page beside the panel without reading all of it: the elements a CSS selector finds. Not in
    // the model's tool list: its code reaches it as `page.find` / `page.findAll` (run_code).
    pageQuery = {
      name: 'page_query',
      label: s.tool_read,
      description: 'The elements a CSS selector finds on the page the user is looking at.',
      parameters: {
        type: 'object',
        properties: { selector: { type: 'string' }, limit: { type: 'integer' } },
        required: ['selector'],
        additionalProperties: false,
      },
      execute: async (_id, args) => {
        const answer = await fetch('tool/page_query', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ selector: String((args && args.selector) || ''), limit: (args && args.limit) || 20 }),
        });
        if (answer.status === 403) throw new Error('The user did not allow reading this page.');
        if (!answer.ok) throw new Error('There is no page to read.');
        const read = await answer.json();
        wasRead(read);
        return { content: [{ type: 'text', text: read.text }], details: {} };
      },
    };
    // A test build may leave it out (`page_find` false), to measure what it changes.
    if (boot.page_find === false) pageQuery = null;
    pageTools = [readPage, pageLinks];
    seesImages = (model.input || []).includes('image');
    made.state.tools = toolsFor(mode);
    made.subscribe(onEvent);
    return made;
  };

  // The browser's tools (Agent and Auto mode), as the browser describes them. Each call goes to the browser, which
  // decides whether it may happen now (the mode, the user's yes) and runs it in a tab of the assistant's own.
  let pageTools = [];
  let pageQuery = null;
  // Whether the model takes images: view_image isn't offered to one that doesn't (it would be told nothing).
  let seesImages = true;
  const browserTools = (boot.tools || []).map((t) => ({
    name: t.name,
    label: t.name,
    description: t.description,
    parameters: t.inputSchema,
    execute: async (_id, args, signal) => {
      const answer = await fetch('tool/browser', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ name: t.name, arguments: args || {} }),
        signal,
      });
      const result = await answer.json();
      const content = result.content || [];
      const text = content.filter((c) => c.type === 'text').map((c) => c.text).join('\n');
      if (result.isError) throw new Error(text || 'The browser refused.');
      // A screenshot comes as an image: the model is given it as one.
      const images = content
        .filter((c) => c.type === 'image' && c.data)
        .map((c) => ({ type: 'image', data: c.data, mimeType: c.mimeType || 'image/png' }));
      return { content: [...(text ? [{ type: 'text', text }] : []), ...images], details: { tool: t.name } };
    },
  }));
  // ---- Charts, drawn here from data the model gives (never markup of the model's) ------------------------------
  const SVG = 'http://www.w3.org/2000/svg';
  const svg = (tag, attrs, text) => {
    const n = document.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attrs || {})) n.setAttribute(k, String(v));
    if (text != null) n.textContent = String(text);
    return n;
  };
  const PALETTE = ['var(--accent)', '#e8833a', '#3aa76d', '#c94f7c', '#8a6fd1', '#c9a227', '#3a9ec9', '#7f8c8d'];
  const short = (v) => {
    const n = Number(v);
    if (!isFinite(n)) return String(v);
    const a = Math.abs(n);
    return a >= 1e9 ? (n / 1e9).toFixed(1) + 'B' : a >= 1e6 ? (n / 1e6).toFixed(1) + 'M' : a >= 1e4 ? (n / 1e3).toFixed(0) + 'k' : String(Math.round(n * 100) / 100);
  };
  // A calendar of days, a column a week (as a code host shows contributions): a day's shade is its value; a day
  // with no value (null, or not given) is outlined only, so "unknown" never reads as zero.
  const drawCalendar = (spec, figure) => {
    const day = (d) => {
      const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(String(d));
      return m ? Date.UTC(+m[1], +m[2] - 1, +m[3]) : NaN;
    };
    const values = new Map();
    const labels = (spec.labels || []).slice(0, 800);
    const vals = ((spec.series || [])[0] || {}).values || [];
    labels.forEach((d, i) => {
      const t = day(d);
      if (isFinite(t) && vals[i] !== null && vals[i] !== undefined && isFinite(Number(vals[i]))) values.set(t, Number(vals[i]));
    });
    const days = labels.map(day).filter(isFinite);
    if (!days.length) throw new Error('A calendar needs labels that are dates (YYYY-MM-DD).');
    const DAY = 86400000;
    const first = Math.min(...days), last = Math.max(...days);
    const start = first - new Date(first).getUTCDay() * DAY;
    const weeks = Math.min(60, Math.floor((last - start) / DAY / 7) + 1);
    const cell = 11, gap = 2, L = 22, T = 14;
    // At its own size (a few weeks stay small), never wider than the chat; room for the key below.
    const W = Math.max(L + weeks * (cell + gap), 130), H = T + 7 * (cell + gap) + 18;
    const root = svg('svg', { viewBox: `0 0 ${W} ${H}`, width: W * 1.5, height: H * 1.5, role: 'img', 'aria-label': String(spec.title || 'calendar') });
    const top = Math.max(1, ...values.values());
    const shade = (v) => (v <= 0 ? 0 : Math.min(4, Math.ceil((v / top) * 4)));
    const months = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
    let shownMonth = -1;
    for (let w = 0; w < weeks; w++) {
      for (let d = 0; d < 7; d++) {
        const t = start + (w * 7 + d) * DAY;
        if (t < first || t > last) continue;
        const known = values.has(t);
        const x = L + w * (cell + gap), y = T + d * (cell + gap);
        const r = svg('rect', { x, y, width: cell, height: cell, rx: 2, class: known ? 'day level' + shade(values.get(t)) : 'day unknown' });
        r.append(svg('title', null, new Date(t).toISOString().slice(0, 10) + ': ' + (known ? values.get(t) : '?')));
        root.append(r);
        const month = new Date(t).getUTCMonth();
        if (d === 0 || t === first) {
          if (month !== shownMonth && new Date(t).getUTCDate() <= 7) {
            root.append(svg('text', { x, y: T - 4, class: 'tick' }, months[month]));
            shownMonth = month;
          }
        }
      }
    }
    for (const [d, name] of [[1, 'Mon'], [3, 'Wed'], [5, 'Fri']]) root.append(svg('text', { x: 0, y: T + d * (cell + gap) + 9, class: 'tick' }, name));
    // The key: unknown, then less to more.
    const ky = H - 9;
    root.append(svg('rect', { x: L, y: ky - 8, width: 9, height: 9, rx: 2, class: 'day unknown' }));
    root.append(svg('text', { x: L + 12, y: ky, class: 'legend' }, '?'));
    for (let k = 0; k <= 4; k++) root.append(svg('rect', { x: L + 30 + k * 12, y: ky - 8, width: 9, height: 9, rx: 2, class: 'day level' + k }));
    figure.append(root);
  };
  const drawChart = (spec) => {
    if (spec.type === 'calendar') {
      const figure = el('figure', 'chart calendar');
      if (spec.title) figure.append(el('figcaption', null, String(spec.title).slice(0, 120)));
      drawCalendar(spec, figure);
      const was = atBottom();
      talk.append(figure);
      follow(was);
      return figure;
    }
    const type = ['bar', 'line', 'scatter', 'pie'].includes(spec.type) ? spec.type : 'bar';
    const labels = (spec.labels || []).map(String).slice(0, 200);
    const series = (spec.series || []).slice(0, 8).map((s) => ({ name: String(s.name || ''), values: (s.values || []).slice(0, 200).map(Number) }));
    if (!series.length || !series[0].values.length) throw new Error('A chart needs at least one series with values.');
    // (The value axis' own words stand above its top mark.)
    const named = !!spec.y_label && type !== 'pie';
    const W = 340, H = named ? 234 : 220, L = 44, R = 10, T = named ? 26 : 12, B = 38;
    const figure = el('figure', 'chart');
    if (spec.title) figure.append(el('figcaption', null, String(spec.title).slice(0, 120)));
    const root = svg('svg', { viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': String(spec.title || type) });
    if (type === 'pie') {
      const values = series[0].values.map((v) => Math.max(0, v || 0));
      const total = values.reduce((a, b) => a + b, 0) || 1;
      let at = -Math.PI / 2;
      const cx = 110, cy = H / 2, r = 90;
      values.forEach((v, i) => {
        const a = (v / total) * Math.PI * 2;
        const x1 = cx + r * Math.cos(at), y1 = cy + r * Math.sin(at);
        const x2 = cx + r * Math.cos(at + a), y2 = cy + r * Math.sin(at + a);
        root.append(svg('path', { d: `M${cx},${cy} L${x1},${y1} A${r},${r} 0 ${a > Math.PI ? 1 : 0} 1 ${x2},${y2} Z`, fill: PALETTE[i % PALETTE.length], stroke: 'var(--ground)', 'stroke-width': 1.5 }));
        at += a;
        root.append(svg('rect', { x: 220, y: 20 + i * 18, width: 10, height: 10, rx: 2, fill: PALETTE[i % PALETTE.length] }));
        root.append(svg('text', { x: 236, y: 29 + i * 18, class: 'legend' }, `${labels[i] ?? i + 1} · ${Math.round((v / total) * 100)}%`));
      });
    } else {
      const all = series.flatMap((s) => s.values).filter((v) => isFinite(v));
      let lo = Math.min(0, ...all), hi = Math.max(...all);
      if (hi === lo) hi = lo + 1;
      // The axis runs between round numbers, a round step apart.
      const raw = (hi - lo) / 4;
      const ten = 10 ** Math.floor(Math.log10(raw));
      const step = [1, 2, 2.5, 5, 10].map((m) => m * ten).find((v) => v >= raw * 0.999);
      lo = Math.floor(lo / step + 1e-9) * step;
      hi = Math.ceil(hi / step - 1e-9) * step;
      const marks = Math.round((hi - lo) / step);
      const n = Math.max(...series.map((s) => s.values.length));
      const pw = W - L - R, ph = H - T - B;
      const y = (v) => T + ph - ((v - lo) / (hi - lo)) * ph;
      const x = (i) => L + (type === 'bar' ? (i + 0.5) * (pw / n) : n === 1 ? pw / 2 : (i / (n - 1)) * pw);
      for (let k = 0; k <= marks; k++) {
        const v = lo + k * step;
        root.append(svg('line', { x1: L, x2: W - R, y1: y(v), y2: y(v), class: 'grid' }));
        root.append(svg('text', { x: L - 6, y: y(v) + 3, 'text-anchor': 'end', class: 'tick' }, short(v)));
      }
      const every = Math.ceil(n / 8);
      for (let i = 0; i < n; i += every) root.append(svg('text', { x: x(i), y: H - B + 14, 'text-anchor': 'middle', class: 'tick' }, (labels[i] ?? String(i + 1)).slice(0, 10)));
      series.forEach((s, si) => {
        const color = PALETTE[si % PALETTE.length];
        if (type === 'bar') {
          const slot = pw / n, bw = Math.max(2, (slot * 0.7) / series.length);
          s.values.forEach((v, i) => {
            const top = y(Math.max(v, 0)), bottom = y(Math.min(v, 0));
            root.append(svg('rect', { x: L + i * slot + slot * 0.15 + si * bw, y: top, width: bw, height: Math.max(1, bottom - top), rx: 2, fill: color, class: 'bar' }));
          });
        } else {
          const points = s.values.map((v, i) => `${x(i)},${y(v)}`);
          if (type === 'line') root.append(svg('polyline', { points: points.join(' '), fill: 'none', stroke: color, 'stroke-width': 2, 'stroke-linejoin': 'round' }));
          s.values.forEach((v, i) => root.append(svg('circle', { cx: x(i), cy: y(v), r: type === 'scatter' ? 3.5 : 2.5, fill: color, class: 'point' })));
        }
      });
      if (series.length > 1) series.forEach((s, si) => {
        root.append(svg('rect', { x: L + si * 80, y: H - 14, width: 10, height: 10, rx: 2, fill: PALETTE[si % PALETTE.length] }));
        root.append(svg('text', { x: L + si * 80 + 14, y: H - 5, class: 'legend' }, s.name.slice(0, 12)));
      });
      if (named) root.append(svg('text', { x: 4, y: 10, class: 'axis' }, String(spec.y_label).slice(0, 30)));
    }
    figure.append(root);
    const was = atBottom();
    talk.append(figure);
    follow(was);
    return figure;
  };
  const chartTool = {
    name: 'draw_chart',
    label: s.chart_drawn,
    description: 'Draws a chart in the chat from data: bar, line, scatter, pie, or calendar (days in weekly columns, shaded by ' +
      'value, as a code host shows activity). Give labels (the x values, slice names, or for a calendar the days as YYYY-MM-DD) ' +
      'and one or more series of numbers; in a calendar a day you have no data for is null (shown as unknown, not as zero). ' +
      'The user sees it; you get back that it was drawn.',
    parameters: {
      type: 'object',
      properties: {
        type: { type: 'string', enum: ['bar', 'line', 'scatter', 'pie', 'calendar'] },
        title: { type: 'string' },
        labels: { type: 'array', items: { type: ['string', 'number'] } },
        series: { type: 'array', items: { type: 'object', properties: { name: { type: 'string' }, values: { type: 'array', items: { type: ['number', 'null'] } } }, required: ['values'] } },
        y_label: { type: 'string' },
      },
      required: ['type', 'series'],
    },
    execute: async (_id, args) => {
      drawChart(args || {});
      return { content: [{ type: 'text', text: 'Drawn in the chat.' }], details: { chart: true } };
    },
  };

  // ---- Code mode: JavaScript in a QuickJS VM whose only capability is calling the tools it is given --------
  let quickjs = null;
  const quickjsModule = () => (quickjs ||= quickjsBytes().then((b) => WebAssembly.compile(b)));
  let quickjsRaw = null;
  const quickjsBytes = () => (quickjsRaw ||= fetch('quickjs.wasm').then((r) => r.arrayBuffer()));
  // The worker a script runs in: a new one each run, ended when it is done or stopped. Where the page can't
  // start one, the script runs on this thread as before.
  let workers = true;
  const inWorker = async (code, tools, signal) => {
    let worker;
    try {
      worker = new Worker('codeworker.js');
    } catch (_) {
      workers = false;
      return null;
    }
    const wasm = await quickjsBytes();
    return new Promise((ok) => {
      const end = (run) => {
        worker.terminate();
        if (signal) signal.removeEventListener('abort', stop);
        ok(run);
      };
      const stop = () => end({ ok: false, error: { kind: 'aborted', message: 'stopped' }, output: [] });
      if (signal) {
        if (signal.aborted) return stop();
        signal.addEventListener('abort', stop);
      }
      worker.onerror = (e) => {
        e.preventDefault();
        workers = false;
        end(null);
      };
      worker.onmessage = async (e) => {
        const m = e.data;
        if (m.type === 'done') return end(m.run);
        if (m.type !== 'call') return;
        const tool = tools.find((t) => t.name === m.name);
        try {
          if (!tool) throw new Error('no tool ' + m.name);
          worker.postMessage({ type: 'result', id: m.id, value: await tool.execute(m.args) });
        } catch (err) {
          worker.postMessage({ type: 'result', id: m.id, error: String((err && err.message) || err) });
        }
      };
      worker.postMessage({ type: 'run', code, wasm, tools: tools.map((t) => ({ name: t.name, description: t.description })) });
    });
  };
  const codeTool = {
    name: 'run_code',
    label: s.code_ran,
    description: 'Runs JavaScript (the body of an async function) in a sandbox with no network and no page access of its own. ' +
      'It can call your other tools: `await tools.<name>(args)` returns the tool\'s text (JSON is parsed when it is JSON). ' +
      '`text(value)` prints; `return` a value. Use it to compute, transform data, or call tools many times in one go.' +
      (boot.page_find === false ? '' : ' For the page the user is looking at: `await page.find(css)` gives the first element a CSS selector finds and ' +
      '`await page.findAll(css, max)` up to max (20), each `{ tag, text, attrs }` (null / [] when none), only what is ' +
      'drawn. Use it for its title, meta (description, og:*), headings, or to collect repeated items (rows, list ' +
      'entries) in code; e.g. `return (await page.find(\'title\')).text`. For anything else, or when it finds nothing, ' +
      'use read_page.'),
    parameters: { type: 'object', properties: { code: { type: 'string' } }, required: ['code'] },
    execute: async (id, args, signal) => {
      const own = [...(agent ? agent.state.tools : []).filter((t) => t.name !== 'run_code'), ...(pageQuery ? [pageQuery] : [])];
      let calls = 0;
      const tools = own.map((t) => ({
        name: t.name,
        description: t.description,
        execute: async (a) => {
          calls++;
          const r = await t.execute(id + ':' + calls, a || {}, signal);
          const text = (r.content || []).filter((c) => c.type === 'text').map((c) => c.text).join('\n');
          try {
            return JSON.parse(text);
          } catch (_) {
            return text;
          }
        },
      }));
      // `page.find` / `page.findAll`, over the page_query tool.
      // A property of the global object, not a declaration: the model's code may name a variable `page` itself.
      const code = 'globalThis.page = { find: async (css) => { const r = await tools.page_query({ selector: css, limit: 1 }); ' +
        'if (r && r.error) throw new Error(r.error); return (r && r.items && r.items[0]) || null; }, ' +
        'findAll: async (css, max = 20) => { const r = await tools.page_query({ selector: css, limit: max }); ' +
        'if (r && r.error) throw new Error(r.error); return (r && r.items) || []; } };\n' + String((args && args.code) || '');
      let run = workers ? await inWorker(code, tools, signal) : null;
      const where = run ? 'worker' : 'page';
      if (!run) {
        const sandbox = new pi.codemode.InlineCodemodeSandbox({ wasm: quickjsModule(), tools });
        try {
          run = await sandbox.execute(code, signal ? { signal } : undefined);
        } finally {
          await (sandbox.close && sandbox.close());
        }
      }
      const printed = (run.output || []).filter((o) => o.type === 'text').map((o) => o.text).join('\n');
      const value = run.ok && run.value !== undefined ? 'Returned: ' + JSON.stringify(run.value) : '';
      if (!run.ok) throw new Error((printed ? printed + '\n' : '') + (run.error ? run.error.kind + ': ' + run.error.message : 'failed'));
      return { content: [{ type: 'text', text: [printed, value].filter(Boolean).join('\n') || '(no output)' }], details: { calls, where } };
    },
  };

  const toolsFor = (m) => [
    ...pageTools,
    chartTool,
    codeTool,
    ...(m === 'ask' ? [] : browserTools.filter((t) => seesImages || t.name !== 'view_image')),
  ];
  // What the model is told (the browser's words) is the conversation's first message: that is where pi takes it from,
  // and `agent.state.systemPrompt` only reads it back. Seen to before every question, so it is there however the
  // conversation came to be: a new one, one opened again (kept without it, `saveChat`; or by an earlier build, with
  // that build's words), one whose mode changed. Nothing changes while it is right: the provider's cache of the
  // conversation holds. The tools go with it; pi says what changes of them after that.
  const instruct = () => {
    const told = mode === 'ask' ? boot.prompt : boot.prompt + '\n\n' + boot.acting;
    const { messages, tools } = agent.state;
    if (messages[0] && messages[0].role === 'system' && messages[0].content === told) return;
    const toolsAdded = tools.map(({ name, description, parameters }) => ({ name, description, parameters }));
    agent.state.messages = [
      { role: 'system', content: told, toolsAdded, timestamp: Date.now() },
      ...messages.filter((m) => m.role !== 'system'),
    ];
  };
  // A tool call of the browser's, in the user's words.
  const actLine = (name, args) => {
    let url = (args && args.url) || '';
    try {
      url = new URL(url).hostname || url;
    } catch (_) {}
    return (s['act_' + name] || name).replace('{url}', url).replace('{key}', (args && args.key) || '');
  };
  function setMode(m, always) {
    if (running || (m === mode && !always)) return;
    mode = m;
    for (const b of modeButtons) b.setAttribute('aria-pressed', String(b.dataset.mode === m));
    emptyBody.textContent = m === 'ask' ? s.empty_body : s['mode_' + m + '_hint'] + '.';
    send({ kind: 'mode', mode: m });
    if (agent) agent.state.tools = toolsFor(m);
    refresh();
    // A conversation with words in it keeps its mode at once (opened again, it has it).
    if (!always) saveChat();
  }

  const atBottom = () => talk.scrollHeight - talk.scrollTop - talk.clientHeight < 40;
  const follow = (was) => {
    if (was) talk.scrollTop = talk.scrollHeight;
  };
  // The model's answers, drawn (`rich.js`). What is drawn later than its text (a diagram) keeps the end in view too.
  const rich = pwRich({
    s,
    el,
    send,
    grew: (change) => {
      const was = atBottom();
      change();
      follow(was);
    },
    // The talk's width without its padding and a drawing's own.
    room: () => (talk.clientWidth || 380) - 48,
  });
  // A talk read at its end stays at its end when the room for it changes (a smaller window, a longer question).
  // (A scroll told of once the size has changed says where the old end is, not where it was read.)
  let ended = true, size = '';
  const sized = () => talk.clientWidth + 'x' + talk.clientHeight;
  talk.addEventListener('scroll', () => { if (sized() === size) ended = atBottom(); }, { passive: true });
  new ResizeObserver(() => { size = sized(); follow(ended); }).observe(talk);
  // What the model calls of one question cost: summed from each answer's usage (the library reports input without
  // what came from the provider's cache, the cache's reads and writes apart).
  let spent = null;
  const count = (n) => (n >= 1e6 ? (n / 1e6).toFixed(1) + 'M' : n >= 1e3 ? (n / 1e3).toFixed(1) + 'k' : String(n));
  // A time as a person reads it, in its two largest units: 4.2 s, 42 s, 2 min 5 s, 1 h 3 min, 2 d 4 h, 1 w 3 d
  // (a unit that is zero left out: 2 min, not 2 min 0 s).
  const duration = (ms) => {
    const sec = ms / 1000;
    if (sec < 10) return s.unit_s.replace('{n}', sec.toFixed(1));
    let rest = Math.round(sec);
    const units = [['unit_w', 604800], ['unit_d', 86400], ['unit_h', 3600], ['unit_min', 60], ['unit_s', 1]];
    const parts = [];
    for (const [key, size] of units) {
      const n = Math.floor(rest / size);
      rest -= n * size;
      if (n > 0 || (parts.length && parts.length < 2)) parts.push([key, n]);
      if (parts.length === 2) break;
    }
    return parts.filter(([, n], i) => n > 0 || i === 0).map(([key, n]) => s[key].replace('{n}', String(n))).join(' ');
  };
  // Usage summed over model answers (`spent`'s shape).
  const emptyUsage = () => ({ requests: 0, input: 0, output: 0, cacheRead: 0, cacheWrite: 0, cost: 0, genMs: 0 });
  const addUsage = (sum, u) => {
    sum.requests += 1;
    sum.input += u.input || 0;
    sum.output += u.output || 0;
    sum.cacheRead += u.cacheRead || 0;
    sum.cacheWrite += u.cacheWrite || 0;
    sum.cost += (u.cost && u.cost.total) || 0;
  };
  // How fast the model wrote: its output tokens over the time it was writing (not the tools' time).
  const speedOf = (used) => (used && used.output && used.genMs > 0 ? used.output / (used.genMs / 1000) : 0);
  // The line under an answer: how long it took and how fast the model wrote. What it used is in the usage card.
  const tookLine = (ms, tps) => {
    let text = s.took.replace('{time}', duration(ms));
    if (tps > 0) text += ' \u00b7 ' + s.speed.replace('{n}', tps < 10 ? tps.toFixed(1) : String(Math.round(tps)));
    const line = note(text);
    line.classList.add('took');
    return line;
  };
  // The conversation's usage, summed from its kept answers.
  const usageOf = (messages) => {
    const sum = emptyUsage();
    for (const m of messages) if (m.role === 'assistant' && m.usage) addUsage(sum, m.usage);
    return sum;
  };
  function drawUsage() {
    const u = usageOf(agent ? agent.state.messages : []);
    const rows = [];
    const input = u.input + u.cacheRead + u.cacheWrite;
    if (u.requests) {
      rows.push([s.usage_requests, String(u.requests)]);
      rows.push([s.usage_input, count(input)]);
      const share = input ? Math.round((u.cacheRead / input) * 100) : 0;
      rows.push([s.usage_cached, count(u.cacheRead) + ' (' + share + '%)']);
      if (u.cacheWrite) rows.push([s.usage_written, count(u.cacheWrite)]);
      rows.push([s.usage_output, count(u.output)]);
      // A price only where the user pays per token (their own key); a subscription's calls cost nothing more.
      if (u.cost > 0 && modelInfo && modelInfo.provider === 'openrouter') {
        rows.push([s.usage_cost, '$' + (u.cost < 0.01 ? u.cost.toPrecision(2) : u.cost.toFixed(2))]);
      }
    }
    const title = el('h3', null, s.usage);
    if (!rows.length) {
      usageCard.replaceChildren(title, el('p', 'none', s.usage_none));
      return;
    }
    const table = el('dl');
    for (const [k, v] of rows) table.append(el('dt', null, k), el('dd', null, v));
    usageCard.replaceChildren(title, table, el('p', 'hint', s.usage_cache_hint));
  }
  function showUsage() {
    drawUsage();
    usageCard.hidden = false;
    usageButton.setAttribute('aria-expanded', 'true');
  }
  function hideUsage() {
    usageCard.hidden = true;
    usageButton.setAttribute('aria-expanded', 'false');
  }
  // Each question's time, by its message's timestamp: kept with the conversation.
  let tookByTurn = {};

  const note = (text) => {
    endSteps();
    const was = atBottom();
    const line = talk.appendChild(el('p', 'note', text));
    follow(was);
    return line;
  };
  // `whole`: nothing more is written to it.
  const redraw = (whole) => {
    due = false;
    if (!answer) return;
    const was = atBottom();
    const from = performance.now();
    rich.render(answer, written, whole !== true);
    // One that takes long to draw is drawn less often while it is written.
    pace = Math.max(30, 4 * (performance.now() - from));
    follow(was);
  };

  const ICONS = {
    globe: 'M8 1.5a6.5 6.5 0 1 0 0 13a6.5 6.5 0 1 0 0-13M1.5 8h13M8 1.5c-2.2 2.2-2.2 10.8 0 13M8 1.5c2.2 2.2 2.2 10.8 0 13',
    workflow: 'M2.5 2.5h4v4h-4zM9.5 9.5h4v4h-4zM4.5 6.5v3a2 2 0 0 0 2 2h3',
    code: 'M5.5 4.5L2 8l3.5 3.5M10.5 4.5L14 8l-3.5 3.5',
    chart: 'M2.5 13.5h11M4.5 11V7.5M8 11V3.5M11.5 11V8.5',
    page: 'M4 1.5h5l3 3v10H4zM9 1.5v3h3',
    warn: 'M8 2.2l6.3 11.3H1.7zM8 6.5v3.2M8 11.8v.01',
    check: 'M3.5 8.5l3 3 6-7',
  };
  const icon = (name) => {
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('viewBox', '0 0 16 16');
    svg.setAttribute('class', 'ico');
    svg.setAttribute('aria-hidden', 'true');
    const path = document.createElementNS(SVG, 'path');
    path.setAttribute('d', ICONS[name]);
    svg.append(path);
    return svg;
  };
  usageButton.append(icon('chart'));
  const hostOf = (u) => {
    try {
      return new URL(u).hostname.replace(/^www\./, '');
    } catch (_) {
      return '';
    }
  };
  // What a call touches, from its name and arguments.
  const stepFacts = (r, name, args) => {
    const urls = [args && args.url, ...((args && Array.isArray(args.urls)) ? args.urls : [])];
    for (const u of urls) {
      const h = typeof u === 'string' ? hostOf(u) : '';
      if (h && !r.sites.includes(h)) r.sites.push(h);
    }
    if (name === 'learn_workflow' || name === 'save_workflow') r.workflow = 'learned';
    else if (name === 'run_workflow' && r.workflow !== 'learned') r.workflow = 'used';
    if (name === 'run_code') r.code += 1;
    if (name === 'draw_chart') r.chart = true;
    if (name === 'read_page') r.read = true;
  };
  function stepStart(id, line, name, args) {
    if (!steps) steps = { lines: [], box: null, n: 0, sites: [], failed: 0, workflow: '', code: 0, chart: false, read: false, current: '', done: false };
    const r = steps;
    r.n += 1;
    r.current = line;
    stepFacts(r, name, args);
    stepOf.set(id, r);
    if (r.n === 1) {
      r.lines.push(line);
      talk.append(line);
      return;
    }
    if (!r.box) stepsBox(r);
    r.list.append(line);
    drawSteps(r);
  }
  function stepEnd(id, failed) {
    const r = stepOf.get(id);
    stepOf.delete(id);
    if (!r) return;
    if (failed) r.failed += 1;
    if (r.box) drawSteps(r);
  }
  // The part ends where the answer goes on, or the turn does.
  function endSteps() {
    const r = steps;
    steps = null;
    if (!r || !r.box) return;
    r.done = true;
    drawSteps(r);
  }
  function stepsBox(r) {
    const box = el('section', 'steps');
    const head = el('div', 'steps-head');
    r.mark = el('span', 'mark');
    r.title = el('span', 'title');
    head.append(r.mark, r.title);
    const card = el('div', 'steps-card');
    r.rows = el('ul', 'steps-rows');
    const toggle = el('button', 'steps-toggle');
    toggle.type = 'button';
    r.count = el('span', 'count');
    toggle.append(r.count, el('span', 'chev'));
    toggle.setAttribute('aria-expanded', 'false');
    toggle.title = s.steps_show;
    r.list = el('div', 'steps-list');
    r.list.hidden = true;
    toggle.addEventListener('click', () => {
      const open = r.list.hidden;
      r.list.hidden = !open;
      toggle.setAttribute('aria-expanded', String(open));
      toggle.title = open ? s.steps_hide : s.steps_show;
    });
    card.append(r.rows, toggle, r.list);
    box.append(head, card);
    const first = r.lines[0];
    first.before(box);
    r.list.append(first);
    r.box = box;
  }
  function drawSteps(r) {
    const was = atBottom();
    const sites = r.sites;
    let title;
    if (!r.done) title = r.current.textContent;
    else if (sites.length === 1) title = s.steps_on_site.replace('{site}', sites[0]);
    else if (sites.length > 1) title = s.steps_on_sites.replace('{n}', String(sites.length));
    else if (r.read) title = s.tool_read;
    else if (r.code) title = s.steps_ran_code;
    else title = s.steps_in_browser;
    r.title.textContent = title;
    r.box.dataset.state = r.done ? 'done' : 'running';
    r.mark.replaceChildren(r.done ? icon(r.failed ? 'warn' : 'check') : el('span', 'pulse'));
    const rows = [];
    // Once done, a single site is in the head already.
    const listed = r.done && sites.length === 1 ? [] : sites;
    for (const h of listed.slice(0, 3)) rows.push(['globe', h]);
    if (listed.length > 3) rows.push(['globe', s.steps_more_sites.replace('{n}', String(listed.length - 3))]);
    if (r.workflow) rows.push(['workflow', r.workflow === 'learned' ? s.steps_workflow_learned : s.steps_workflow_used]);
    if (r.code && (r.read || sites.length)) rows.push(['code', s.steps_ran_code]);
    if (r.chart) rows.push(['chart', s.chart_drawn]);
    if (r.failed) rows.push(['warn', r.failed === 1 ? s.steps_failed_one : s.steps_failed.replace('{n}', String(r.failed))]);
    r.rows.replaceChildren(...rows.map(([kind, text]) => {
      const row = el('li', kind === 'warn' ? 'row bad' : 'row');
      row.append(icon(kind), el('span', null, text));
      return row;
    }));
    r.rows.hidden = !rows.length;
    r.count.textContent = s.steps_count.replace('{n}', String(r.n));
    follow(was);
  }

  let writingSince = 0;
  function onEvent(event) {
    if (event.type === 'message_start' && event.message && event.message.role === 'assistant') {
      writingSince = performance.now();
    }
    if (event.type === 'message_update' && event.assistantMessageEvent.type === 'text_delta') {
      if (!answer) {
        endSteps();
        answer = talk.appendChild(el('div', 'answer'));
        written = '';
      }
      written += event.assistantMessageEvent.delta;
      // Drawn at most every 30 ms, by a timer: a frame callback never comes while the page isn't being shown.
      if (!due) {
        due = true;
        setTimeout(redraw, pace);
      }
    } else if (event.type === 'message_end') {
      // One message of the model's is whole: what follows (after a tool) is another.
      if (answer) redraw(true);
      answer = null;
      const m = event.message;
      if (spent && m && m.role === 'assistant' && m.usage) {
        addUsage(spent, m.usage);
        if (writingSince) spent.genMs += performance.now() - writingSince;
      }
      writingSince = 0;
      if (!usageCard.hidden) drawUsage();
      if (m && m.role === 'assistant' && m.stopReason === 'error') {
        note(m.errorMessage ? s.failed + ' ' + m.errorMessage : s.failed);
      }
    } else if (event.type === 'tool_execution_start') {
      // A tool call is drawn where it happens: what the assistant is doing, then what it did.
      const was = atBottom();
      const links = event.toolName === 'page_links';
      const own = event.toolName === 'run_code' || event.toolName === 'draw_chart';
      const browser = event.toolName !== 'read_page' && !links && !own;
      const text = event.toolName === 'run_code' ? s.code_running : event.toolName === 'draw_chart' ? s.chart_drawn
        : browser ? actLine(event.toolName, event.args) + '\u2026' : links ? s.tool_links_reading : s.tool_reading;
      const line = el('p', 'note', text);
      if (browser) line.dataset.act = actLine(event.toolName, event.args);
      if (own) line.dataset.own = event.toolName;
      stepStart(event.toolCallId, line, event.toolName, event.args);
      toolNotes.set(event.toolCallId, line);
      toolStarts.set(event.toolCallId, { at: performance.now(), page: event.args && event.args.page });
      follow(was);
    } else if (event.type === 'tool_execution_end') {
      // Into the browser's journal: Paw's own tools always, the browser's when they failed (their actions are
      // journaled by the browser already).
      const started = toolStarts.get(event.toolCallId);
      toolStarts.delete(event.toolCallId);
      const mine = ['read_page', 'page_links', 'run_code', 'draw_chart'].includes(event.toolName);
      if (mine || event.isError) {
        const text = event.result && event.result.content && event.result.content[0] && event.result.content[0].text;
        send({
          kind: 'tool_done',
          name: event.toolName,
          ok: !event.isError,
          ms: started ? Math.round(performance.now() - started.at) : undefined,
          page: started && typeof started.page === 'string' ? started.page : undefined,
          error: event.isError ? String(text || '') : undefined,
        });
      }
      const line = toolNotes.get(event.toolCallId);
      toolNotes.delete(event.toolCallId);
      if (line) {
        const details = (event.result && event.result.details) || {};
        const bytes = details.bytes;
        const said = event.result && event.result.content && event.result.content[0] && event.result.content[0].text;
        if (line.dataset.own && event.isError) {
          line.textContent = line.dataset.own === 'run_code' ? s.code_failed : s.chart_failed;
        } else if (details.calls != null && !event.isError) {
          if (details.where) line.dataset.where = details.where;
          line.textContent = details.calls === 1 ? s.code_ran_one : s.code_ran.replace('{n}', String(details.calls));
        } else if (details.chart) {
          line.textContent = s.chart_drawn;
        } else if (line.dataset.act) {
          line.textContent = event.isError ? line.dataset.act + ' \u00b7 ' + s.act_failed : line.dataset.act;
        } else if (!event.isError && details.links != null) {
          line.textContent = s.tool_links_read.replace('{n}', String(details.links));
        } else if (!event.isError && bytes != null) {
          line.textContent = s.tool_read + ' \u00b7 ' + s.size_kb.replace('{n}', (bytes / 1024).toFixed(1));
        } else {
          line.textContent = /no page/i.test(said || '') ? s.tool_none : s.tool_refused;
        }
      }
      stepEnd(event.toolCallId, event.isError);
    } else if (event.type === 'agent_end') {
      endSteps();
      setRunning(false);
      send({ kind: 'turn_end' });
    }
  }

  // The browser asks the user about a step of the assistant's: in Agent mode a step that changes something, in any
  // mode one that sends, posts, buys or deletes (with what would go). The answer goes to the browser; page text can't
  // give it (this card is the panel's, not the page's).
  function askStep(req) {
    const card = el('section', 'permit ask');
    card.dataset.id = String(req.id);
    card.dataset.what = req.what || s.send_title;
    card.append(el('h3', null, s.send_title));
    if (req.site) card.append(el('p', 'where', req.site));
    if (req.what) card.append(el('p', 'what', req.what));
    card.append(el('p', null, s.send_goes + (req.fields ? ' ' + s.send_fields : '')));
    if (req.fields) card.append(el('pre', 'goes', req.fields));
    const row = el('div', 'choices');
    const choices = [['once', s.send_once], ['refuse', s.send_refuse]];
    for (const [choice, label] of choices) {
      const b = el('button', choice === 'refuse' ? 'quiet' : null, label);
      b.type = 'button';
      b.dataset.choice = choice;
      b.addEventListener('click', () => answerStep(card, choice));
      row.append(b);
    }
    card.append(row);
    const was = atBottom();
    empty.remove();
    talk.append(card);
    follow(was);
  }
  function answerStep(card, choice) {
    const id = Number(card.dataset.id);
    const note = el('p', 'note', (choice === 'refuse' ? s.answered_no : s.answered_yes) + ': ' + card.dataset.what);
    card.replaceWith(note);
    send({ kind: 'answer', id, choice });
  }

  const setRunning = (on) => {
    running = on;
    for (const b of modeButtons) b.disabled = on;
    fresh.disabled = chatsButton.disabled = on;
    go.textContent = on ? '■' : '↑';
    go.title = on ? s.stop : s.send;
    go.setAttribute('aria-label', go.title);
    go.dataset.state = on ? 'stop' : 'send';
    refresh();
  };
  const refresh = () => {
    const can = !!agent;
    go.disabled = !can || (!running && !input.value.trim() && !attached.length);
    attachButton.disabled = !can || running;
    input.disabled = !can;
    for (const b of starterButtons) b.disabled = !can || running;
    field.hidden = !can;
    setup.hidden = can;
    hint.textContent = can ? '' : keying ? s.key_waiting : signing ? s.signing_in : failed ? s.sign_in_failed : s.not_set_up;
    hint.hidden = can;
    const real = can && !boot.scripted && !!modelInfo;
    account.hidden = !real;
    const keyed = real && modelInfo.provider === 'openrouter';
    signOut.textContent = keyed ? s.key_forget : s.sign_out;
    signOut.hidden = !(real && (modelInfo.signed_in || keyed));
    if (real) drawPickers();
  };

  async function ask(text) {
    const question = text.trim();
    if (!agent || running || (!question && !attached.length)) return;
    empty.remove();
    const files = attached;
    attached = [];
    drawTray();
    const bubble = el('div', 'asked');
    if (question) bubble.append(el('p', null, question));
    if (files.length) bubble.append(filesRow(files));
    talk.append(bubble);
    talk.scrollTop = talk.scrollHeight;
    input.value = '';
    setRunning(true);
    const started = performance.now();
    spent = emptyUsage();
    try {
      const images = files.filter((a) => a.kind === 'image').map((a) => ({ type: 'image', data: a.data, mimeType: a.mimeType }));
      instruct();
      // Asked somewhere else than on the page read last: the model hears of it, or it answers from the one it knows.
      // Not where: the user may not have let it read this page.
      const moved = readAt !== null && beside !== readAt && beside !== toldAt;
      if (moved) toldAt = beside;
      await agent.prompt(withFiles(question, files) + (moved ? MOVED : ''), images.length ? images : undefined);
    } catch (e) {
      note(s.failed + ' ' + String((e && e.message) || e));
    }
    // How long it took, from the question to the answer, and what its model calls used.
    const ms = performance.now() - started;
    const tps = speedOf(spent);
    tookLine(ms, tps);
    const asked = agent ? [...agent.state.messages].reverse().find((m) => m.role === 'user') : null;
    if (asked && asked.timestamp) tookByTurn[asked.timestamp] = { ms: Math.round(ms), tps: Math.round(tps * 10) / 10 };
    spent = null;
    saveChat();
    setRunning(false);
  }

  go.addEventListener('click', () => {
    if (running) {
      // The browser's questions waiting for the user are withdrawn: a no.
      for (const card of talk.querySelectorAll('.ask[data-id]')) answerStep(card, 'refuse');
      agent.abort();
      note(s.stopped);
    } else {
      ask(input.value);
    }
  });
  input.addEventListener('input', refresh);
  input.addEventListener('keydown', (e) => {
    // Enter asks; with Shift it is a new line. Never while text is being composed (an input method's Enter).
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      ask(input.value);
    }
  });

  agent = build();
  setRunning(false);

  // The browser tells the page which tab it sits beside.
  // The question "may the assistant read this page?": for a request of the model's (`id`), drawn where the
  // conversation stands, or once, the first time the assistant opens (no `id`). The answer goes to the browser,
  // which keeps it: the page decides nothing.
  const permit = (request) => {
    const card = el('section', 'permit');
    card.append(el('h3', null, s.permit_title));
    if (request.page && request.page.site) card.append(el('p', 'where', (request.page.title || request.page.site) + ' \u2014 ' + request.page.site));
    card.append(el('p', null, request.sensitive ? s.permit_sensitive : s.permit_goes));
    const row = el('div', 'choices');
    for (const [choice, label] of [['always', s.permit_always], ['once', s.permit_once], ['refuse', s.permit_refuse]]) {
      // A page that always asks has no "always".
      if (choice === 'always' && request.sensitive) continue;
      const b = el('button', choice === 'refuse' ? 'quiet' : null, label);
      b.type = 'button';
      b.dataset.choice = choice;
      b.addEventListener('click', () => {
        card.remove();
        send({ kind: 'permission', id: request.id == null ? null : request.id, choice });
      });
      row.append(b);
    }
    card.append(row);
    const was = atBottom();
    (request.id == null ? empty : talk).append(card);
    follow(was);
  };

  // ---- Attachments ----------------------------------------------------------------------------------------------
  const MAX_FILES = 6;
  const MAX_TEXT = 400 * 1024;
  const MAX_SIDE = 2048;
  const TEXT_NAMES = /\.(txt|md|markdown|csv|tsv|json|jsonl|xml|ya?ml|toml|ini|log|html?|css|js|mjs|ts|tsx|jsx|py|rs|go|java|kt|swift|c|h|cpp|hpp|rb|php|sh|sql)$/i;
  const readAs = (file, how) =>
    new Promise((ok, fail) => {
      const r = new FileReader();
      r.onload = () => ok(r.result);
      r.onerror = () => fail(r.error);
      r[how](file);
    });
  // A picture as the model gets it: at most MAX_SIDE on its longer side (a phone's photo is resized), as JPEG then.
  const picture = async (file) => {
    const url = await readAs(file, 'readAsDataURL');
    const bitmap = await createImageBitmap(file).catch(() => null);
    if (bitmap && Math.max(bitmap.width, bitmap.height) > MAX_SIDE) {
      const k = MAX_SIDE / Math.max(bitmap.width, bitmap.height);
      const canvas = document.createElement('canvas');
      canvas.width = Math.round(bitmap.width * k);
      canvas.height = Math.round(bitmap.height * k);
      canvas.getContext('2d').drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      const small = canvas.toDataURL('image/jpeg', 0.86);
      return { kind: 'image', name: file.name, mimeType: 'image/jpeg', data: small.split(',')[1], url: small };
    }
    const [head, data] = String(url).split(',');
    return { kind: 'image', name: file.name, mimeType: (head.match(/data:([^;]+)/) || [])[1] || file.type, data, url };
  };
  async function addFiles(list) {
    for (const file of list) {
      if (attached.length >= MAX_FILES) {
        note(s.attach_too_many.replace('{n}', String(MAX_FILES)));
        break;
      }
      try {
        if (/^image\/(png|jpe?g|gif|webp|heic|heif)$/i.test(file.type)) {
          attached.push(await picture(file));
        } else if ((file.type.startsWith('text/') || /json|xml|csv|yaml|javascript/.test(file.type) || TEXT_NAMES.test(file.name)) && file.size <= MAX_TEXT) {
          attached.push({ kind: 'text', name: file.name, text: await readAs(file, 'readAsText') });
        } else {
          note(s.attach_unsupported.replace('{name}', file.name));
        }
      } catch (_) {
        note(s.attach_unsupported.replace('{name}', file.name));
      }
    }
    drawTray();
    refresh();
  }
  const chip = (a, onRemove) => {
    const c = el('span', 'chip ' + a.kind);
    if (a.kind === 'image' && a.url) {
      const img = el('img');
      img.src = a.url;
      img.alt = '';
      c.append(img);
    }
    c.append(el('span', 'name', a.name));
    if (onRemove) {
      const x = el('button', 'remove', '\u00d7');
      x.type = 'button';
      x.title = s.attach_remove;
      x.setAttribute('aria-label', s.attach_remove + ' ' + a.name);
      x.addEventListener('click', onRemove);
      c.append(x);
    }
    return c;
  };
  const filesRow = (list) => {
    const row = el('div', 'files');
    row.append(...list.map((a) => chip(a)));
    return row;
  };
  function drawTray() {
    tray.replaceChildren(...attached.map((a, i) => chip(a, () => {
      attached.splice(i, 1);
      drawTray();
      refresh();
    })));
    tray.hidden = !attached.length;
  }
  // A question with its files: the text files' text after the words, in tags the model can tell apart; the
  // pictures beside it.
  const withFiles = (question, files) => {
    let text = question || s.attach_only;
    for (const a of files.filter((f) => f.kind === 'text')) {
      text += '\n\n<file name="' + a.name.replace(/"/g, "'") + '">\n' + a.text + '\n</file>';
    }
    return text;
  };
  // The browser's own line after a question, not drawn (`ask`).
  const MOVED = '\n\n[The user has left the page you read last. If this is about the page beside you now, read_page gives it.]';
  // A kept question drawn again: the files' text as a chip each.
  const FILE_BLOCK = /\n\n<file name="([^"]*)">\n[\s\S]*?\n<\/file>/g;
  panel.addEventListener('dragover', (e) => {
    if (e.dataTransfer && [...e.dataTransfer.types].includes('Files')) e.preventDefault();
  });
  panel.addEventListener('drop', (e) => {
    if (!e.dataTransfer || !e.dataTransfer.files.length) return;
    e.preventDefault();
    if (agent && !running) addFiles([...e.dataTransfer.files]);
  });
  // A pasted image: the page gets a file only when one was copied as a file. A screenshot or an image copied from a
  // page is image data on the clipboard, which the browser hands over when asked (for this paste only). Text is
  // pasted as text; an image copied from a page comes with its address as text, and the image wins over that.
  input.addEventListener('paste', (e) => {
    const list = e.clipboardData ? [...e.clipboardData.files] : [];
    if (list.length) {
      e.preventDefault();
      addFiles(list);
      return;
    }
    if (!agent || running) return;
    const text = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
    const justAddress = /^\s*(https?:\/\/|file:\/\/)\S*\s*$/.test(text);
    if (text && !justAddress) return;
    e.preventDefault();
    (async () => {
      let image = null;
      try {
        const answer = await fetch('paste/image', { method: 'POST' });
        if (answer.status === 200) image = await answer.json();
      } catch (_) {}
      if (image && image.data) {
        if (attached.length >= MAX_FILES) {
          note(s.attach_too_many.replace('{n}', String(MAX_FILES)));
        } else {
          const url = 'data:' + image.mimeType + ';base64,' + image.data;
          attached.push({ kind: 'image', name: s.attach_pasted, mimeType: image.mimeType, data: image.data, url });
          drawTray();
          refresh();
        }
      } else if (text) {
        input.setRangeText(text, input.selectionStart, input.selectionEnd, 'end');
        input.dispatchEvent(new Event('input'));
      }
    })();
  });

  // ---- Conversations ------------------------------------------------------------------------------------------
  const titleOf = (messages) => {
    const first = messages.find((m) => m.role === 'user');
    const text = first ? (typeof first.content === 'string' ? first.content : (first.content || []).filter((c) => c.type === 'text').map((c) => c.text).join(' ')) : '';
    return text.replace(/\s+/g, ' ').trim().slice(0, 90);
  };
  // Kept by the browser after each turn.
  let unsavedSaid = false;
  const saveChat = async () => {
    // What was said, not what the model was told: that is this build's, given again when it is asked something.
    const messages = agent ? agent.state.messages.filter((m) => m.role !== 'system') : [];
    if (!messages.some((m) => m.role === 'user')) return;
    let kept = false;
    try {
      const res = await fetch('sessions/' + chatId, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          title: titleOf(messages),
          created: chatCreated,
          updated: Date.now(),
          model: modelInfo && modelInfo.id,
          // How far it may go and whether acting asks first: the conversation's own, back when it is opened again.
          mode,
          approvals: approvalsPick.value,
          took: tookByTurn,
          // The page it read last: opened again, it knows whether the user is still there.
          read_at: readAt,
          messages,
        }),
      });
      kept = res.ok;
    } catch (_) {}
    // Said once, and again only after a save went through: the user knows this chat isn't being kept.
    if (!kept && !unsavedSaid) note(s.not_saved);
    unsavedSaid = !kept;
  };
  const listChats = async () => {
    try {
      return await (await fetch('sessions')).json();
    } catch (_) {
      return [];
    }
  };
  const when = (ms) => {
    const d = new Date(ms);
    const today = new Date();
    return d.toDateString() === today.toDateString()
      ? d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
      : d.toLocaleDateString([], { month: 'short', day: 'numeric' });
  };
  // A kept conversation in a list: opens with a click; its delete button (shown on hover) asks once in place
  // ("Delete"), then deletes it for good. The one open now deleted: a new conversation.
  const chatItem = (c, onOpen) => {
    const row = el('div', 'chat-row');
    row.dataset.id = c.id;
    const b = el('button', 'chat');
    b.type = 'button';
    b.append(el('span', 'title', c.title || '\u2026'), el('span', 'when', when(c.updated || 0)));
    b.addEventListener('click', () => onOpen(c.id));
    const del = el('button', 'delete');
    del.type = 'button';
    del.title = s.chat_delete;
    del.setAttribute('aria-label', s.chat_delete + ': ' + (c.title || ''));
    del.innerHTML = '<svg viewBox="0 0 16 16" width="13" height="13" aria-hidden="true"><path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/></svg>';
    const disarm = () => {
      if (!del.classList.contains('sure')) return;
      del.classList.remove('sure');
      del.title = s.chat_delete;
      del.innerHTML = del.dataset.icon;
    };
    del.dataset.icon = del.innerHTML;
    del.addEventListener('click', async (e) => {
      e.stopPropagation();
      if (running) return;
      if (!del.classList.contains('sure')) {
        del.classList.add('sure');
        del.textContent = s.chat_delete_sure;
        del.title = s.chat_delete_sure;
        return;
      }
      try {
        await fetch('sessions/' + c.id, { method: 'DELETE' });
      } catch (_) {
        return;
      }
      for (const r of document.querySelectorAll('.chat-row')) if (r.dataset.id === c.id) r.remove();
      if (c.id === chatId) newChat();
      else if (!chatsView.hidden && !chatsView.querySelector('.chat-row')) showChats();
    });
    row.addEventListener('mouseleave', disarm);
    del.addEventListener('blur', disarm);
    row.append(b, del);
    return row;
  };
  // A kept conversation drawn again: what the user asked, the answers, and a line for each tool it used.
  const drawTranscript = (messages) => {
    talk.replaceChildren();
    steps = null;
    // The question being drawn: its time and its answers' usage, for the line under it.
    let turn = null;
    const closeTurn = () => {
      // Kept as { ms, tps } (a number: the time alone). A conversation kept before the times were has none to
      // show: its messages' own times can't tell (a model's answer is stamped when it was asked for, not when it
      // came), and its usage is in the card.
      const kept = turn && turn.answered ? tookByTurn[turn.at] : null;
      const ms = typeof kept === 'number' ? kept : kept && typeof kept.ms === 'number' ? kept.ms : null;
      if (ms !== null && ms >= 0) tookLine(ms, (kept && kept.tps) || 0);
      turn = null;
    };
    for (const m of messages) {
      if (m.role === 'toolResult') {
        stepEnd(m.toolCallId, !!m.isError);
        continue;
      }
      endSteps();
      if (m.role === 'user') {
        closeTurn();
        if (m.timestamp) turn = { at: m.timestamp, answered: false };
        const raw = (typeof m.content === 'string' ? m.content : (m.content || []).filter((c) => c.type === 'text').map((c) => c.text).join('\n')).replace(MOVED, '');
        const names = [...raw.matchAll(FILE_BLOCK)].map((x) => x[1]);
        const pictures = typeof m.content === 'string' ? 0 : (m.content || []).filter((c) => c.type === 'image').length;
        const text = raw.replace(FILE_BLOCK, '').replace(s.attach_only, '').trim();
        const bubble = el('div', 'asked');
        if (text) bubble.append(el('p', null, text));
        const kept = [...names.map((name) => ({ kind: 'text', name })), ...Array.from({ length: pictures }, () => ({ kind: 'image', name: '\u{1F5BC}' }))];
        if (kept.length) bubble.append(filesRow(kept));
        if (text || kept.length) talk.append(bubble);
      } else if (m.role === 'assistant') {
        if (turn) turn.answered = true;
        for (const c of m.content || []) {
          if (c.type === 'text' && c.text) {
            endSteps();
            rich.render(talk.appendChild(el('div', 'answer')), c.text);
          } else if (c.type === 'toolCall' && c.name === 'draw_chart') {
            // A chart is drawn again from the data it was drawn from.
            stepStart(c.id, el('p', 'note', s.chart_drawn), c.name, c.arguments);
            try {
              drawChart(c.arguments || {});
            } catch (_) {}
          } else if (c.type === 'toolCall') {
            const label = c.name === 'read_page' ? s.tool_read : c.name === 'page_links' ? s.tool_links_read.replace(' \u00b7 {n}', '')
              : c.name === 'run_code' ? s.code_ran.replace(' \u00b7 {n}', '').replace('{n}', '') : actLine(c.name, c.arguments);
            stepStart(c.id, el('p', 'note', label), c.name, c.arguments);
          }
        }
      }
    }
    endSteps();
    closeTurn();
    talk.scrollTop = talk.scrollHeight;
  };
  async function openChat(id) {
    if (running) return;
    let kept;
    try {
      kept = await (await fetch('sessions/' + id)).json();
    } catch (_) {
      return;
    }
    hideChats();
    chatId = kept.id || id;
    if (agent) agent.sessionId = chatId;
    chatCreated = kept.created || Date.now();
    setMode(kept.mode === 'agent' ? 'agent' : 'ask', true);
    setApprovals(kept.approvals);
    if (agent) agent.state.messages = forModel(kept.messages || []);
    tookByTurn = kept.took && typeof kept.took === 'object' ? kept.took : {};
    readAt = kept.read_at || null;
    toldAt = null;
    hideUsage();
    drawTranscript(kept.messages || []);
  }
  // A kept conversation as the model can take it again: a picture is kept without its data, and a model refuses
  // an empty picture, so its place is taken by a line saying one was there.
  function forModel(messages) {
    return messages.map((m) => {
      if (!Array.isArray(m.content) || !m.content.some((c) => c.type === 'image' && !c.data)) return m;
      return {
        ...m,
        content: m.content.map((c) =>
          c.type === 'image' && !c.data ? { type: 'text', text: '[A picture was here. It is no longer kept: ask for it again if you need it.]' } : c),
      };
    });
  }
  function newChat() {
    if (running) return;
    hideChats();
    chatId = newId();
    if (agent) agent.sessionId = chatId;
    chatCreated = Date.now();
    tookByTurn = {};
    readAt = toldAt = null;
    hideUsage();
    setMode('ask', true);
    setApprovals('ask');
    if (agent) agent.state.messages = [];
    talk.replaceChildren(empty);
    drawRecent();
  }
  async function showChats() {
    if (running) return;
    const chats = await listChats();
    const head2 = el('div', 'chats-head');
    head2.append(el('h2', null, s.chats));
    const back = el('button', 'quiet', s.chats_back);
    back.type = 'button';
    back.addEventListener('click', hideChats);
    head2.append(back);
    const list = el('div', 'chat-list');
    if (!chats.length) list.append(el('p', 'none', s.chats_none));
    for (const c of chats) list.append(chatItem(c, openChat));
    chatsView.replaceChildren(head2, list);
    chatsView.hidden = false;
    talk.hidden = true;
    chatsButton.setAttribute('aria-pressed', 'true');
  }
  function hideChats() {
    chatsView.hidden = true;
    talk.hidden = false;
    chatsButton.setAttribute('aria-pressed', 'false');
  }
  // On an empty conversation: the latest kept ones, to go back to.
  const recent = el('div', 'recent');
  empty.append(recent);
  async function drawRecent() {
    const chats = (await listChats()).slice(0, 4);
    recent.replaceChildren();
    if (!chats.length) return;
    recent.append(el('h3', null, s.chats_recent));
    for (const c of chats) recent.append(chatItem(c, openChat));
  }
  drawRecent();

  window.pwAssistant = {
    setPage(info) {
      const has = !!(info && info.site);
      beside = (info && info.page) || 0;
      sight.dataset.state = !has ? 'none' : info.may_read ? 'reads' : 'asks';
      what.textContent = !has ? s.sight_none : info.may_read ? s.sight_reads : s.sight_asks;
      page.textContent = has ? info.title || info.site : '';
      site.textContent = has ? info.site : '';
      page.hidden = site.hidden = !has;
    },
    permission: permit,
    askStep,
    // What was said so far, briefly: each message's role, its text, the tools it called and what they gave (for the
    // browser's own checks; the page holds nothing else).
    transcript() {
      const short = (t) => (t.length > 600 ? t.slice(0, 600) + '…' : t);
      return JSON.stringify(((agent && agent.state.messages) || []).map((m) => ({
        role: m.role,
        text: short((Array.isArray(m.content) ? m.content : [{ type: 'text', text: String(m.content || '') }])
          .filter((c) => c.type === 'text').map((c) => c.text).join(' ')),
        calls: (Array.isArray(m.content) ? m.content : []).filter((c) => c.type === 'toolCall').map((c) => ({ name: c.name, args: c.arguments })),
        tool: m.toolName,
        images: (Array.isArray(m.content) ? m.content : []).filter((c) => c.type === 'image').length || undefined,
        error: m.isError || undefined,
        stop: m.stopReason,
        usage: m.usage ? { input: m.usage.input, output: m.usage.output, cacheRead: m.usage.cacheRead, cacheWrite: m.usage.cacheWrite } : undefined,
      })));
    },
    // Which model there is now (signed in, signed out, the sign-in was read), and how a sign-in the user started
    // ended. What was said so far goes on with the model there is.
    setModel(info, outcome) {
      if (outcome || info) signing = false;
      if (info) keying = false;
      failed = outcome === 'failed' && !info;
      if (!boot.scripted && JSON.stringify(info || null) !== JSON.stringify(modelInfo || null)) {
        const said = agent ? agent.state.messages : [];
        if (agent && running) agent.abort();
        modelInfo = info;
        agent = build();
        if (agent && said.length) agent.state.messages = said;
      }
      refresh();
    },
  };
  window.pwAssistant.setPage(boot.page);
  // Never answered whether the assistant may read: it says what it can do, and asks, before anything else.
  if (boot.first && boot.page && boot.page.site) permit({ id: null, page: boot.page, sensitive: false });
  send({ kind: 'ready' });
})();
