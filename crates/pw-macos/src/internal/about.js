// purowser://about: which Purowser this is, what it runs on, how it updates, where it keeps its things, and the
// licences it comes with.
'use strict';
// (After shell.js.)

let info = {};

function fact(name, value, button) {
  $('facts').appendChild(el('dt', '', name));
  const dd = el('dd', '', value);
  if (button) dd.appendChild(button);
  $('facts').appendChild(dd);
}

function smallButton(label, route, done) {
  const b = el('button', '', label);
  b.type = 'button';
  b.addEventListener('click', async () => {
    try {
      await api('/api/' + route, {});
      if (done) done(b);
    } catch (e) { /* nothing happened */ }
  });
  return b;
}

function details() {
  const lines = [['Purowser', info.version + (info.commit ? ' (' + info.commit + ')' : '')]];
  for (const [name, value] of rows()) lines.push([name, value]);
  return lines.map(([n, v]) => n + ': ' + v).join('\n');
}

function rows() {
  const out = [];
  if (info.commit) out.push([S.build, info.commit + (info.date ? ', ' + formatDate(info.date) : '')]);
  out.push([S.engine, info.engine]);
  if (info.safari) out.push([S.safari, info.safari]);
  out.push([S.system, info.system]);
  out.push([S.chip, info.chip === 'apple' ? 'Apple silicon' : 'Intel']);
  return out;
}

function formatDate(day) {
  const [y, m, d] = day.split('-').map(Number);
  return new Intl.DateTimeFormat(S.lang, { day: 'numeric', month: 'long', year: 'numeric' }).format(new Date(y, m - 1, d));
}

async function start() {
  await loadStrings();
  info = await api('/api/info', {});
  $('icon').src = info.icon;
  $('lede').textContent = S.lede;
  $('version').textContent = S.version + ' ' + info.version;
  for (const [name, value] of rows()) fact(name, value);
  fact(S.updates, info.updates ? S.updates_on : S.updates_off,
    info.updates ? smallButton(S.check_now, 'check_updates') : null);
  fact(S.profile, info.profile, info.profile ? smallButton(S.show_in_finder, 'show_profile') : null);
  fact(S.licence, 'Apache-2.0');

  const copy = $('copy');
  copy.textContent = S.copy;
  copy.addEventListener('click', () => {
    const area = $('details');
    area.value = details();
    area.select();
    const done = document.execCommand('copy');
    window.getSelection().removeAllRanges();
    if (done) {
      copy.textContent = S.copied;
      setTimeout(() => { copy.textContent = S.copy; }, 1600);
    }
  });
  $('source').textContent = S.source;
  $('source').href = info.source;
  $('report').textContent = S.report;
  $('report').href = info.report;

  for (const [name, text] of [[S.licence_text, info.licence], [S.notices, info.notices]]) {
    if (!text) continue;
    const d = el('details');
    d.appendChild(el('summary', '', name));
    d.appendChild(el('pre', 'legal', text));
    $('legal').appendChild(d);
  }
}

start();
