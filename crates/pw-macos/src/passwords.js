// The user's passwords, in Purowser's own content world, main frame only, on the user's tabs.
// It tells the browser when a sign-in form is sent (username, password) and where a sign-in field is pressed (for
// the fill menu), and fills a form when the browser asks. The page's scripts never see any of it.
(() => {
  if (window.__pwPasswords) return;
  window.__pwPasswords = true;
  const post = (m) => {
    try {
      webkit.messageHandlers.pwPasswords.postMessage(JSON.stringify(m));
    } catch (_) {}
  };
  const shown = (el) => el && el.isConnected && !el.disabled && el.getClientRects().length > 0;
  const textTypes = ['text', 'email', 'tel', ''];
  const passwordFields = (scope) =>
    [...(scope || document).querySelectorAll('input[type=password]')].filter(shown);
  const scopeOf = (el) => (el && (el.form || (el.closest && el.closest('form')))) || document;
  // The username: a field marked as one, else the last text field before the password.
  const usernameFor = (pw) => {
    const inputs = [...scopeOf(pw).querySelectorAll('input')].filter(
      (i) => shown(i) && textTypes.includes((i.getAttribute('type') || 'text').toLowerCase())
    );
    const marked = inputs.find((i) => /username|email/.test(i.autocomplete || ''));
    if (marked) return marked;
    let before = null;
    for (const i of inputs) {
      if (i.compareDocumentPosition(pw) & Node.DOCUMENT_POSITION_FOLLOWING) before = i;
    }
    return before;
  };
  let last = '';
  const sent = (from) => {
    const pws = passwordFields(scopeOf(from)).filter((p) => p.value);
    if (!pws.length) return;
    // A sign-up or a change of password: the last field holds the new one.
    const pw = pws[pws.length - 1];
    const user = usernameFor(pws[0]);
    const username = user ? user.value.trim() : '';
    const key = username + '\u0000' + pw.value;
    if (key === last) return;
    last = key;
    post({ kind: 'sent', username, password: pw.value });
  };
  // The user's own acts only (`isTrusted`): a page can't make the browser offer, or open the fill menu, by itself.
  // A submit is trusted only when the user sent the form (a script's `form.submit()` fires none).
  document.addEventListener('submit', (e) => e.isTrusted && sent(e.target), true);
  document.addEventListener(
    'keydown',
    (e) => {
      if (!e.isTrusted) return;
      if (e.key === 'Enter' && e.target instanceof HTMLInputElement && passwordFields(scopeOf(e.target)).length) {
        sent(e.target);
      }
    },
    true
  );
  document.addEventListener(
    'click',
    (e) => {
      if (!e.isTrusted) return;
      // A button that sends: a submit button, or a plain `<button>` (submit by default). Not one marked
      // `type=button`, such as a "show password" eye beside the field.
      const b = e.target.closest && e.target.closest('button, input[type=submit], [role=button]');
      if (!b) return;
      const type = (b.getAttribute('type') || '').toLowerCase();
      if (b.tagName === 'BUTTON' && type && type !== 'submit') return;
      if (passwordFields(scopeOf(b)).some((p) => p.value)) sent(b);
    },
    true
  );
  // A press in a sign-in field: where it is, for the browser's fill menu.
  let pressed = null;
  document.addEventListener(
    'mousedown',
    (e) => {
      if (!e.isTrusted) return;
      const t = e.target;
      if (!(t instanceof HTMLInputElement)) return;
      const pws = passwordFields(scopeOf(t));
      if (!pws.length) return;
      if (t.type !== 'password' && usernameFor(pws[0]) !== t) return;
      pressed = t;
      const r = t.getBoundingClientRect();
      post({ kind: 'field', x: r.left, y: r.bottom, w: r.width });
    },
    true
  );
  // The browser fills: the value setter of the element's prototype (frameworks that track `value` see the change),
  // then input and change events.
  window.__pwFill = (host, username, password) => {
    // Still the page the browser checked (a navigation may have happened since).
    if (location.host !== host) return false;
    const scope = pressed && pressed.isConnected ? scopeOf(pressed) : document;
    const pws = passwordFields(scope).length ? passwordFields(scope) : passwordFields(document);
    if (!pws.length) return false;
    const pw = pressed && pressed.type === 'password' && pws.includes(pressed) ? pressed : pws[0];
    const user = usernameFor(pw);
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    const set = (el, v) => {
      setter.call(el, v);
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
    };
    if (user && username) set(user, username);
    set(pw, password);
    return true;
  };
})();
