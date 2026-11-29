// The loop guard's messenger, in Purowser's world (the page's world has no way to the browser): what
// `loop_guard.js` left for it goes to the browser, once, and is taken out of the page's storage.
addEventListener('pw-loop-guard', () => {
  try {
    const report = sessionStorage.getItem('__pwLoopGuard');
    if (!report) return;
    sessionStorage.removeItem('__pwLoopGuard');
    webkit.messageHandlers.pwLoop.postMessage(report.slice(0, 65536));
  } catch (_) {}
});
