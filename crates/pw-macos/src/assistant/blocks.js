// Paw's own blocks, drawn from data the model writes as JSON: charts, key figures, cards, a timeline, progress, for and
// against.
// - All of it is nodes whose text is set. The data gives words, numbers and addresses; an address becomes a button that
//   asks the browser to open it (`linked`). No colour, size or markup is taken from it.
// - How much of it is drawn is limited here, whatever was written; what is left out is counted ("+3").
// - Copied with the answer they stand in, they are Markdown that reads anywhere (`asWords`).
// `inline(parent, text)`: words with Markdown in them. `copyButton(text)`: the button that copies what `text` gives.
globalThis.pwBlocks = ({ s, el, inline, linked, copyButton, grew }) => {
  const NS = 'http://www.w3.org/2000/svg';
  const svg = (tag, attrs, text) => {
    const n = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs || {})) if (v !== undefined) n.setAttribute(k, String(v));
    if (text != null) n.textContent = String(text);
    return n;
  };
  const words = (v, most = 200) => {
    const t = v === null || v === undefined || typeof v === 'object' ? '' : String(v).trim();
    return t.length > most ? t.slice(0, most - 1).replace(/[\uD800-\uDBFF]$/, '').trimEnd() + '…' : t;
  };
  const listOf = (v, most) => (Array.isArray(v) ? v : []).slice(0, most);
  // A block's items: a list of objects, one under `items`, or names with their values.
  const itemsOf = (data, named) => {
    const list = Array.isArray(data) ? data : data && Array.isArray(data.items) ? data.items
      : named && data && typeof data === 'object' ? Object.entries(data).map(([label, value]) => ({ label, value })) : [];
    return list.filter((x) => x && typeof x === 'object');
  };
  const leftOut = (node, count) => {
    if (count > 0) node.append(el('p', 'more', `+${count}`));
    return node;
  };

  // ---- Numbers ----------------------------------------------------------------------------------------------------
  // What isn't known (null, nothing) is no number, and never zero.
  const number = (v) => {
    if (typeof v === 'number') return isFinite(v) ? v : NaN;
    let t = typeof v === 'string' ? v.replace(/[\s_%$€£¥₺]/g, '').replace(/−/g, '-') : '';
    // A comma stands between thousands where three digits follow it, and is the decimal sign anywhere else.
    if (/^-?\d{1,3}(,\d{3})+(\.\d+)?$/.test(t)) t = t.replace(/,/g, '');
    else if (/^-?(\d+|\d{1,3}(\.\d{3})+),\d+$/.test(t)) t = t.replace(/\./g, '').replace(',', '.');
    const n = t ? Number(t) : NaN;
    return isFinite(n) ? n : NaN;
  };
  const known = (v) => !Number.isNaN(v);
  // Written the same for everyone: a narrow space between thousands, since both a point and a comma can be read as the
  // decimal sign.
  const minus = (t) => t.replace(/^-/, '−');
  const full = (v) => {
    if (!known(v)) return '–';
    const [whole, part] = String(+v.toFixed(Math.abs(v) < 1 ? 4 : 2)).split('.');
    return minus(whole.replace('-', '').length > 4 ? whole.replace(/\B(?=(\d{3})+$)/g, '\u202f') : whole) + (part ? '.' + part : '');
  };
  const short = (v) => {
    const a = Math.abs(v);
    const cut = (n, digits) => minus(String(+n.toFixed(digits)));
    return a >= 1e9 ? cut(v / 1e9, 1) + 'B' : a >= 1e6 ? cut(v / 1e6, 1) + 'M' : a >= 1e4 ? cut(v / 1e3, a < 1e5 ? 1 : 0) + 'k' : cut(v, a < 1 ? 3 : 2);
  };
  const share = (part, all) => {
    const p = all ? (part / all) * 100 : 0;
    return (p > 0 && p < 1 ? '<1' : p > 99 && p < 100 ? '>99' : Math.round(p)) + '%';
  };
  // An axis between round numbers, a round step apart. From zero for what is measured by its length (`zero`), and for
  // a line that comes near it.
  const axis = (values, zero) => {
    let lo = Math.min(...values), hi = Math.max(...values);
    if (zero || lo === hi || (lo >= 0 && lo <= hi * 0.4)) {
      lo = Math.min(0, lo);
      hi = Math.max(0, hi);
    }
    if (hi === lo) hi = lo + 1;
    // Of the steps that give three to five parts (six across zero), the one that leaves least room empty.
    const ten = 10 ** Math.floor(Math.log10((hi - lo) / 4));
    const wholes = values.every(Number.isInteger);
    let best = null;
    for (const m of [1, 2, 5, 4, 2.5, 10, 20]) {
      const step = m * ten;
      if (wholes && !Number.isInteger(+step.toPrecision(6))) continue;
      const from = Math.floor(lo / step + 1e-9), to = Math.ceil(hi / step - 1e-9), count = to - from;
      if (count < 2 || count > (lo < 0 && hi > 0 ? 6 : 5)) continue;
      const cost = (count * step) / (hi - lo) + (m === 4 || m === 2.5 ? 0.08 : 0) + (count < 3 ? 0.15 : 0);
      if (!best || cost < best.cost - 1e-9) best = { cost, step, from, count };
    }
    const { step, from, count } = best || { step: hi - lo, from: 0, count: 1 };
    const marks = Array.from({ length: count + 1 }, (_, k) => +((from + k) * step + (best ? 0 : lo)).toPrecision(12));
    return { lo: marks[0], hi: marks.at(-1), marks };
  };

  // ---- Room for words ---------------------------------------------------------------------------------------------
  const pen = document.createElement('canvas').getContext('2d');
  const wide = (text, size = 10) => {
    pen.font = `${size}px -apple-system, system-ui`;
    return pen.measureText(text).width;
  };
  const fitted = (text, room, size = 10) => {
    if (wide(text, size) <= room) return text;
    let t = Array.from(text);
    while (t.length > 1 && wide(t.join('') + '…', size) > room) t = t.slice(0, -1);
    return t.join('').trimEnd() + '…';
  };
  // Numbers as they are where each has `room`, else all of them short.
  const written = (values, room, size) => (values.every((v) => wide(full(v), size) <= room) ? full : short);
  // Words that may have been cut, whole when pointed at.
  const label = (attrs, text, room, size) => {
    const cut = fitted(text, room, size);
    const n = svg('text', attrs, cut);
    if (cut !== text) n.append(svg('title', null, text));
    return n;
  };

  // ---- Charts -----------------------------------------------------------------------------------------------------
  const W = 340;
  // (Eight, told apart by every kind of sight next to each other; see the styles.)
  const COLOURS = Array.from({ length: 8 }, (_, i) => `var(--c${i + 1})`);
  // Of the values of one series; more than this can't be told apart at the chat's width.
  const MOST = 2000;
  const KINDS = ['bar', 'line', 'area', 'scatter', 'pie', 'ring', 'radar', 'heatmap', 'funnel', 'calendar'];
  const swatch = (i, kind) => {
    const n = el('i', 'swatch' + (kind === 'line' ? ' line' : ''));
    n.style.background = COLOURS[i % COLOURS.length];
    return n;
  };
  // What a chart answers with: `root` (its drawing), `spots` (what can be pointed at), `keys` (what its colours mean),
  // `head` and `rows` (its numbers as a table).
  // A spot: where its note stands (x, y), its words, its lines ([colour, name, value]), the nodes it lights.

  // What the labels are when they are places on a line: numbers, or days, months and years; in order, but for points.
  const DATE = /^\d{4}-\d\d(-\d\d)?$/;
  const places = (labels, n, kind) => {
    const at = labels.slice(0, n).map((t) => (DATE.test(t) ? Date.parse(t) : number(t)));
    if (n < 2 || at.length < n || !at.every(known)) return null;
    return (kind === 'scatter' ? at.some((v) => v !== at[0]) : at.every((v, i) => !i || v > at[i - 1])) ? at : null;
  };
  // What each place adds up to, below zero and above it.
  const sumsOf = (each) => each.map((v) => {
    const some = v.filter(known);
    return [some.filter((x) => x < 0).reduce((a, b) => a + b, 0), some.filter((x) => x > 0).reduce((a, b) => a + b, 0)];
  });

  const keysOf = (series) => (series.length > 1 ? series.map((one, k) => [k, one.name]) : []);
  const upright = (kind, { labels, series, named, along, stacked }) => {
    const bars = kind === 'bar';
    const n = Math.max(...series.map((one) => one.values.length));
    const each = Array.from({ length: n }, (_, i) => series.map((one) => one.values[i] ?? NaN));
    const all = each.flat().filter(known);
    if (!all.length) throw new Error('A chart needs numbers.');
    if (stacked) all.push(...sumsOf(each).flat());
    const { lo, hi, marks } = axis(all, bars || kind === 'area');
    const T = named ? 24 : 12, B = along ? 37 : 22, H = 174 + T + B - 12;
    const L = Math.max(...marks.map((v) => wide(short(v)))) + 9, R = 8;
    const root = svg('svg', { viewBox: `0 0 ${W} ${H}` });
    const across = W - L - R, high = H - T - B;
    const y = (v) => T + high - ((v - lo) / (hi - lo)) * high;
    for (const v of marks) {
      root.append(svg('line', { x1: L, x2: W - R, y1: y(v), y2: y(v), class: v === 0 ? 'grid zero' : 'grid' }));
      root.append(svg('text', { x: L - 6, y: y(v) + 3.4, 'text-anchor': 'end', class: 'tick' }, short(v)));
    }
    if (named) root.append(svg('text', { x: 1, y: 9, class: 'axis' }, fitted(named, W - 10)));
    if (along) root.append(svg('text', { x: W - R, y: H - 3, 'text-anchor': 'end', class: 'axis' }, fitted(along, W - 10)));
    const slot = across / n;
    const at = bars ? null : places(labels, n, kind);
    // Points by two measures stand between round numbers both ways.
    const flat = at && kind === 'scatter' && !DATE.test(labels[0]) ? axis(at, false) : null;
    const first = flat ? flat.lo : at && Math.min(...at), last = flat ? flat.hi : at && Math.max(...at);
    const over = (v) => L + 4 + ((v - first) / (last - first)) * (across - 8);
    const x = (i) => (bars ? L + (i + 0.5) * slot : at ? over(at[i]) : n === 1 ? L + across / 2 : L + 4 + (i / (n - 1)) * (across - 8));
    for (const v of flat ? flat.marks : []) {
      root.append(svg('line', { x1: over(v), x2: over(v), y1: T, y2: T + high, class: 'grid' }));
      root.append(svg('text', { x: Math.min(over(v), W - wide(short(v)) / 2), y: H - B + 15, 'text-anchor': 'middle', class: 'tick' }, short(v)));
    }
    // The labels that have room, from the left; the first and the last keep within the drawing.
    let taken = -Infinity;
    for (let i = 0; i < n && !flat; i++) {
      const text = fitted(labels[i] ?? String(i + 1), bars ? Math.max(slot, 40) : 76);
      const half = wide(text) / 2;
      const middle = Math.min(Math.max(x(i), half), W - half);
      if (middle - half < taken + 7) continue;
      taken = middle + half;
      root.append(svg('text', { x: middle, y: H - B + 15, 'text-anchor': 'middle', class: 'tick' }, text));
    }
    const lit = Array.from({ length: n }, () => []);
    const highest = Array(n).fill(Infinity);
    const own = [];
    if (bars) {
      const thick = Math.min(slot * 0.72, 46 * (stacked ? 1 : series.length));
      const one = stacked ? thick : thick / series.length;
      for (let i = 0; i < n; i++) {
        let up = 0, down = 0;
        series.forEach((_, k) => {
          const v = each[i][k];
          if (!known(v)) return;
          const from = stacked ? (v < 0 ? down : up) : 0;
          const to = from + v;
          if (v < 0) down = to;
          else up = to;
          const top = y(Math.max(from, to)), bottom = y(Math.min(from, to));
          const gap = stacked && from ? 1 : 0;
          const bar = svg('rect', { x: L + (i + 0.5) * slot - thick / 2 + (stacked ? 0 : k * one + 0.5), y: top + (v < 0 ? gap : 0),
            width: Math.max(1.5, one - (stacked ? 0 : 1)), height: Math.max(1, bottom - top - gap), rx: Math.min(2.5, one / 4), class: 'bar' });
          bar.style.fill = COLOURS[k];
          lit[i].push(bar);
          highest[i] = Math.min(highest[i], top);
          root.append(bar);
        });
      }
      // A few bars say their numbers themselves.
      if (series.length === 1 && slot >= 34) {
        const say = written(all, slot - 4);
        each.forEach(([v], i) => {
          if (known(v)) root.append(svg('text', { x: x(i), y: v < 0 ? y(v) + 11 : y(v) - 4, 'text-anchor': 'middle', class: 'said' }, say(v)));
        });
      }
    } else {
      const below = Array(n).fill(0);
      series.forEach((one, k) => {
        const level = each.map((v, i) => (known(v[k]) ? (stacked ? below[i] : 0) + v[k] : NaN));
        // A stretch without a gap: a line, and what lies under it.
        const stretches = [];
        level.forEach((v, i) => {
          if (!known(v)) return;
          if (i && known(level[i - 1])) stretches.at(-1).push(i);
          else stretches.push([i]);
        });
        const point = (i, v) => `${x(i).toFixed(2)},${y(v).toFixed(2)}`;
        if (kind === 'area') {
          for (const run of stretches) {
            const under = run.map((i) => point(i, stacked ? below[i] : Math.max(lo, Math.min(0, hi)))).reverse();
            const shape = svg('polygon', { points: [...run.map((i) => point(i, level[i])), ...under].join(' '), class: stacked ? 'under stacked' : 'under' });
            shape.style.fill = COLOURS[k];
            root.append(shape);
          }
        }
        if (kind !== 'scatter') {
          for (const run of stretches) {
            const line = svg('polyline', { points: run.map((i) => point(i, level[i])).join(' '), class: 'line' });
            line.style.stroke = COLOURS[k];
            root.append(line);
          }
        }
        level.forEach((v, i) => {
          if (!known(v)) return;
          highest[i] = Math.min(highest[i], y(v));
          const alone = !known(level[i - 1] ?? NaN) && !known(level[i + 1] ?? NaN);
          const seen = kind === 'scatter' || alone || (n <= 14 && kind === 'line');
          // (Hundreds of them stand closer than anyone can point.)
          if (!seen && n > 300) return;
          const dot = svg('circle', { cx: x(i), cy: y(v), r: kind === 'scatter' ? 3.6 : 2.8, class: seen ? 'point' : 'point quiet' });
          dot.style.fill = COLOURS[k];
          lit[i].push(dot);
          root.append(dot);
          if (kind === 'scatter') own.push({ x: x(i), y: y(v), title: (along ? along + ': ' : '') + (labels[i] ?? String(i + 1)), lines: [[k, one.name || named, full(v)]], nodes: [dot] });
        });
        if (stacked) level.forEach((v, i) => { if (known(v)) below[i] = v; });
      });
    }
    const line = svg('line', { y1: T, y2: T + high, class: 'cross', visibility: 'hidden' });
    root.prepend(line);
    if (own.length) return { root, spots: own, near: true, keys: keysOf(series) };
    const spots = each.map((v, i) => {
      const some = v.map((value, k) => [k, series[k].name, value]).filter(([, , value]) => known(value));
      if (!some.length) return null;
      return { x: x(i), y: highest[i], title: labels[i] ?? String(i + 1), lines: some.map(([k, name, value]) => [k, name, full(value)]),
        total: stacked ? full(some.reduce((a, [, , value]) => a + value, 0)) : null, nodes: lit[i], cross: bars ? null : [line, x(i)], from: x(i) - slot / 2, to: x(i) + slot / 2 };
    }).filter(Boolean);
    return { root, spots, across: true, keys: keysOf(series), mark: kind === 'line' ? 'line' : '' };
  };

  // Bars that lie: each with its name before it and its number behind it.
  const lying = ({ labels, series, stacked }) => {
    const n = Math.max(...series.map((one) => one.values.length));
    const each = Array.from({ length: n }, (_, i) => series.map((one) => one.values[i] ?? NaN));
    if (!each.flat().some(known)) throw new Error('A chart needs numbers.');
    const ends = stacked ? sumsOf(each).flat() : each.flat().filter(known);
    const lo = Math.min(0, ...ends), hi = Math.max(0, ...ends) || (lo < 0 ? 0 : 1);
    const names = each.map((_, i) => labels[i] ?? String(i + 1));
    const L = Math.min(W * 0.42, Math.max(...names.map((t) => wide(t, 11))) + 9);
    const say = written(ends, 64);
    const said = Math.max(...ends.map((v) => wide(say(v)))) + 8;
    const left = L + (lo < 0 && !stacked ? said : 0), across = W - left - said;
    const x = (v) => left + ((v - lo) / (hi - lo)) * across;
    const thick = stacked || series.length === 1 ? 14 : 9;
    const pitch = stacked || series.length === 1 ? 24 : series.length * (thick + 1.5) + 11;
    const H = n * pitch + 4;
    const root = svg('svg', { viewBox: `0 0 ${W} ${H}` });
    root.append(svg('line', { x1: x(0), x2: x(0), y1: 0, y2: H, class: 'grid zero' }));
    const spots = each.map((v, i) => {
      const middle = 2 + (i + 0.5) * pitch;
      root.append(label({ x: L - 8, y: middle + 3.8, 'text-anchor': 'end', class: 'name' }, names[i], L - 9, 11));
      const lit = [];
      let up = 0, down = 0;
      const top = middle - (stacked || series.length === 1 ? thick : series.length * (thick + 1.5) - 1.5) / 2;
      v.forEach((value, k) => {
        if (!known(value)) return;
        const a = !stacked ? 0 : value < 0 ? down : up, b = a + value;
        if (value < 0) down = b;
        else up = b;
        const gap = stacked && a ? 1 : 0;
        const bar = svg('rect', { x: x(Math.min(a, b)) + (value < 0 ? 0 : gap), y: top + (stacked ? 0 : k * (thick + 1.5)), width: Math.max(1.5, Math.abs(x(b) - x(a)) - gap), height: thick, rx: 2.5, class: 'bar' });
        bar.style.fill = COLOURS[k];
        lit.push(bar);
        root.append(bar);
        if (!stacked) root.append(svg('text', { x: value < 0 ? x(b) - 4 : x(b) + 4, y: top + k * (thick + 1.5) + thick / 2 + 3.5, 'text-anchor': value < 0 ? 'end' : 'start', class: 'said' }, say(value)));
      });
      if (stacked && lit.length) root.append(svg('text', { x: x(up) + 4, y: middle + 3.5, class: 'said' }, say(up + down)));
      const some = v.map((value, k) => [k, series[k].name, full(value)]).filter((_, k) => known(v[k]));
      return some.length ? { x: Math.max(...lit.map((r) => Number(r.getAttribute('x')) + Number(r.getAttribute('width')))) - 12, y: top, title: names[i], lines: some, total: stacked ? full(up + down) : null, nodes: lit, from: middle - pitch / 2, to: middle + pitch / 2 } : null;
    }).filter(Boolean);
    return { root, spots, down: true, keys: keysOf(series) };
  };

  const round = (ring, { labels, series }) => {
    let parts = series[0].values.map((v, i) => ({ name: labels[i] ?? String(i + 1), value: known(v) ? Math.max(0, v) : 0 })).filter((p) => p.value > 0);
    if (!parts.length) throw new Error('A chart of shares needs numbers above zero.');
    // Past the colours there are, the smallest together.
    if (parts.length > COLOURS.length) {
      const most = [...parts].sort((a, b) => b.value - a.value).slice(0, COLOURS.length - 1);
      const rest = parts.filter((p) => !most.includes(p));
      parts = [...parts.filter((p) => most.includes(p)), { name: s.rich_rest, value: rest.reduce((a, p) => a + p.value, 0) }];
    }
    const total = parts.reduce((a, p) => a + p.value, 0);
    const D = 150, c = D / 2, r = 72, hole = ring ? 45 : 0;
    const root = svg('svg', { viewBox: `0 0 ${D} ${D}` });
    const on = (radius, angle) => `${(c + radius * Math.cos(angle)).toFixed(2)},${(c + radius * Math.sin(angle)).toFixed(2)}`;
    let from = -Math.PI / 2;
    const spots = parts.map((p, i) => {
      const angle = (p.value / total) * Math.PI * 2;
      const to = from + Math.min(angle, Math.PI * 2 - 1e-4);
      const large = angle > Math.PI ? 1 : 0;
      const slice = svg('path', { class: 'slice', d: hole
        ? `M${on(r, from)} A${r},${r} 0 ${large} 1 ${on(r, to)} L${on(hole, to)} A${hole},${hole} 0 ${large} 0 ${on(hole, from)} Z`
        : `M${c},${c} L${on(r, from)} A${r},${r} 0 ${large} 1 ${on(r, to)} Z` });
      slice.style.fill = COLOURS[i];
      root.append(slice);
      const middle = from + angle / 2;
      from += angle;
      return { x: c + ((r + hole) / 2) * Math.cos(middle), y: c + ((r + hole) / 2) * Math.sin(middle), title: p.name, lines: [[i, share(p.value, total), full(p.value)]], nodes: [slice] };
    });
    if (hole) root.append(svg('text', { x: c, y: c + 7, 'text-anchor': 'middle', class: 'total' }, written([total], 76, 19)(total)));
    return { root, spots, round: true, keys: parts.map((p, i) => [i, p.name, share(p.value, total)]) };
  };

  const radar = ({ labels, series }) => {
    const n = Math.min(12, Math.max(...series.map((one) => one.values.length)));
    if (n < 3) throw new Error('A radar needs three things to measure, or more.');
    const all = series.flatMap((one) => one.values.slice(0, n)).filter(known);
    if (!all.length) throw new Error('A chart needs numbers.');
    const { hi, marks } = axis([0, ...all.map((v) => Math.max(0, v))], true);
    const cx = W / 2, cy = 112, r = 82;
    let H = 0;
    const root = svg('svg');
    const on = (i, v) => {
      const a = -Math.PI / 2 + (i / n) * Math.PI * 2;
      return [cx + (v / hi) * r * Math.cos(a), cy + (v / hi) * r * Math.sin(a)];
    };
    const ring = (v) => Array.from({ length: n }, (_, i) => on(i, v).map((p) => p.toFixed(1)).join(',')).join(' ');
    for (const v of marks.slice(1)) root.append(svg('polygon', { points: ring(v), class: 'grid web' }));
    const spokes = Array.from({ length: n }, (_, i) => {
      const [x, y] = on(i, hi);
      const line = svg('line', { x1: cx, y1: cy, x2: x, y2: y, class: 'grid' });
      root.append(line);
      const [tx, ty] = on(i, hi * 1.09);
      const side = Math.abs(tx - cx) < 8 ? 'middle' : tx > cx ? 'start' : 'end';
      const base = ty + (ty < cy - r * 0.9 ? 0 : ty > cy + r * 0.9 ? 8 : 3.5);
      H = Math.max(H, base + 6);
      root.append(label({ x: tx, y: base, 'text-anchor': side, class: 'name' }, labels[i] ?? String(i + 1), side === 'middle' ? 130 : side === 'start' ? W - tx : tx, 11));
      return line;
    });
    root.setAttribute('viewBox', `0 8 ${W} ${(H - 8).toFixed(1)}`);
    const dots = Array.from({ length: n }, () => []);
    series.forEach((one, k) => {
      // (What isn't known has no corner: at the middle it would read as zero.)
      const points = Array.from({ length: n }, (_, i) => (known(one.values[i] ?? NaN) ? on(i, Math.max(0, one.values[i])) : null));
      const shape = svg('polygon', { points: points.filter(Boolean).map((p) => p.map((v) => v.toFixed(1)).join(',')).join(' '), class: 'web-shape' });
      shape.style.fill = COLOURS[k];
      shape.style.stroke = COLOURS[k];
      root.append(shape);
      points.forEach((point, i) => {
        if (!point) return;
        const dot = svg('circle', { cx: point[0], cy: point[1], r: 2.6, class: 'point' });
        dot.style.fill = COLOURS[k];
        dots[i].push(dot);
        root.append(dot);
      });
    });
    const spots = spokes.map((_, i) => {
      const lines = series.map((one, k) => [k, one.name, one.values[i] ?? NaN]).filter(([, , v]) => known(v)).map(([k, name, v]) => [k, name, full(v)]);
      const [x, y] = on(i, hi * 0.8);
      return lines.length ? { x, y, title: labels[i] ?? String(i + 1), lines, nodes: dots[i] } : null;
    }).filter(Boolean);
    return { root, spots, near: true, keys: keysOf(series) };
  };

  // Rows (the series) by columns (the labels), each field shaded by its value. With numbers on both sides of zero, two
  // colours with nothing between them.
  const heatmap = ({ labels, series, most }) => {
    const rows = most.slice(0, 40);
    const n = Math.min(60, Math.max(...rows.map((one) => one.values.length)));
    const all = rows.flatMap((one) => one.values.slice(0, n)).filter(known);
    if (!all.length) throw new Error('A chart needs numbers.');
    const lo = Math.min(...all), hi = Math.max(...all);
    const two = lo < 0 && hi > 0;
    const reach = two ? Math.max(-lo, hi) : hi - lo || 1;
    const named = rows.some((one) => one.name);
    const L = named ? Math.min(W * 0.34, Math.max(...rows.map((one) => wide(one.name, 11))) + 8) : 0;
    const cell = (W - L) / n, tall = Math.min(26, Math.max(14, cell));
    const H = rows.length * tall + 18;
    const root = svg('svg', { viewBox: `0 0 ${W} ${H}` });
    const spots = [];
    // Every field says its number, or none does.
    const says = tall >= 15 && Math.max(...all.map((v) => wide(short(v)))) + 3 <= cell;
    rows.forEach((one, r) => {
      if (named) root.append(label({ x: L - 7, y: r * tall + tall / 2 + 3.8, 'text-anchor': 'end', class: 'name' }, one.name, L - 8, 11));
      for (let i = 0; i < n; i++) {
        const v = one.values[i] ?? NaN;
        const field = svg('rect', { x: L + i * cell + 0.75, y: r * tall + 0.75, width: Math.max(1, cell - 1.5), height: tall - 1.5, rx: Math.min(3, cell / 5), class: known(v) ? 'field' : 'field unknown' });
        root.append(field);
        if (!known(v)) continue;
        const below = two && v < 0;
        const strength = two ? Math.abs(v) / reach : 0.09 + ((v - lo) / reach) * 0.91;
        field.style.fill = `color-mix(in oklab, var(${below ? '--c2' : '--c1'}) ${Math.round(strength * 100)}%, var(--none))`;
        // (Where the other ink reads better on it: see .deep and .deepest.)
        const ink = 'in' + (strength > (below ? 0.75 : 0.65) ? ' deep' : '') + (strength > 0.9 && !below ? ' deepest' : '');
        if (says) root.append(svg('text', { x: L + (i + 0.5) * cell, y: (r + 0.5) * tall + 3.5, 'text-anchor': 'middle', class: ink }, short(v)));
        spots.push({ x: L + (i + 0.5) * cell, y: r * tall + 2, title: [one.name, labels[i] ?? String(i + 1)].filter(Boolean).join(' · '), lines: [[null, '', full(v)]], nodes: [field] });
      }
    });
    let taken = -Infinity;
    for (let i = 0; i < n; i++) {
      const text = fitted(labels[i] ?? String(i + 1), Math.max(cell, 34));
      const half = wide(text) / 2, middle = Math.min(Math.max(L + (i + 0.5) * cell, half), W - half);
      if (middle - half < taken + 5) continue;
      taken = middle + half;
      root.append(svg('text', { x: middle, y: H - 4, 'text-anchor': 'middle', class: 'tick' }, text));
    }
    return { root, spots, keys: [] };
  };

  const funnel = ({ labels, series }) => {
    const steps = series[0].values.map((v, i) => ({ name: labels[i] ?? String(i + 1), value: v })).filter((p) => known(p.value) && p.value >= 0).slice(0, 30);
    const top = Math.max(0, ...steps.map((p) => p.value));
    if (!(top > 0)) throw new Error('A funnel needs numbers above zero.');
    const L = Math.min(W * 0.36, Math.max(...steps.map((p) => wide(p.name, 11))) + 10);
    const say = written(steps.map((p) => p.value), 64);
    const R = Math.max(...steps.map((p) => wide(`${say(p.value)}  ${share(p.value, steps[0].value)}`))) + 14;
    const across = W - L - R, c = L + across / 2, tall = 30, gap = 2;
    const H = steps.length * (tall + gap);
    const root = svg('svg', { viewBox: `0 0 ${W} ${H}` });
    const half = (v) => Math.max(1.5, ((v / top) * across) / 2);
    const spots = steps.map((p, i) => {
      const y = i * (tall + gap), a = half(p.value), b = half(steps[i + 1] ? Math.min(p.value, steps[i + 1].value) : p.value);
      const shape = svg('polygon', { points: `${c - a},${y} ${c + a},${y} ${c + b},${y + tall} ${c - b},${y + tall}`, class: 'stage' });
      shape.style.fill = `color-mix(in oklab, var(--c1) ${Math.round(100 - (i / Math.max(1, steps.length - 1)) * 50)}%, var(--sheet))`;
      root.append(shape, label({ x: L - 8, y: y + tall / 2 + 3.8, 'text-anchor': 'end', class: 'name' }, p.name, L - 9, 11));
      const said = svg('text', { x: W, y: y + tall / 2 + 3.6, 'text-anchor': 'end', class: 'said' }, say(p.value));
      said.append(svg('tspan', { class: 'soft', dx: 5 }, share(p.value, steps[0].value)));
      root.append(said);
      return { x: c, y, title: p.name, lines: [[null, '', full(p.value)], ...(i ? [[null, steps[i - 1].name + ' →', share(p.value, steps[i - 1].value)]] : [])], nodes: [shape] };
    });
    return { root, spots, keys: [] };
  };

  // Days in columns, a column a week (as a code host shows contributions): a day's shade is its value; a day with no
  // value is outlined only, so "unknown" never reads as zero.
  const DAY = 86400000;
  const calendar = ({ labels, series }) => {
    const day = (d) => {
      const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(d);
      return m ? Date.UTC(+m[1], +m[2] - 1, +m[3]) : NaN;
    };
    const values = new Map();
    labels.forEach((d, i) => {
      const t = day(d), v = series[0].values[i] ?? NaN;
      if (known(t) && known(v)) values.set(t, v);
    });
    const days = labels.map(day).filter(known);
    if (!days.length) throw new Error('A calendar needs labels that are dates (YYYY-MM-DD).');
    const first = Math.min(...days), last = Math.max(...days);
    const start = first - new Date(first).getUTCDay() * DAY;
    const weeks = Math.floor((last - start) / DAY / 7) + 1;
    if (weeks > 540) throw new Error('A calendar shows ten years at most.');
    // Half a year side by side, more below it; at its own size (a few weeks stay small), never wider than the chat;
    // room for the key below.
    const cell = 11, gap = 2, L = 24, T = 13, step = cell + gap, per = Math.min(27, weeks);
    const tall = T + 7 * step + 4, across = Math.max(L + per * step, 130), H = Math.ceil(weeks / per) * tall + 14;
    const root = svg('svg', { viewBox: `0 0 ${across} ${H}`, width: across * 1.4, height: H * 1.4 });
    const top = Math.max(1, ...values.values());
    const shade = (v) => (v <= 0 ? 0 : Math.min(4, Math.ceil((v / top) * 4)));
    const tongue = document.documentElement.lang || undefined;
    const month = new Intl.DateTimeFormat(tongue, { month: 'short', timeZone: 'UTC' });
    const weekday = new Intl.DateTimeFormat(tongue, { weekday: 'short', timeZone: 'UTC' });
    const spots = [];
    const size = across * 1.4 > W ? 10 : 8.5;
    const text = (x, y, words) => {
      const node = svg('text', { x, y, class: 'tick' }, words);
      node.style.fontSize = size + 'px';
      root.append(node);
    };
    // Where a month begins; the one a row begins in, unless the next follows too closely.
    for (let at = 0; at < weeks; at += per) {
      const months = [];
      for (let w = at; w < Math.min(at + per, weeks); w++) {
        const date = new Date(Math.max(first, start + w * 7 * DAY));
        if (!months.length || date.getUTCMonth() !== months.at(-1)[1]) months.push([w - at, date.getUTCMonth(), date]);
      }
      if (months.length > 1 && months[1][0] - months[0][0] < 3) months.shift();
      for (const [column, , date] of months) text(L + column * step, (at / per) * tall + T - 4, month.format(date));
      for (const d of [1, 3, 5]) text(0, (at / per) * tall + T + d * step + 9, fitted(weekday.format(new Date(start + d * DAY)), L - 2, size));
    }
    for (let w = 0; w < weeks; w++) {
      for (let d = 0; d < 7; d++) {
        const t = start + (w * 7 + d) * DAY;
        if (t < first || t > last) continue;
        const v = values.get(t);
        const x = L + (w % per) * step, y = Math.floor(w / per) * tall + T + d * step;
        const field = svg('rect', { x, y, width: cell, height: cell, rx: 2, class: v === undefined ? 'day unknown' : 'day level' + shade(v) });
        root.append(field);
        spots.push({ x: x + cell / 2, y, title: new Date(t).toISOString().slice(0, 10), lines: [[null, '', v === undefined ? '?' : full(v)]], nodes: [field] });
      }
    }
    // The key: unknown, then less to more.
    const ky = H - 5;
    root.append(svg('rect', { x: L, y: ky - 8, width: 9, height: 9, rx: 2, class: 'day unknown' }));
    text(L + 12, ky, '?');
    for (let k = 0; k <= 4; k++) root.append(svg('rect', { x: L + 30 + k * 12, y: ky - 8, width: 9, height: 9, rx: 2, class: 'day level' + k }));
    return { root, spots, keys: [] };
  };

  // The note at what is pointed at (or reached with the arrow keys), and what it lights.
  const pointing = (figure, plot, drawn) => {
    const { root, spots } = drawn;
    if (!spots.length) return;
    const note = el('div', 'tip');
    note.hidden = true;
    plot.append(note);
    let now = null;
    const show = (spot) => {
      if (spot === now) return;
      for (const node of now ? now.nodes : []) node.classList.remove('lit');
      now?.cross?.[0].setAttribute('visibility', 'hidden');
      now = spot;
      root.classList.toggle('pointed', !!spot);
      note.hidden = !spot;
      if (!spot) return;
      for (const node of spot.nodes) node.classList.add('lit');
      if (spot.cross) {
        spot.cross[0].setAttribute('x1', spot.cross[1]);
        spot.cross[0].setAttribute('x2', spot.cross[1]);
        spot.cross[0].setAttribute('visibility', 'visible');
      }
      note.replaceChildren(el('b', null, spot.title));
      const line = (colour, name, value) => {
        const row = note.appendChild(el('div', 'tip-line'));
        if (colour !== null) row.append(swatch(colour, drawn.mark));
        if (name) row.append(el('span', null, name));
        row.append(el('em', null, value));
      };
      for (const one of spot.lines) line(...one);
      if (spot.total !== null && spot.total !== undefined && spot.lines.length > 1) line(null, 'Σ', spot.total);
      // Above what it is about, or below where there is no room; never past the sides.
      const box = root.getBoundingClientRect(), around = plot.getBoundingClientRect();
      const scale = box.width / root.viewBox.baseVal.width;
      const x = box.left - around.left + spot.x * scale, y = box.top - around.top + spot.y * scale;
      note.style.left = '0';
      const w = note.offsetWidth, h = note.offsetHeight;
      note.style.left = Math.round(Math.min(Math.max(x - w / 2, 0), around.width - w)) + 'px';
      note.style.top = Math.round(y - h - 8 < -34 ? y + 14 : y - h - 8) + 'px';
    };
    const spotAt = (e) => {
      const box = root.getBoundingClientRect();
      const scale = root.viewBox.baseVal.width / box.width;
      const x = (e.clientX - box.left) * scale, y = (e.clientY - box.top) * scale;
      if (drawn.across) return spots.reduce((a, b) => (Math.abs(b.x - x) < Math.abs(a.x - x) ? b : a));
      if (drawn.down) return spots.find((p) => y >= p.from && y < p.to) || null;
      if (drawn.near) return spots.reduce((a, b) => (Math.hypot(b.x - x, b.y - y) < Math.hypot(a.x - x, a.y - y) ? b : a));
      return spots.find((p) => p.nodes.includes(e.target)) || null;
    };
    root.addEventListener('pointermove', (e) => show(spotAt(e)));
    root.addEventListener('pointerleave', () => show(null));
    root.setAttribute('tabindex', '0');
    root.addEventListener('blur', () => show(null));
    root.addEventListener('keydown', (e) => {
      const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
      if (e.key === 'Escape' && now) show(null);
      else if (by) show(spots[Math.min(spots.length - 1, Math.max(0, now ? spots.indexOf(now) + by : by > 0 ? 0 : spots.length - 1))]);
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
  };

  // Its numbers as rows of a table; a heat map's as it stands, any other's a row for each label.
  const numbers = (kind, { labels, most }, say) => {
    if (kind === 'heatmap') return [['', ...labels], ...most.map((one) => [one.name, ...one.values.map(say)])];
    const n = Math.max(...most.map((one) => one.values.length));
    return [['', ...most.map((one) => one.name || s.rich_value)], ...Array.from({ length: n }, (_, i) => [labels[i] ?? String(i + 1), ...most.map((one) => say(one.values[i] ?? NaN))])];
  };
  const tableOf = ([head, ...rows]) => {
    const wrap = el('div', 'sideways');
    const table = wrap.appendChild(el('table'));
    const row = (parent, tag, cells) => {
      const tr = parent.appendChild(el('tr'));
      cells.forEach((t, i) => tr.appendChild(el(tag, i ? 'right' : null, t)));
    };
    row(table.appendChild(el('thead')), 'th', head);
    const body = table.appendChild(el('tbody'));
    for (const r of rows) row(body, 'td', r);
    return wrap;
  };

  // What a chart's data says: its kind, its title and its numbers.
  const charted = (spec) => {
    if (!spec || typeof spec !== 'object' || Array.isArray(spec)) throw new Error('A chart is an object with a type and series.');
    const type = words(spec.type, 20).toLowerCase().replace(/^(donut|doughnut)$/, 'ring').replace(/^(heat|heat-map)$/, 'heatmap').replace(/^(column|columns|bars|histogram)$/, 'bar');
    let kind = KINDS.includes(type) ? type : 'bar';
    const labels = listOf(spec.labels, MOST).map((t) => words(t, 100));
    const valuesOf = (one) => (Array.isArray(one) ? one : one && (one.values ?? one.data));
    const lists = Array.isArray(spec.series) ? spec.series : [{ values: spec.values ?? spec.data }];
    const most = listOf(lists, 40).map((one) => ({ name: words(one && one.name, 60), values: listOf(valuesOf(one), MOST).map(number) })).filter((one) => one.values.length);
    if (!most.length) throw new Error('A chart needs at least one series with values.');
    if (most.length > 1) most.forEach((one, i) => { one.name ||= String(i + 1); });
    const series = most.slice(0, COLOURS.length);
    // Shares and stages are of one series; more of them are compared as bars.
    if (series.length > 1 && ['pie', 'ring', 'funnel'].includes(kind)) kind = 'bar';
    if (series.length > 1 && kind === 'calendar') throw new Error('A calendar shows one series.');
    const title = words(spec.title, 160) || (most.length === 1 ? most[0].name : '');
    const given = { labels, series, most, named: words(spec.y_label, 60), along: words(spec.x_label, 60), stacked: spec.stacked === true && series.length > 1 };
    return { kind, title, given, longest: Math.max(...lists.map((one) => listOf(valuesOf(one)).length)) };
  };
  const chart = (spec) => {
    const { kind, title, given, longest } = charted(spec);
    const { labels, series, most } = given;
    const n = Math.max(...series.map((one) => one.values.length));
    const names = labels.length && !places(labels, n, kind);
    // Bars whose names don't fit under them lie down.
    const lie = kind === 'bar' && (spec.sideways === true || (names && n <= 24 && Math.max(...labels.map((t) => wide(t))) > (W - 40) / n - 4));
    const drawn = kind === 'calendar' ? calendar(given) : kind === 'pie' || kind === 'ring' ? round(kind === 'ring', given) : kind === 'radar' ? radar(given)
      : kind === 'heatmap' ? heatmap(given) : kind === 'funnel' ? funnel(given) : lie && n <= 40 ? lying(given) : upright(kind, given);
    const figure = el('figure', 'chart ' + kind + (drawn.round ? ' round' : ''));
    if (title) figure.append(el('figcaption', null, title));
    if (given.named && drawn.down) figure.append(el('p', 'measured', given.named));
    drawn.root.setAttribute('role', 'img');
    drawn.root.setAttribute('aria-label', title || s.rich_chart);
    const plot = figure.appendChild(el('div', 'plot'));
    plot.append(drawn.root);
    if (drawn.keys.length) {
      const keys = plot.appendChild(el('ul', 'keys'));
      for (const [i, name, value] of drawn.keys) {
        const li = keys.appendChild(el('li'));
        li.append(swatch(i, drawn.mark), el('span', null, name));
        if (value) li.append(el('em', null, value));
      }
      if (most.length > series.length) keys.appendChild(el('li')).append(el('em', null, `+${most.length - series.length}`));
    }
    if (longest > MOST) figure.append(el('p', 'more', `${full(MOST)} / ${full(longest)}`));
    pointing(figure, plot, drawn);
    const tools = figure.appendChild(el('div', 'tools'));
    const toggle = tools.appendChild(el('button', 'tool', s.rich_table));
    toggle.type = 'button';
    toggle.setAttribute('aria-pressed', 'false');
    let table = null;
    toggle.addEventListener('click', () => {
      const on = toggle.getAttribute('aria-pressed') !== 'true';
      toggle.setAttribute('aria-pressed', String(on));
      toggle.textContent = on ? s.rich_chart : s.rich_table;
      grew(() => {
        table ||= tableOf(numbers(kind, given, full));
        if (on) plot.replaceWith(table);
        else table.replaceWith(plot);
      });
    });
    tools.append(copyButton(() => numbers(kind, given, (v) => (known(v) ? String(v) : '')).map((r) => r.join('\t')).join('\n')));
    return figure;
  };

  // ---- Key figures --------------------------------------------------------------------------------------------------
  // [{ label, value, change, good, note, trend }]
  const spark = (values) => {
    const at = values.map((v, i) => [i, v]).filter(([, v]) => known(v));
    if (at.length < 2) return null;
    const lo = Math.min(...at.map(([, v]) => v)), hi = Math.max(...at.map(([, v]) => v)), w = 64, h = 18;
    const point = ([i, v]) => [2 + (i / (values.length - 1)) * (w - 4), 2 + (h - 4) * (1 - (v - lo) / (hi - lo || 1))].map((x) => x.toFixed(1));
    const root = svg('svg', { viewBox: `0 0 ${w} ${h}`, class: 'spark', 'aria-hidden': 'true' });
    const [x, y] = point(at.at(-1));
    root.append(svg('polyline', { points: at.map((p) => point(p).join(',')).join(' ') }), svg('circle', { cx: x, cy: y, r: 1.9 }));
    return root;
  };
  const stats = (data) => {
    const all = itemsOf(data, true), items = all.slice(0, 24);
    if (!items.length) throw new Error('A list of { label, value }.');
    const node = el('div', 'stats');
    const said = (v) => (typeof v === 'number' ? full(v) : words(v, 40));
    // Three short ones stand side by side, any others in pairs.
    if (items.length % 3 === 0 && items.every((x) => wide(said(x.value), 19) < 92 && !x.trend)) node.classList.add('three');
    for (const x of items) {
      const tile = node.appendChild(el('div', 'stat'));
      inline(tile.appendChild(el('p', 'stat-label')), words(x.label ?? x.title, 80));
      const line = tile.appendChild(el('div', 'stat-line'));
      line.append(el('b', null, said(x.value) || '–'));
      const trend = spark(listOf(x.trend, 200).map(number));
      if (trend) line.append(trend);
      const change = typeof x.change === 'number' ? (x.change > 0 ? '+' : '') + full(x.change) : words(x.change, 40);
      const note = words(x.note, 120);
      if (change || note) {
        const under = tile.appendChild(el('p', 'stat-note'));
        // Whether a change is good news is said by whoever wrote it: a higher price isn't.
        if (change) under.append(el('span', x.good === true ? 'change good' : x.good === false ? 'change bad' : 'change', change));
        if (note) inline(under.appendChild(el('span')), note);
      }
    }
    return leftOut(node, all.length - items.length);
  };

  // ---- Cards --------------------------------------------------------------------------------------------------------
  // Things to choose between: [{ title, url, value, note, text, facts: { name: value }, badge }]
  const factsOf = (x) => (Array.isArray(x.facts) ? x.facts.map((f) => (Array.isArray(f) ? f : [f && (f.label ?? f.name), f && f.value])) : Object.entries(x.facts && typeof x.facts === 'object' ? x.facts : {}));
  const cards = (data) => {
    const all = itemsOf(data), items = all.slice(0, 60);
    if (!items.length) throw new Error('A list of { title, … }.');
    const node = el('div', 'cards');
    for (const x of items) {
      const card = node.appendChild(el('article', 'card'));
      const badge = words(x.badge, 40);
      if (badge) card.append(el('p', 'badge', badge));
      const head = card.appendChild(el('div', 'card-head'));
      const title = head.appendChild(el('h4'));
      const name = words(x.title ?? x.name, 160);
      const goes = linked(name, typeof x.url === 'string' ? x.url.trim() : '');
      if (goes) title.append(goes);
      else inline(title, name);
      const value = typeof x.value === 'number' ? full(x.value) : words(x.value, 40);
      if (value) head.append(el('b', null, value));
      const note = words(x.note, 200);
      if (note) inline(card.appendChild(el('p', 'card-note')), note);
      const text = words(x.text, 1200);
      if (text) inline(card.appendChild(el('p', 'card-text')), text);
      const facts = factsOf(x).slice(0, 12);
      if (facts.length) {
        const list = card.appendChild(el('dl'));
        for (const [k, v] of facts) {
          const pair = list.appendChild(el('div', words(k).length + words(v).length > 20 ? 'long' : null));
          pair.append(el('dt', null, words(k, 60)));
          inline(pair.appendChild(el('dd')), typeof v === 'number' ? full(v) : typeof v === 'boolean' ? (v ? '✓' : '–') : words(v, 160));
        }
      }
    }
    return leftOut(node, all.length - items.length);
  };

  // ---- Timeline -----------------------------------------------------------------------------------------------------
  // [{ when, title, text, state: done | now | next }]
  const timeline = (data) => {
    const all = itemsOf(data), items = all.slice(0, 200);
    if (!items.length) throw new Error('A list of { when, title }.');
    const node = el('ol', 'timeline');
    for (const x of items) {
      const state = ['done', 'now', 'next'].includes(x.state) ? x.state : '';
      const li = node.appendChild(el('li', state || null));
      const mark = li.appendChild(el('span', 'mark'));
      if (state) {
        mark.setAttribute('role', 'img');
        mark.setAttribute('aria-label', { done: s.rich_done, now: s.rich_now, next: s.rich_not_done }[state]);
      }
      const when = words(x.when ?? x.date ?? x.time, 100);
      if (when) li.append(el('time', null, when));
      inline(li.appendChild(el('h4')), words(x.title, 200));
      const text = words(x.text, 1200);
      if (text) inline(li.appendChild(el('p')), text);
    }
    if (all.length > items.length) node.append(el('li', 'more', `+${all.length - items.length}`));
    return node;
  };

  // ---- Progress -----------------------------------------------------------------------------------------------------
  // [{ label, value, of }]: of a hundred unless it says of what.
  const progress = (data) => {
    const all = data && 'value' in data ? [data] : itemsOf(data, true), items = all.slice(0, 60);
    const node = el('div', 'progress');
    for (const x of items) {
      const value = number(x.value), of = number(x.of);
      if (!known(value)) continue;
      const part = Math.min(1, Math.max(0, value / (known(of) && of > 0 ? of : 100)));
      const row = node.appendChild(el('div', part >= 1 ? 'row whole' : 'row'));
      inline(row.appendChild(el('span', 'row-label')), words(x.label ?? x.title, 120));
      row.append(el('span', 'row-value', known(of) ? `${full(value)} / ${full(of)}` : full(value) + '%'));
      const bar = row.appendChild(el('div', 'row-bar'));
      bar.setAttribute('role', 'meter');
      bar.setAttribute('aria-valuenow', String(Math.round(part * 100)));
      bar.appendChild(el('i')).style.width = (part * 100).toFixed(1) + '%';
    }
    if (!node.childElementCount) throw new Error('A list of { label, value, of }.');
    return leftOut(node, all.length - items.length);
  };

  // ---- For and against ----------------------------------------------------------------------------------------------
  // { pros: [...], cons: [...] }
  const proscons = (data) => {
    const pros = listOf(data && (data.pros ?? data.for), 100).map((t) => words(t, 600)).filter(Boolean);
    const cons = listOf(data && (data.cons ?? data.against), 100).map((t) => words(t, 600)).filter(Boolean);
    if (!pros.length && !cons.length) throw new Error('{ pros: […], cons: […] }.');
    const node = el('div', 'proscons');
    for (const [kind, name, items] of [['pros', s.rich_pros, pros], ['cons', s.rich_cons, cons]]) {
      if (!items.length) continue;
      const side = node.appendChild(el('section', kind));
      side.append(el('h4', null, name));
      const list = side.appendChild(el('ul'));
      for (const t of items) inline(list.appendChild(el('li')), t);
    }
    return node;
  };

  // ---- As words, to be copied -----------------------------------------------------------------------------------------
  // Each block with all of its data, as Markdown that reads anywhere: a chart as the table of its numbers, the others as
  // lists.
  const line = (v) => words(typeof v === 'boolean' ? (v ? '✓' : '–') : v, 1e5).replace(/\s*\n\s*/g, ' ');
  const bold = (t) => t && `**${t.replace(/\*\*/g, '')}**`;
  const bullets = (items) => items.filter(Boolean).map((t) => `- ${t}`).join('\n');
  const barred = (cells) => `| ${cells.map((t) => line(t).replace(/\\?\|/g, '\\|')).join(' | ')} |`;
  const inWords = {
    chart: (data) => {
      const { kind, title, given } = charted(data);
      const [head, ...rows] = numbers(kind, given, (v) => (known(v) ? String(v) : ''));
      head[0] = given.along;
      // What was measured names the only series, or stands with the title.
      const one = head.length === 2 && !!given.named;
      if (one) head[1] = given.named;
      const above = [bold(title), !one && given.named && `(${given.named})`].filter(Boolean).join(' ');
      return [above, [barred(head), `| --- |${' ---: |'.repeat(head.length - 1)}`, ...rows.map(barred)].join('\n')].filter(Boolean).join('\n\n');
    },
    stats: (data) => bullets(itemsOf(data, true).map((x) => {
      const change = typeof x.change === 'number' && x.change > 0 ? `+${x.change}` : line(x.change);
      const more = [change, line(x.note)].filter(Boolean).join(', ');
      return `${bold(line(x.label ?? x.title))}: ${line(x.value) || '–'}${more && ` (${more})`}`;
    })),
    cards: (data) => itemsOf(data).map((x) => {
      const name = line(x.title ?? x.name), url = line(x.url), value = line(x.value), badge = line(x.badge);
      // (A link's words are those it is shown with: none that name another place.)
      const goes = linked(name, url);
      const title = goes ? `[${goes.textContent.replace(/[[\]]/g, '\\$&')}](${/[()\s]/.test(url) ? `<${url}>` : url})` : name;
      const under = [line(x.note), line(x.text), ...factsOf(x).map(([k, v]) => `${line(k)}: ${line(v)}`)].filter(Boolean);
      return [`- ${bold(title)}${value && `: ${value}`}${badge && ` (${badge})`}`, ...under.map((t) => `  - ${t}`)].join('\n');
    }).join('\n'),
    timeline: (data) => bullets(itemsOf(data).map((x) => {
      const box = { done: '[x]', now: '[ ]', next: '[ ]' }[x.state];
      const said = [box, bold(line(x.when ?? x.date ?? x.time)), line(x.title), x.state === 'now' && `(${s.rich_now})`].filter(Boolean).join(' ');
      return said + (line(x.text) && `: ${line(x.text)}`);
    })),
    progress: (data) => bullets((data && 'value' in data ? [data] : itemsOf(data, true)).map((x) => {
      const value = number(x.value), of = number(x.of);
      return known(value) && `${line(x.label ?? x.title)}: ${known(of) ? `${value} / ${of}` : `${value}%`}`;
    })),
    proscons: (data) => [[s.rich_pros, data.pros ?? data.for], [s.rich_cons, data.cons ?? data.against]]
      .map(([name, list]) => [name, bullets(listOf(list, 1000).map(line))]).filter(([, list]) => list)
      .map(([name, list]) => `${bold(name)}\n\n${list}`).join('\n\n'),
  };

  // ---- Reading the data ---------------------------------------------------------------------------------------------
  // JSON, with the comma too many a model may leave before a bracket.
  const read = (text) => {
    try {
      return JSON.parse(text);
    } catch (e) {
      const mended = text.replace(/("(?:[^"\\]|\\.)*")|,(?=\s*[}\]])/g, (_, string) => string || '');
      if (mended === text) throw e;
      return JSON.parse(mended);
    }
  };
  // Of a list that is being written, what is whole of it.
  const soFar = (text) => {
    let depth = 0, quoted = false, end = -1;
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (quoted) {
        if (c === '\\') i++;
        else if (c === '"') quoted = false;
      } else if (c === '"') quoted = true;
      else if (c === '{' || c === '[') depth++;
      else if (c === '}' || c === ']') {
        depth--;
        if (depth === 1 && c === '}') end = i + 1;
      }
    }
    return end < 0 || !/^\s*\[/.test(text) ? null : read(text.slice(0, end) + ']');
  };

  return { chart, stats, cards, timeline, progress, proscons, read, soFar, asWords: (name, data) => inWords[name](data) };
};
