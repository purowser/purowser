// Observe mode's hooks: in the page's own world, from the start of each document, while an agent turned
// observe mode on for its tab. They report what the page does (requests, listeners, history, storage) to
// Purowser and change nothing else. They try to look native: wrappers are methods (no `prototype`), keep the
// original's name and length, and Function.prototype.toString shows the original's source. Reports go out as DOM
// events with a name random per page (`__PW_EVENT__`), which a bridge in Purowser's own world forwards: no message
// handler shows in the page's world.
(() => {
  const name = '__PW_EVENT__';
  const dispatch = EventTarget.prototype.dispatchEvent;
  const Custom = CustomEvent;
  const send = (m) => {
    try {
      dispatch.call(document, new Custom(name, { detail: JSON.stringify(m) }));
    } catch (e) {
      // Reporting never breaks the page.
    }
  };
  const originals = new WeakMap();
  const nativeToString = Function.prototype.toString;
  const define = (obj, key, value) => {
    const d = Object.getOwnPropertyDescriptor(obj, key);
    Object.defineProperty(obj, key, Object.assign({}, d, { value }));
  };
  const wrap = (obj, key, before) => {
    const orig = obj[key];
    if (typeof orig !== 'function') return;
    const w = {
      [key](...args) {
        try {
          before.call(this, ...args);
        } catch (e) {
          // Reporting never breaks the page.
        }
        return orig.apply(this, args);
      },
    }[key];
    Object.defineProperty(w, 'length', { value: orig.length });
    originals.set(w, orig);
    define(obj, key, w);
  };
  const toString = {
    toString() {
      return nativeToString.call(originals.get(this) || this);
    },
  }.toString;
  originals.set(toString, nativeToString);
  define(Function.prototype, 'toString', toString);

  const url = (u) => {
    try {
      return String(u && u.url ? u.url : u);
    } catch (e) {
      return '';
    }
  };
  wrap(window, 'fetch', function (input, init) {
    send({ kind: 'fetch', url: url(input), method: (init && init.method) || 'GET' });
  });
  wrap(XMLHttpRequest.prototype, 'open', function (method, u) {
    send({ kind: 'xhr', url: url(u), method });
  });
  const CLICKY = new Set(['click', 'mousedown', 'mouseup', 'pointerdown', 'pointerup', 'touchstart', 'keydown']);
  wrap(EventTarget.prototype, 'addEventListener', function (type) {
    if (CLICKY.has(type) && this instanceof Element) send({ kind: 'listener', type, tag: this.tagName });
  });
  wrap(History.prototype, 'pushState', function (s, t, u) {
    send({ kind: 'history', how: 'push', url: u ? url(u) : location.href });
  });
  wrap(History.prototype, 'replaceState', function (s, t, u) {
    send({ kind: 'history', how: 'replace', url: u ? url(u) : location.href });
  });
  wrap(Storage.prototype, 'setItem', function (k) {
    send({ kind: 'storage', key: String(k), area: this === window.localStorage ? 'local' : 'session' });
  });
  wrap(WebSocket.prototype, 'send', function (data) {
    send({ kind: 'websocket', url: this.url, size: data && data.length });
  });
})();
