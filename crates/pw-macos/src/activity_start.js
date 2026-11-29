// Purowser's world, at the start of every document of an agent's tab: when the page last changed and last got a
// response, from its first moment. The helpers (`control.js`) are defined on their first call, often only once the
// page is ready; a tracker started then counted that moment as the last change, and the next look waited for quiet
// that had long been there (~250 ms on a static page). Their tracker starts from these times instead.
(() => {
  if (globalThis.__pwEarly) return;
  const DATA = new Set(['fetch', 'xmlhttprequest', 'script']);
  const at = performance.now();
  const early = { dom: at, net: at, data: at };
  globalThis.__pwEarly = early;
  try {
    new MutationObserver(() => { early.dom = performance.now(); })
      .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  } catch (e) {}
  try {
    new PerformanceObserver((list) => {
      const t = performance.now();
      early.net = t;
      if (list.getEntries().some((e) => DATA.has(e.initiatorType))) early.data = t;
    }).observe({ type: 'resource', buffered: true });
  } catch (e) {}
})();
