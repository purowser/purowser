// A card number the user gives a page is not for an agent to read back from the request that carries it.
// In Purowser's own content world, in every frame: a field whose value is a card number by its digits (14 to 19 of
// them, the check digit right) is told to the browser when the field is left, Enter is pressed in it or its form is
// sent, and once for what the page filled in itself. The browser masks it from then on in everything agents read
// of pages and of the traffic. The page's scripts never see any of this.
(() => {
  if (globalThis.__pwCardWatch) return;
  globalThis.__pwCardWatch = true;
  const told = new Set();
  const checks = (digits) => {
    let sum = 0;
    for (let i = 0; i < digits.length; i++) {
      let d = digits.charCodeAt(digits.length - 1 - i) - 48;
      if (i % 2 === 1) {
        d *= 2;
        if (d > 9) d -= 9;
      }
      sum += d;
    }
    return sum % 10 === 0;
  };
  const tell = (el) => {
    const value = el && typeof el.value === 'string' ? el.value.trim() : '';
    if (value.length < 14 || value.length > 40) return;
    const digits = value.replace(/[\s.\-]/g, '');
    // A handful per document: a page that fills fields with numbers of this shape doesn't get to grow the list.
    if (told.size >= 8 || !/^\d{14,19}$/.test(digits) || told.has(digits) || !checks(digits)) return;
    told.add(digits);
    try {
      webkit.messageHandlers.pwCard.postMessage(value);
    } catch (_) {}
  };
  const first = (e) => (e.composedPath && e.composedPath()[0]) || e.target;
  const all = (scope) => {
    try {
      for (const el of scope.querySelectorAll('input, textarea')) tell(el);
    } catch (_) {}
  };
  addEventListener('focusout', (e) => tell(first(e)), true);
  addEventListener('change', (e) => tell(first(e)), true);
  addEventListener('keydown', (e) => e.key === 'Enter' && tell(first(e)), true);
  addEventListener('submit', (e) => all(first(e)), true);
  // What the page filled in itself (a card it keeps).
  const filled = () => all(document);
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', filled, { once: true });
  else filled();
})();
