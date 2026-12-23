// What Paw's answers are drawn with: the model's Markdown, read here and built into nodes.
// - Nothing the model writes is ever turned into markup. Its text is set as text, and an element is made only for what
//   this reader knows. Few of its attributes come from the answer: a link's address (its tooltip), a list's first
//   number, a colour that was checked, and a drawing, as a picture's data.
// - A link is a button that asks the browser to open it. A picture from elsewhere is a link too: showing it would tell
//   its server that the answer was read.
// - Data in a block of its own (a chart, cards, a timeline) becomes nodes too (blocks.js).
// - Formulas become MathML nodes (math.js). A diagram's source goes to a worker that can reach nothing
//   (diagramworker.js); what comes back is shown as a picture, where nothing runs and nothing is loaded.
// - A block that didn't change is left alone while the rest is being written: what the user scrolled or opened stays.
// `s`: the panel's words. `grew(change)`: makes a change that may move the chat, and keeps its end in view. `room()`:
// how wide a drawing in the chat may be.
globalThis.pwRich = ({ s, el, send, grew, room }) => {
  // ---- Inline ---------------------------------------------------------------------------------------------------
  const WORD = /[\p{L}\p{N}_]/u;
  // How far a mark's other end is looked for, and how deep blocks may stand in each other: past that it is text.
  const FAR = 6000;
  const DEEP = 12;
  let deep = 0;
  const PUNCTUATION = /[!-/:-@[-`{-~]/;
  // The code span that begins at `i`: closed by as many backticks as opened it.
  const codeAt = (text, i) => {
    let n = 1;
    while (text[i + n] === '`') n++;
    const stop = Math.min(text.length, i + FAR);
    for (let j = i + n; j < stop; ) {
      if (text[j] !== '`') {
        j++;
        continue;
      }
      let m = 1;
      while (text[j + m] === '`') m++;
      if (m === n) return { code: text.slice(i + n, j), end: j + n };
      j += m;
    }
    return null;
  };
  // [words](address "title"), at the `[`. An address may hold one level of brackets of its own.
  const ADDRESS = /^\(\s*(?:<([^<>\n]*)>|((?:[^\s()\\]|\\.|\((?:[^\s()\\]|\\.)*\))*))(?:\s+(?:"[^"]*"|'[^']*'))?\s*\)/;
  const linkAt = (text, i) => {
    let depth = 0;
    let j = i;
    const stop = Math.min(text.length, i + FAR);
    for (; j < stop; j++) {
      const c = text[j];
      if (c === '\\') j++;
      else if (c === '`') {
        const code = codeAt(text, j);
        if (code) j = code.end - 1;
      } else if (c === '[') depth++;
      else if (c === ']' && --depth === 0) break;
    }
    if (j >= stop || text[j + 1] !== '(') return null;
    const m = ADDRESS.exec(text.slice(j + 1, j + 1 + FAR));
    return m && { words: text.slice(i + 1, j), address: m[1] ?? m[2], end: j + 1 + m[0].length };
  };
  // $…$ at `i`, or null where it is money: the signs touch what they hold (or it says plainly that it is LaTeX), no
  // word or number touches them from outside, and what they hold isn't words.
  const dollars = (text, i) => {
    if (text[i + 1] === '$') {
      const end = text.indexOf('$$', i + 2);
      return end > i + 2 ? { tex: text.slice(i + 2, end), end: end + 2, block: true } : null;
    }
    if (WORD.test(text[i - 1] || '')) return null;
    for (let j = i + 1; j < text.length; j++) {
      const c = text[j];
      if (c === '\\') j++;
      else if (c === '\n' || c === '`') return null;
      else if (c === '$') {
        const tex = text.slice(i + 1, j);
        if (!tex || WORD.test(text[j + 1] || '')) return null;
        if (/^\s|\s$/.test(tex) && !/\\[a-z]|[\^_]/i.test(tex)) return null;
        const bare = tex.replace(/\\(?:text|mathrm|operatorname|ce|pu)\{[^{}]*\}|\\[a-z]+/gi, ' ');
        const prose = /\p{L}{2,}\s+\p{L}{2,}/u.test(bare) || (!/[\\^_{}=<>+*/|]/.test(tex) && /\p{L}{2,}/u.test(tex) && /\s|\d/.test(tex));
        return prose ? null : { tex, end: j + 1 };
      }
    }
    return null;
  };
  // Characters written by name.
  const NAMED = {
    amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00a0', ndash: '–', mdash: '—', hellip: '…', middot: '·', bull: '•', times: '×', divide: '÷',
    deg: '°', plusmn: '±', le: '≤', ge: '≥', ne: '≠', asymp: '≈', euro: '€', pound: '£', yen: '¥', cent: '¢', copy: '©', reg: '®', trade: '™', larr: '←', rarr: '→',
    uarr: '↑', darr: '↓', check: '✓', shy: '\u00ad', emsp: '\u2003', ensp: '\u2002', thinsp: '\u2009', zwnj: '\u200c',
  };
  // The few tags models write into Markdown. Without attributes; anything else stays text.
  const TAGS = { b: 'strong', strong: 'strong', i: 'em', em: 'em', u: 'u', s: 's', del: 's', kbd: 'kbd', sub: 'sub', sup: 'sup', mark: 'mark', small: 'small' };
  const COLOR = /^(?:#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})|(?:rgb|hsl|hwb|lab|lch|oklab|oklch)a?\([\d.,%\s/a-z-]{3,40}\))$/i;

  // Only web addresses become links, and they open in the browser, on the user's click.
  const web = (address) => /^https?:\/\//i.test(address);
  // An address as it is shown: without a name before its host, which would read as the host.
  const shown = (address) => address.replace(/^(https?:\/\/)[^/?#]*@/i, '$1');
  // Words that read as an address are shown only where the link goes to that place: an address anywhere in them, or
  // nothing but a site's name (and no file's).
  const FILE = /\.(?:c|cpp|css|csv|dmg|docx?|gif|gz|h|html?|java|jpe?g|js|json|jsx|kt|lock|md|mov|mp[34]|pdf|php|png|pptx?|py|rb|rs|sh|svg|swift|tex|toml|tsx?|txt|webp|xlsx?|xml|ya?ml|zip)$/i;
  const honest = (words, address) => {
    const host = (x) => {
      try {
        return new URL(/^http/i.test(x) ? x : 'https://' + x).hostname.replace(/^www\./, '');
      } catch (_) {
        return null;
      }
    };
    const seen = words.replace(/\p{Default_Ignorable_Code_Point}/gu, '').normalize('NFKC');
    const said = Array.from(seen.matchAll(/(?:https?:\/\/|www\.)[^\s/?#]+/gi), (m) => m[0].replace(/[^\p{L}\p{N}]+$/u, ''));
    const site = /^[^\p{L}\p{N}]*((?:[\p{L}\p{N}-]+\.)+\p{L}{2,})(?:[:/?#]\S*)?[^\p{L}\p{N}]*$/u.exec(seen);
    if (site && !FILE.test(site[1])) said.push(site[1]);
    return said.every((x) => !x.includes('@') && host(x) === host(address));
  };
  // (A link has no other in it.)
  let within = false;
  const link = (address, ...content) => {
    if (within) return content.at(-1);
    const node = el('button', 'link');
    node.type = 'button';
    node.title = address;
    node.addEventListener('click', () => send({ kind: 'open', url: address }));
    node.append(...content);
    return node;
  };
  // An address' words, or the address where they say another.
  const said = (words, address) => {
    const node = document.createDocumentFragment();
    const outer = within;
    within = true;
    inline(node, words);
    within = outer;
    // (As they are drawn: a tag or a mark between the letters hides nothing.)
    if (!honest(node.textContent, address)) node.replaceChildren(shown(address));
    return node;
  };
  const linked = (words, address) => (web(address) ? link(address, words ? said(words, address) : shown(address)) : null);
  const codeNode = (code) => {
    const plain = /^ .*[^ ].* $/s.test(code) ? code.slice(1, -1) : code;
    const node = el('code', null, plain);
    // A colour's code shows the colour.
    if (COLOR.test(plain) && CSS.supports('color', plain)) {
      const swatch = el('i', 'swatch');
      swatch.style.backgroundColor = plain;
      node.prepend(swatch);
    }
    return node;
  };
  // What begins at `i`: { end, node } (no node: nothing is shown), or null where the character is only itself.
  // `live`: the text is still being written, so what isn't closed yet at its end is taken as closed there.
  const special = (text, i, live) => {
    const c = text[i];
    const next = text[i + 1];
    if (c === '\\') {
      if (next === '(' || next === '[') {
        const end = text.indexOf(next === '(' ? '\\)' : '\\]', i + 2);
        if (end > i + 2) return { end: end + 2, node: formula(text.slice(i + 2, end), next === '[') };
        if (end < 0 && live) return { end: text.length, node: pending(text.slice(i + 2)) };
      }
      if (next === '\n') return { end: i + 2, node: el('br') };
      return next && PUNCTUATION.test(next) ? { end: i + 2, node: next } : null;
    }
    if (c === '`') {
      const code = codeAt(text, i);
      if (code) return { end: code.end, node: codeNode(code.code) };
      return live && next && next !== '`' ? { end: text.length, node: el('code', null, text.slice(i + 1)) } : null;
    }
    if (c === '[') {
      const note = /^\[\^([\w-]{1,20})\]/.exec(text.slice(i, i + 24));
      if (note) return { end: i + note[0].length, node: el('sup', 'mark-note', note[1]) };
      const at = linkAt(text, i);
      if (!at) return null;
      const words = said(at.words, at.address);
      return { end: at.end, node: web(at.address) ? link(at.address, words) : words };
    }
    if (c === '!') {
      const at = next === '[' ? linkAt(text, i + 1) : null;
      if (!at) return null;
      return { end: at.end, node: web(at.address) ? link(at.address, icon(PICTURE), honest(at.words, at.address) && at.words || shown(at.address)) : at.words };
    }
    if (c === '<') {
      const auto = /^<(https?:\/\/[^\s<>]+)>/i.exec(text.slice(i));
      if (auto) return { end: i + auto[0].length, node: link(auto[1], shown(auto[1])) };
      const tag = /^<([a-z]{1,6})\s*(\/?)>/i.exec(text.slice(i, i + 12));
      if (!tag) return null;
      const name = tag[1].toLowerCase();
      if (name === 'br') return { end: i + tag[0].length, node: el('br') };
      if (!Object.hasOwn(TAGS, name) || tag[2]) return null;
      const from = i + tag[0].length;
      const inside = text.slice(from, from + FAR);
      const end = inside.search(new RegExp(`</${name}>`, 'i'));
      if (end < 0) return null;
      const node = el(TAGS[name]);
      inline(node, inside.slice(0, end));
      return { end: from + end + name.length + 3, node };
    }
    if (c === '&') {
      const m = /^&(?:#(\d{1,7})|#x([0-9a-f]{1,6})|([a-z]{2,6}));/i.exec(text.slice(i, i + 10));
      if (!m) return null;
      const code = m[1] ? parseInt(m[1], 10) : m[2] ? parseInt(m[2], 16) : 0;
      const char = m[3] ? NAMED[Object.hasOwn(NAMED, m[3]) ? m[3] : ''] : code > 31 && code <= 0x10ffff && !(code >= 0xd800 && code < 0xe000) ? String.fromCodePoint(code) : null;
      return char ? { end: i + m[0].length, node: char } : null;
    }
    if (c === '$') {
      const at = dollars(text, i);
      return at && { end: at.end, node: formula(at.tex, !!at.block) };
    }
    if (c === 'h' && text.startsWith('http', i) && !WORD.test(text[i - 1] || '')) {
      const m = /^https?:\/\/[^\s<>"'`|]+/.exec(text.slice(i));
      if (!m) return null;
      // A full stop or a bracket after an address belongs to the sentence, a bracket opened in it doesn't.
      let address = m[0];
      for (;;) {
        const last = address.at(-1);
        const count = (of) => address.split(of).length;
        if (/[.,;:!?*_~]/.test(last) || (last === ')' && count(')') > count('(')) || (last === ']' && count(']') > count('['))) {
          address = address.slice(0, -1);
        } else break;
      }
      return /^https?:\/\/[^/?#]/.test(address) ? { end: i + address.length, node: link(address, shown(address)) } : null;
    }
    return null;
  };
  function inline(parent, text, live) {
    if (deep > 2 * DEEP) return void parent.append(text);
    deep++;
    try {
      words(parent, text, live);
    } finally {
      deep--;
    }
  }
  function words(parent, text, live) {
    // The marks met: { node (their text), c, n (how many are left), open, close (what they may do) }.
    const marks = [];
    let plain = '';
    const flush = () => {
      if (plain) parent.append(plain);
      plain = '';
    };
    for (let i = 0; i < text.length; ) {
      const c = text[i];
      if (c === '*' || c === '_' || c === '~') {
        let n = 1;
        while (text[i + n] === c) n++;
        const before = text[i - 1] || ' ';
        const after = text[i + n] || ' ';
        const run = text.slice(i, i + n);
        i += n;
        let open = !/\s/.test(after);
        let close = !/\s/.test(before);
        if (c === '~') open = open && n === 2, close = close && n === 2;
        else if (c === '_') open = open && !WORD.test(before), close = close && !WORD.test(after);
        // A product (2*3, a*b) or a power (2**3), not emphasis.
        else if (n === 1 ? WORD.test(before) && WORD.test(after) : /\d/.test(before) && /\d/.test(after)) open = false;
        // At the end of what is written so far, it may be about to open.
        if (live && i === text.length && !close) continue;
        if (!open && !close) {
          plain += run;
          continue;
        }
        flush();
        const node = document.createTextNode(run);
        parent.append(node);
        marks.push({ node, c, n, open, close });
        continue;
      }
      const at = '\\`[!<&$h'.includes(c) ? special(text, i, live) : null;
      if (at) {
        i = at.end;
        if (typeof at.node === 'string') {
          plain += at.node;
        } else {
          flush();
          parent.append(at.node);
        }
      } else if (c === '\n') {
        plain = plain.replace(/ +$/, '');
        flush();
        parent.append(el('br'));
        i++;
      } else {
        plain += c;
        i++;
      }
    }
    flush();
    if (marks.length) pair(parent, marks, live);
  }
  // Puts what stands between two marks into its element: all that follows `from`, up to `to` (or to the end).
  const wrap = (parent, from, to, n) => {
    const node = el(from.c === '~' ? 's' : n === 2 ? 'strong' : 'em');
    for (let x = from.node.nextSibling; x && x !== (to && to.node); ) {
      const next = x.nextSibling;
      node.append(x);
      x = next;
    }
    parent.insertBefore(node, to ? to.node : null);
    for (const mark of to ? [from, to] : [from]) {
      mark.n -= n;
      if (mark.n > 0) mark.node.data = mark.c.repeat(mark.n);
      else mark.node.remove();
    }
  };
  // Each closing mark goes with the nearest one of its kind that opens; what stands between them alone is text.
  const pair = (parent, marks, live) => {
    const none = { '*': 0, _: 0, '~': 0 };
    for (let k = 0; k < marks.length; k++) {
      const to = marks[k];
      while (to.close && to.n > 0) {
        let j = k - 1;
        while (j >= none[to.c] && !(marks[j].c === to.c && marks[j].open && marks[j].n > 0)) j--;
        if (j < none[to.c]) {
          // Nothing before this one can open for a later one either.
          if (!to.open) none[to.c] = k;
          break;
        }
        wrap(parent, marks[j], to, marks[j].n > 1 && to.n > 1 ? 2 : 1);
        marks.splice(j + 1, k - j - 1);
        k = j + 1;
        for (const c in none) none[c] = Math.min(none[c], j);
      }
    }
    // Strong words still being written are strong already.
    if (!live) return;
    const last = marks.findLast((m) => m.open && m.n === 2);
    if (last) wrap(parent, last, null, 2);
  };

  // ---- Blocks ---------------------------------------------------------------------------------------------------
  const FENCE = /^( {0,3})(`{3,}|~{3,})[ \t]*([^`]*)$/;
  // (One of Paw's own blocks on a single line, as a model may write it.)
  const LINE = /^ {0,3}(`{3,}|~{3,})\s*([a-z]+)[\s:]*([[{].*[\]}])\s*\1\s*$/;
  const HEADING = /^ {0,3}(#{1,6})[ \t]+(.*?)(?:[ \t]+#+)?[ \t]*$/;
  const RULE = /^ {0,3}(?:(?:-[ \t]*){3,}|(?:\*[ \t]*){3,}|(?:_[ \t]*){3,})$/;
  const QUOTE = /^ {0,3}> ?/;
  const ITEM = /^(\s*)([-*+•]|\d{1,9}[.)])(?:[ \t]+(.*)|$)/;
  const UNDER = /^ {0,3}\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$/;
  const DETAILS = /^\s*<details(\s+open)?\s*>/i;
  const NOTE = /^\[\^([\w-]{1,20})\]:\s+/;
  const FORMULA = /^\s*(\$\$|\\\[|\\begin\{(equation|align|aligned|alignat|gather|gathered|split|multline|cases|array|[pbBvV]?matrix)(\*?)\})/;
  const indent = (line) => {
    let n = 0;
    for (const c of line) {
      if (c === ' ') n++;
      else if (c === '\t') n += 4 - (n % 4);
      else break;
    }
    return n;
  };
  const outdent = (line, by) => {
    let n = 0;
    let i = 0;
    for (; i < line.length && n < by && (line[i] === ' ' || line[i] === '\t'); i++) n += line[i] === '\t' ? 4 - (n % 4) : 1;
    return ' '.repeat(Math.max(0, n - by)) + line.slice(i);
  };
  // A table row's cells. A bar that is escaped or stands in code is no border.
  const cells = (line) => {
    let t = line.trim();
    if (t.startsWith('|')) t = t.slice(1);
    const out = [];
    let cell = '';
    for (let i = 0; i < t.length; i++) {
      if (t[i] === '\\' && t[i + 1] === '|') {
        cell += '|';
        i++;
      } else if (t[i] === '`' && codeAt(t, i)) {
        const { end } = codeAt(t, i);
        cell += t.slice(i, end);
        i = end - 1;
      } else if (t[i] === '|') {
        out.push(cell.trim());
        cell = '';
      } else {
        cell += t[i];
      }
    }
    if (cell.trim()) out.push(cell.trim());
    return out;
  };
  const tableAt = (lines, i) => lines[i].includes('|') && i + 1 < lines.length && UNDER.test(lines[i + 1]) &&
    cells(lines[i]).length === cells(lines[i + 1]).length;
  // Whether line `i` begins something other than a paragraph.
  const begins = (lines, i) => {
    const line = lines[i];
    return FENCE.test(line) || HEADING.test(line) || RULE.test(line) || QUOTE.test(line) || /^\s*(?:[-*+•]|\d{1,9}[.)])[ \t]+\S/.test(line) ||
      DETAILS.test(line) || FORMULA.test(line) || NOTE.test(line) || tableAt(lines, i);
  };
  // The text's blocks, in order: { kind, src, from, to (its lines), … }. `open`: its end hasn't been written yet.
  const split = (text, live) => {
    const lines = text.replace(/\r\n?/g, '\n').split('\n');
    const out = [];
    let i = 0;
    const put = (kind, to, more) => {
      out.push({ kind, src: lines.slice(i, to).join('\n'), from: i, to, ...more });
      i = to;
    };
    const until = (from, test) => {
      for (let j = from; j < lines.length; j++) if (test(lines[j], j)) return j;
      return -1;
    };
    while (i < lines.length) {
      const line = lines[i];
      let m;
      if (!line.trim()) {
        i++;
      } else if ((m = LINE.exec(line)) && OWN.has(m[2])) {
        put('fence', i + 1, { info: m[2], body: m[3], open: false });
      } else if ((m = FENCE.exec(line))) {
        const [, pad, mark, info] = m;
        const shut = new RegExp(`^ {0,3}\\${mark[0]}{${mark.length},}[ \\t]*$`);
        const end = until(i + 1, (l) => shut.test(l));
        const body = lines.slice(i + 1, end < 0 ? lines.length : end).map((l) => outdent(l, pad.length)).join('\n');
        put('fence', end < 0 ? lines.length : end + 1, { info: info.trim(), body, open: end < 0 });
      } else if ((m = HEADING.exec(line))) {
        put('heading', i + 1, { level: m[1].length, text: m[2] });
      } else if (RULE.test(line)) {
        put('rule', i + 1);
      } else if ((m = FORMULA.exec(line)) && formulaBlock(m)) {
        // (Taken by `formulaBlock`.)
      } else if (QUOTE.test(line)) {
        let end = i + 1;
        while (end < lines.length && lines[end].trim() && (QUOTE.test(lines[end]) || !begins(lines, end))) end++;
        put('quote', end, { text: lines.slice(i, end).map((l) => l.replace(QUOTE, '')).join('\n') });
      } else if (DETAILS.test(line)) {
        let depth = 0;
        const end = until(i, (l) => {
          depth += (l.match(/<details\b/gi) || []).length - (l.match(/<\/details>/gi) || []).length;
          return depth <= 0;
        });
        const all = lines.slice(i, end < 0 ? lines.length : end + 1).join('\n').replace(DETAILS, '').replace(/<\/details>\s*$/i, '');
        const head = /^\s*<summary>([\s\S]*?)(?:<\/summary>|$)/i.exec(all);
        put('details', end < 0 ? lines.length : end + 1, {
          summary: head ? head[1].trim() : '', text: head ? all.slice(head[0].length) : all, unfolded: /^\s*<details\s+open/i.test(line), open: end < 0,
        });
      } else if (tableAt(lines, i)) {
        let end = i + 2;
        while (end < lines.length && lines[end].trim() && lines[end].includes('|')) end++;
        put('table', end, { rows: [lines[i], ...lines.slice(i + 2, end)].map(cells), under: cells(lines[i + 1]) });
      } else if (live && /^\s*\|/.test(line) && (i + 1 >= lines.length || (i + 2 >= lines.length && /^[\s|:-]*$/.test(lines[i + 1])))) {
        // A table's first line, being written.
        put('table', lines.length, { rows: [cells(line)], under: [], open: true });
      } else if ((m = ITEM.exec(line)) && (m[3] || !m[1])) {
        listBlock(m);
      } else if ((m = NOTE.exec(line))) {
        put('note', i + 1, { mark: m[1], text: line.slice(m[0].length) });
      } else {
        let end = i + 1;
        while (end < lines.length && lines[end].trim() && !/^ {0,3}=+\s*$/.test(lines[end]) && !begins(lines, end)) end++;
        if (end < lines.length && /^ {0,3}=+\s*$/.test(lines[end])) put('heading', end + 1, { level: 1, text: lines.slice(i, end).join(' ') });
        else put('text', end, { text: lines.slice(i, end).map((l) => l.trimStart()).join('\n') });
      }
    }
    return out;

    // A formula with lines of its own: $$…$$, \[…\], or a LaTeX environment. False: it is part of a sentence.
    function formulaBlock(m) {
      const line = lines[i];
      if (m[2]) {
        const shut = `\\end{${m[2]}${m[3]}}`;
        const end = until(i, (l) => l.includes(shut));
        if (end < 0 && !live) return false;
        put('formula', end < 0 ? lines.length : end + 1, { tex: lines.slice(i, end < 0 ? lines.length : end + 1).join('\n').trim(), open: end < 0 });
        return true;
      }
      const shut = m[1] === '$$' ? '$$' : '\\]';
      const first = line.slice(m[0].length);
      const at = first.indexOf(shut);
      if (at >= 0) {
        const after = first.slice(at + 2).trim();
        if (after && !/^[.,;:]$/.test(after)) return false;
        put('formula', i + 1, { tex: first.slice(0, at), after });
        return true;
      }
      const end = until(i + 1, (l) => l.includes(shut));
      if (end < 0 && !live) return false;
      const last = end < 0 ? '' : lines[end].slice(0, lines[end].indexOf(shut));
      const tex = [first, ...lines.slice(i + 1, end < 0 ? lines.length : end), last].join('\n');
      put('formula', end < 0 ? lines.length : end + 1, { tex, open: end < 0 });
      return true;
    }

    function listBlock(m) {
      const base = indent(lines[i]);
      const ordered = /\d/.test(m[2]);
      const items = [];
      let end = i;
      let blank = false;
      let hold = 0;
      for (let j = i; j < lines.length; j++) {
        const l = lines[j];
        if (!l.trim()) {
          blank = true;
          continue;
        }
        const inside = j > i && indent(l) >= base + 2;
        const item = inside || RULE.test(l) ? null : ITEM.exec(l);
        if (item) {
          if (/\d/.test(item[2]) !== ordered) break;
          hold = indent(l) + item[2].length + 1;
          items.push({ number: parseInt(item[2], 10), lines: [item[3] || ''] });
        } else if (inside) {
          if (blank) items.at(-1).lines.push('');
          items.at(-1).lines.push(outdent(l, hold));
        } else {
          // Text after an empty line, or something else that begins: the list has ended.
          if (blank || begins(lines, j)) break;
          items.at(-1).lines.push(l.trimStart());
        }
        blank = false;
        end = j + 1;
      }
      put('list', end, { ordered, items: items.map((x) => ({ number: x.number, text: x.lines.join('\n') })) });
    }
  };

  // ---- Buttons on a block ---------------------------------------------------------------------------------------
  const copyButton = (text) => {
    const b = el('button', 'tool copy', s.rich_copy);
    b.type = 'button';
    let timer = 0;
    b.addEventListener('click', () => {
      send({ kind: 'copy', text: text() });
      b.textContent = s.rich_copied;
      clearTimeout(timer);
      timer = setTimeout(() => (b.textContent = s.rich_copy), 1600);
    });
    return b;
  };

  // ---- Libraries, each fetched from the browser with the first block that needs it --------------------------------
  // By file: the changes that wait for it, or null once it is there.
  const libraries = new Map();
  const using = (src, change) => {
    const waiting = libraries.get(src);
    if (waiting === null) return void change();
    if (waiting) return void waiting.push(change);
    const changes = [change];
    libraries.set(src, changes);
    const node = el('script');
    node.src = src;
    node.onload = () => {
      libraries.set(src, null);
      grew(() => changes.forEach((f) => f()));
    };
    node.onerror = () => libraries.delete(src);
    document.head.append(node);
  };

  // ---- Formulas ---------------------------------------------------------------------------------------------------
  // LaTeX as MathML nodes. `trust` stays off: nothing in a formula may point anywhere. What can't be read shows its
  // source.
  const MOST_FORMULA = 4000;
  // What was drawn already, by its source: an answer that is being written is drawn many times.
  const remember = (map, key, value) => {
    if (map.size >= 200) map.delete(map.keys().next().value);
    map.set(key, value);
  };
  const formulas = new Map();
  const pending = (text) => el('span', 'being-written', text);
  function formula(tex, block) {
    const source = tex.trim();
    const node = el('span', block ? 'formula wide' : 'formula');
    const plain = () => {
      node.textContent = source;
      node.classList.add('undrawn');
      node.title = s.rich_undrawn;
    };
    const key = (block ? 'b' : 'i') + source;
    const set = () => {
      const kept = formulas.get(key);
      if (kept === null) return;
      node.classList.remove('undrawn');
      node.removeAttribute('title');
      if (kept) return node.replaceChildren(kept.cloneNode(true));
      try {
        temml.render(source, node, { displayMode: !!block, throwOnError: true, trust: false, maxSize: [30, 300] });
        remember(formulas, key, node.firstChild.cloneNode(true));
      } catch (_) {
        remember(formulas, key, null);
        plain();
      }
    };
    plain();
    if (source.length <= MOST_FORMULA) using('math.js', set);
    return node;
  }

  // ---- Diagrams, and drawings the model writes as SVG ----------------------------------------------------------------
  // One worker draws them, one after another; it is ended when a drawing takes too long, and when there was nothing to
  // draw for a while.
  const MOST_DRAWING = 20000;
  const SLOW = 8000;
  const IDLE = 60000;
  const dark = matchMedia('(prefers-color-scheme: dark)');
  const results = new Map();
  const queue = [];
  let worker = null;
  let busy = null;
  let rest = 0;
  const endWorker = () => {
    if (worker) worker.terminate();
    worker = null;
  };
  const nextDiagram = () => {
    if (busy) return;
    clearTimeout(rest);
    if (!queue.length) {
      rest = setTimeout(endWorker, IDLE);
      return;
    }
    busy = queue.shift();
    const done = (result, ended) => {
      if (!busy) return;
      clearTimeout(busy.timer);
      const { key, ok } = busy;
      busy = null;
      if (ended) endWorker();
      else remember(results, key, result);
      ok(result);
      nextDiagram();
    };
    try {
      if (!worker) worker = new Worker('diagramworker.js');
    } catch (_) {
      return done({ error: '' });
    }
    worker.onmessage = (e) => done(e.data);
    worker.onerror = (e) => {
      e.preventDefault();
      done({ error: '' }, true);
    };
    busy.timer = setTimeout(() => done({ error: '' }, true), SLOW);
    worker.postMessage(busy.ask);
  };
  const diagramOf = (source) => {
    const ask = { source, width: room(), dark: dark.matches };
    const key = JSON.stringify(ask);
    if (results.has(key)) return results.get(key);
    return new Promise((ok) => {
      queue.push({ key, ask, ok });
      nextDiagram();
    });
  };
  // Drawings are shown as pictures: in one, no script runs and nothing is loaded.
  const picture = (svg, name, width, least) => {
    const image = new Image();
    image.alt = name;
    if (width) {
      // At its own size, smaller where that makes it fit and it can still be read; what is wider scrolls sideways. Told
      // as limits: the chat gets narrower when its scroll bar appears.
      image.style.width = width + 'px';
      image.style.maxWidth = '100%';
      image.style.minWidth = Math.round(width * least) + 'px';
    }
    image.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
    return image;
  };
  // A figure that shows a drawing, or the source it was drawn from. A block that is drawn again (more of a list was
  // written) takes over the figures it had: what is shown neither blinks nor closes.
  let had = new Map();
  const figures = new WeakMap();
  const drawing = (kind, source, name, draw) => {
    const key = kind + source;
    const kept = had.get(key);
    if (kept) {
      had.delete(key);
      return kept;
    }
    const figure = el('figure', 'drawing ' + kind);
    figures.set(figure, key);
    const stage = el('div', 'stage');
    const tools = el('div', 'tools');
    const toggle = el('button', 'tool', s.rich_source);
    toggle.type = 'button';
    toggle.setAttribute('aria-pressed', 'false');
    tools.append(toggle, copyButton(() => source));
    figure.append(stage, tools);
    const text = () => {
      const pre = el('pre');
      pre.append(el('code', null, source));
      return pre;
    };
    let shown = null;
    const failed = (why) => {
      figure.classList.add('undrawn');
      figure.classList.remove('waiting');
      toggle.hidden = true;
      stage.replaceChildren(el('p', 'why', s.rich_undrawn + (why ? ' ' + why : '')), text());
    };
    const show = (node) => {
      shown = node;
      figure.classList.remove('waiting');
      if (toggle.getAttribute('aria-pressed') !== 'true') stage.replaceChildren(node);
    };
    toggle.addEventListener('click', () => {
      const on = toggle.getAttribute('aria-pressed') !== 'true';
      toggle.setAttribute('aria-pressed', String(on));
      toggle.textContent = on ? s.rich_drawing : s.rich_source;
      grew(() => stage.replaceChildren(on ? text() : shown || name));
    });
    figure.classList.add('waiting');
    stage.append(el('p', 'why', name + '…'));
    draw(show, failed);
    return figure;
  };
  // How each diagram is asked for again, in the other look.
  const again = new WeakMap();
  const diagram = (source) => {
    let ask;
    const figure = drawing('diagram', source, s.rich_diagram, (show, failed) => {
      const put = (r) => {
        if (r.svg) show(picture(r.svg, s.rich_diagram, r.width, r.least));
        else failed(String(r.error || '').split('\n')[0].slice(0, 200));
      };
      ask = () => {
        const r = source.length > MOST_DRAWING ? { error: '' } : diagramOf(source);
        if (r.then) r.then((x) => grew(() => put(x)));
        else put(r);
      };
      ask();
    });
    if (ask) again.set(figure, ask);
    return figure;
  };
  dark.addEventListener('change', () => {
    for (const figure of document.querySelectorAll('.diagram')) again.get(figure)?.();
  });
  // (Not one that makes copies of its copies, or defines words of its own: a few lines of that could keep the panel
  // busy for good.)
  const endless = (source) => /<!(?:doctype|entity)/i.test(source) || (source.match(/<use\b/gi) || []).length > 12;
  const sketch = (source) => drawing('sketch', source, s.rich_picture, (show, failed) => {
    if (source.length > MOST_DRAWING || endless(source)) return failed('');
    const svg = /<svg\b[^>]*\sxmlns\s*=/i.test(source) ? source : source.replace(/<svg\b/i, '<svg xmlns="http://www.w3.org/2000/svg"');
    const image = picture(svg, s.rich_picture);
    image.addEventListener('error', () => grew(() => failed('')));
    image.addEventListener('load', () => grew(() => show(image)));
  });

  // ---- Code -----------------------------------------------------------------------------------------------------
  const LANGUAGES = {
    js: 'JavaScript', javascript: 'JavaScript', mjs: 'JavaScript', jsx: 'JSX', ts: 'TypeScript', typescript: 'TypeScript', tsx: 'TSX', py: 'Python',
    python: 'Python', rs: 'Rust', rust: 'Rust', sh: 'Shell', bash: 'Shell', zsh: 'Shell', shell: 'Shell', console: 'Shell', html: 'HTML', xml: 'XML', css: 'CSS', scss: 'SCSS',
    json: 'JSON', jsonc: 'JSON', yaml: 'YAML', yml: 'YAML', toml: 'TOML', ini: 'INI', sql: 'SQL', swift: 'Swift', go: 'Go', java: 'Java', kotlin: 'Kotlin', kt: 'Kotlin',
    c: 'C', cpp: 'C++', 'c++': 'C++', cs: 'C#', csharp: 'C#', rb: 'Ruby', ruby: 'Ruby', php: 'PHP', lua: 'Lua', r: 'R', md: 'Markdown', markdown: 'Markdown', diff: 'Diff',
    patch: 'Diff', dockerfile: 'Dockerfile', graphql: 'GraphQL', tex: 'LaTeX', latex: 'LaTeX', csv: 'CSV', http: 'HTTP', makefile: 'Makefile', powershell: 'PowerShell',
  };
  // The colours: the library's tokens, each a span with the kind of thing it is.
  const TOKENS = [
    [/^(?:keyword|literal|operator|variable\.language|selector-(?:pseudo|tag)|template-tag|built_in|tag|name|section|meta\.keyword)/, 'key'],
    [/^(?:string|regexp|char|meta\.string|link|code|formula|quote)/, 'string'],
    [/^(?:number|symbol|bullet)/, 'number'],
    [/^(?:comment|doctag|meta)/, 'comment'],
    [/^(?:title|attr|attribute|property|selector-(?:class|id|attr)|type|class|function)/, 'name'],
    [/^addition/, 'added'],
    [/^deletion/, 'removed'],
  ];
  const MOST_CODE = 60000;
  const colour = (code, text, name) => {
    const language = name && pwCode.getLanguage(name) && name;
    if (!language || text.length > MOST_CODE) return;
    const paint = (parent, node) => {
      for (const child of node.children) {
        if (typeof child === 'string') {
          parent.append(child);
          continue;
        }
        const kind = TOKENS.find(([test]) => test.test(child.scope || ''));
        paint(kind ? parent.appendChild(el('span', kind[1])) : parent, child);
      }
    };
    const painted = document.createDocumentFragment();
    paint(painted, pwCode.highlight(text, { language, ignoreIllegals: true })._emitter.rootNode);
    if (painted.textContent === text) code.replaceChildren(painted);
  };
  const codeBlock = (info, text, open) => {
    const name = info.split(/[\s{:,]/)[0].toLowerCase();
    const figure = el('figure', 'code');
    const head = el('div', 'code-head');
    head.append(el('span', 'language', Object.hasOwn(LANGUAGES, name) ? LANGUAGES[name] : name.slice(0, 24)), copyButton(() => text));
    const pre = el('pre');
    const code = pre.appendChild(el('code', null, text));
    figure.append(head, pre);
    // Colours come once it is whole, and only to a language there is something to say about.
    if (!open && name && !/^(?:text|txt|plain|plaintext|output|log|csv|tsv)$/.test(name)) {
      using('highlight.js', () => colour(code, text, name));
    }
    return figure;
  };
  // Data in a block of its own (blocks.js). Of a list that is being written, what is whole of it is shown.
  const blocks = pwBlocks({ s, el, inline, linked, copyButton, grew });
  const OWN = new Set(['chart', 'stats', 'cards', 'timeline', 'progress', 'proscons']);
  const own = (name, source) => {
    try {
      return blocks[name](blocks.read(source));
    } catch (e) {
      return drawing(name, source, '', (_, failed) => failed(String((e && e.message) || '').slice(0, 200)));
    }
  };
  // The word after a fence, and what stands between it and the other one. (The data of a block of Paw's own may begin on
  // the fence's line.)
  const between = ({ info, body }) => {
    const name = info.split(/[\s{[:,]/)[0].toLowerCase();
    const begun = OWN.has(name) && /^[\s:]*([[{][\s\S]*)$/.exec(info.slice(name.length));
    return { name, body: begun ? begun[1] + '\n' + body : body };
  };
  // A block between fences: what is drawn, by the word after them; anything else is code.
  const FENCED = { mermaid: diagram, svg: sketch };
  const fenced = ({ info, body: written, open }) => {
    const { name, body } = between({ info, body: written });
    if (name === 'math') {
      const node = el('div', 'formula-line');
      node.append(open ? pending(body) : formula(body, true));
      return node;
    }
    if (!(OWN.has(name) || Object.hasOwn(FENCED, name)) || !body.trim()) return codeBlock(info, body, open);
    if (!open) return OWN.has(name) ? own(name, body) : FENCED[name](body);
    // Being written: that something is coming, not its source.
    try {
      const some = OWN.has(name) && blocks.soFar(body);
      if (some) return blocks[name](some);
    } catch (_) {}
    const node = el('figure', 'drawing waiting');
    node.append(el('p', 'why', ({ mermaid: s.rich_diagram, chart: s.rich_chart }[name] || s.rich_picture) + '…'));
    return node;
  };

  // ---- Tables ---------------------------------------------------------------------------------------------------
  const NUMBER = /^[-+−]?[$€£₺¥]?\s?[-+−]?\d[\d.,\s]*\s?(?:%|[$€£₺¥]|[a-zµ°]{1,4}(?:\/[a-z]{1,4})?)?$/i;
  const table = ({ rows, under }, live) => {
    const figure = el('figure', 'table');
    const wrap = figure.appendChild(el('div', 'sideways'));
    const tools = figure.appendChild(el('div', 'tools'));
    tools.append(copyButton(() => [...node.rows].map((r) => [...r.cells].map((c) => c.innerText.replace(/\s+/g, ' ').trim()).join('\t')).join('\n')));
    const node = el('table');
    const [head, ...body] = rows;
    const side = head.map((_, c) => {
      const u = under[c] || '';
      if (/^:-+:$/.test(u)) return 'center';
      if (/^-+:$/.test(u)) return 'right';
      if (/^:-+$/.test(u)) return 'left';
      // A column of numbers stands to the right without being told.
      const filled = body.map((r) => (r[c] || '').replace(/[*_`~]/g, '').trim()).filter((v) => v && !/^[-–—]$/.test(v));
      return filled.length && filled.every((v) => NUMBER.test(v)) ? 'right' : 'left';
    });
    const row = (parent, tag, values, last) => {
      const tr = parent.appendChild(el('tr'));
      for (let c = 0; c < head.length; c++) {
        const cell = tr.appendChild(el(tag, side[c] === 'left' ? null : side[c]));
        if (tag === 'th') cell.scope = 'col';
        inline(cell, values[c] || '', live && last);
      }
    };
    row(node.appendChild(el('thead')), 'th', head, live && !body.length);
    if (body.length) {
      const parent = node.appendChild(el('tbody'));
      body.forEach((r, i) => row(parent, 'td', r, i === body.length - 1));
    }
    wrap.append(node);
    return figure;
  };

  // ---- Drawing --------------------------------------------------------------------------------------------------
  const CALLOUTS = {
    note: 'M8 1.8a6.2 6.2 0 1 0 0 12.4A6.2 6.2 0 1 0 8 1.8M8 7.3v3.6M8 5v.01',
    tip: 'M5.6 10.4a4 4 0 1 1 4.8 0c-.6.5-.8 1-.8 1.6H6.4c0-.6-.2-1.1-.8-1.6M6.6 14.2h2.8',
    important: 'M2.2 2.8h11.6v8H8.6L5.6 13.6v-2.8H2.2zM8 4.8v2.4M8 9v.01',
    warning: 'M8 2.2l6.3 11.3H1.7zM8 6.5v3.2M8 11.8v.01',
    caution: 'M5.4 1.8h5.2l3.6 3.6v5.2l-3.6 3.6H5.4l-3.6-3.6V5.4zM8 4.9v3.8M8 11v.01',
  };
  const PICTURE = 'M2.5 3h11v10h-11zM2.5 11l3.2-3.4 2.4 2.4 1.9-1.8 3.5 3.3M10.6 5.6v.01';
  const icon = (path) => {
    const NS = 'http://www.w3.org/2000/svg';
    const root = document.createElementNS(NS, 'svg');
    for (const [k, v] of Object.entries({ viewBox: '0 0 16 16', class: 'ico', 'aria-hidden': 'true' })) root.setAttribute(k, v);
    root.appendChild(document.createElementNS(NS, 'path')).setAttribute('d', path);
    return root;
  };
  const fill = (parent, text, live) => {
    if (deep > DEEP) {
      parent.append(text);
      return parent;
    }
    deep++;
    try {
      const blocks = split(text, live);
      blocks.forEach((b, i) => parent.append(draw(b, live && i === blocks.length - 1)));
    } finally {
      deep--;
    }
    return parent;
  };
  const item = (parent, { text }, live) => {
    const li = parent.appendChild(el('li'));
    const task = /^\[([ xX])\][ \t]+/.exec(text);
    let into = li;
    if (task) {
      li.className = 'task';
      const done = task[1] !== ' ';
      const box = el('span', done ? 'box done' : 'box');
      box.setAttribute('role', 'img');
      box.setAttribute('aria-label', done ? s.rich_done : s.rich_not_done);
      into = el('div', 'task-text');
      li.append(box, into);
    }
    const own = task ? text.slice(task[0].length) : text;
    if (deep > DEEP) return void into.append(own);
    deep++;
    try {
      const blocks = split(own, live);
      const paragraphs = blocks.filter((b) => b.kind === 'text').length;
      blocks.forEach((b, i) => {
        const last = live && i === blocks.length - 1;
        // An item's one paragraph is the item's own text.
        if (i === 0 && b.kind === 'text' && paragraphs === 1) inline(into, b.text, last);
        else into.append(draw(b, last));
      });
    } finally {
      deep--;
    }
  };
  const draw = (b, live) => {
    switch (b.kind) {
      case 'heading': {
        const node = el(b.level > 3 ? 'h4' : 'h3', 'level' + b.level);
        inline(node, b.text, live);
        return node;
      }
      case 'rule':
        return el('hr');
      case 'fence':
        return fenced(b);
      case 'formula': {
        const node = el('div', 'formula-line');
        node.append(b.open ? pending(b.tex) : formula(b.tex, true));
        if (b.after) node.append(b.after);
        return node;
      }
      case 'quote': {
        const mark = /^\[!([a-z]+)\][ \t]*([^\n]*)(?:\n|$)/i.exec(b.text);
        const kind = mark && mark[1].toLowerCase();
        if (!mark || !Object.hasOwn(CALLOUTS, kind)) return fill(el('blockquote'), b.text, live);
        const node = el('div', 'callout ' + kind);
        const title = el('p', 'callout-title');
        title.append(icon(CALLOUTS[kind]));
        inline(title.appendChild(el('span')), mark[2] || s['rich_' + kind]);
        node.append(title);
        return fill(node, b.text.slice(mark[0].length), live);
      }
      case 'details': {
        const node = el('details', 'fold');
        node.open = b.unfolded;
        inline(node.appendChild(el('summary')), b.summary || s.rich_details);
        return fill(node, b.text, live);
      }
      case 'table':
        return table(b, live);
      case 'list': {
        const node = el(b.ordered ? 'ol' : 'ul');
        if (b.ordered && b.items[0].number !== 1) node.start = b.items[0].number;
        b.items.forEach((x, i) => item(node, x, live && i === b.items.length - 1));
        return node;
      }
      case 'note': {
        const node = el('p', 'foot-note');
        node.append(el('sup', 'mark-note', b.mark), ' ');
        inline(node, b.text, live);
        return node;
      }
      default: {
        const node = el('p');
        inline(node, b.text, live);
        return node;
      }
    }
  };
  // Draws `text` in `parent`. `live`: more of it is coming.
  const drawn = new WeakMap();
  const render = (parent, text, live) => {
    const now = split(text, live);
    const was = drawn.get(parent) || [];
    const same = (a, b) => a.kind === b.kind && a.src === b.src && !a.open === !b.open && !a.live;
    let i = 0;
    while (i < now.length && i < was.length && same(was[i], now[i])) i++;
    had = new Map();
    for (const b of was.slice(i)) {
      const all = b.node.matches('.drawing') ? [b.node] : b.node.querySelectorAll('.drawing');
      for (const f of all) if (figures.has(f)) had.set(figures.get(f), f);
      b.node.remove();
    }
    const kept = was.slice(0, i);
    for (; i < now.length; i++) {
      const b = now[i];
      // (What has its closing fence is whole, whatever comes after.)
      b.live = !!live && i === now.length - 1 && !(b.open === false);
      try {
        b.node = draw(b, b.live);
      } catch (_) {
        // Whatever it was, the user gets to read it.
        deep = 0;
        within = false;
        b.node = el('p', null, b.src);
      }
      parent.append(b.node);
      kept.push(b);
    }
    had = new Map();
    drawn.set(parent, kept);
  };
  // `text` as it is copied: the Markdown as it was written, but for the blocks that are Paw's own. No other program
  // draws those: they become tables and lists.
  const markdown = (text) => {
    const lines = text.replace(/\r\n?/g, '\n').split('\n');
    const out = [];
    let at = 0;
    for (const b of split(text)) {
      const { name, body } = b.kind === 'fence' ? between(b) : {};
      if (!OWN.has(name)) continue;
      let said = '';
      try {
        said = blocks.asWords(name, blocks.read(body));
      } catch (_) {
        // Its data can't be read: it is copied as it stands, as it is shown.
      }
      if (!said) continue;
      out.push(...lines.slice(at, b.from));
      if (out.length && out.at(-1).trim()) out.push('');
      out.push(said);
      at = b.to;
      if ((lines[at] || '').trim()) out.push('');
    }
    return [...out, ...lines.slice(at)].join('\n').trim();
  };
  return { render, inline, markdown, chart: blocks.chart, chartWords: (spec) => blocks.asWords('chart', spec) };
};
