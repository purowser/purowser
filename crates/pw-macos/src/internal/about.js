// purowser://about: which Purowser this is, on what, and the licences it comes with.
'use strict';
// (After shell.js.)

async function start() {
  await loadStrings();
  const info = await api('/api/info', {});
  $('lede').textContent = S.lede;
  const facts = [[S.version, info.version], [S.engine, info.engine], [S.system, info.system], [S.licence, 'Apache-2.0']];
  for (const [name, value] of facts) {
    $('facts').appendChild(el('dt', '', name));
    $('facts').appendChild(el('dd', '', value));
  }
  for (const [name, text] of [[S.licence_text, info.licence], [S.notices, info.notices]]) {
    if (!text) continue;
    const d = el('details');
    d.appendChild(el('summary', '', name));
    d.appendChild(el('pre', 'legal', text));
    $('legal').appendChild(d);
  }
}

start();
