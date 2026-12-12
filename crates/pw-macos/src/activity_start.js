// Purowser's world, at the start of every document of an agent's tab: when the page last changed and last got a
// response, from its first moment. The helpers (`control.js`) are defined on their first call, often only once the
// page is ready; a tracker started then counted that moment as the last change, and the next look waited for quiet
// that had long been there (~250 ms on a static page). Their tracker starts from these times instead.
(() => {
  if (globalThis.__pwEarly) return;
  const DATA = new Set(['fetch', 'xmlhttprequest', 'script']);
  const at = performance.now();
  // `done`: the data requests that ended lately, each as its address, when it began and when it ended. The browser
  // itself is told nothing of one answered "not modified" (`endedOf` in `control.js`, which adds the request a
  // record answered for).
  const early = { dom: at, net: at, data: at, done: [] };
  globalThis.__pwEarly = early;
  try {
    new MutationObserver(() => { early.dom = performance.now(); })
      .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  } catch (e) {}
  try {
    new PerformanceObserver((list) => {
      const t = performance.now();
      early.net = t;
      for (const e of list.getEntries()) {
        if (!DATA.has(e.initiatorType)) continue;
        early.data = t;
        early.done.push([e.name, e.startTime, e.responseEnd || t]);
        if (early.done.length > 64) early.done.shift();
      }
    }).observe({ type: 'resource', buffered: true });
  } catch (e) {}
})();
