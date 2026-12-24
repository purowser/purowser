// A user's page changing its own icon after it loaded (an unread badge, a status dot), in Purowser's content
// world, main frame only. It tells the browser the new `<link rel=icon>` address; the first one is fetched by the
// browser itself when the page loads.
//
// The page's icon is the last icon link declared, as browsers take it: a site may keep a fixed link first and
// add or change another after it for the state of the moment, and the first then never changes.
(() => {
  // As the window's own: an element of the page with that name would stand in for it.
  if (Object.hasOwn(window, '__pwIconWatch')) return;
  window.__pwIconWatch = true;
  const current = () => {
    const links = document.querySelectorAll('link[rel~="icon" i]');
    return links.length ? links[links.length - 1].href : '';
  };
  let last = current();
  let timer = 0;
  // A badge that blinks reports at most twice a second: the latest icon, once it settles.
  const report = () => {
    timer = 0;
    const now = current();
    if (now === last) return;
    last = now;
    try {
      webkit.messageHandlers.pwIcon.postMessage(now);
    } catch (_) {}
  };
  const check = () => {
    if (!timer) timer = setTimeout(report, 500);
  };
  new MutationObserver(check).observe(document.head || document.documentElement, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ['href', 'rel'],
  });
})();
