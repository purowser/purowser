// A tab the user opened behind the one they look at: what starts playing in it waits until they first go to it.
// In Purowser's world (the page's own world sees nothing of it): a media element that starts while the hold is on is
// paused at once and remembered; `__pwReleaseMedia` (the browser, when the tab first shows) plays them again.
(() => {
  if (window.__pwReleaseMedia) return;
  const held = new Set();
  let holding = true;
  const onPlay = (e) => {
    const m = e.target;
    if (!holding || !(m instanceof HTMLMediaElement)) return;
    held.add(m);
    m.pause();
  };
  document.addEventListener('play', onPlay, true);
  window.__pwReleaseMedia = () => {
    holding = false;
    document.removeEventListener('play', onPlay, true);
    const n = held.size;
    for (const m of held) if (m.isConnected && m.paused) m.play().catch(() => {});
    held.clear();
    return String(n);
  };
})();
