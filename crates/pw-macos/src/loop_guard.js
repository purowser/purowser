// Settings → "Keep a page's runaway scripts from filling memory", in the page's own world, every
// frame, before the page's scripts. An observer whose callbacks keep coming back with no task in between (a
// thousand calls that together took over a quarter of a second) gets its next call in a later task: the loop goes
// on, but the page's thread returns to its run loop, so the engine frees what each turn left behind and the page
// can be drawn and closed. The first time, what looped is handed to `loop_report.js` (the callback's source, where
// the observer was made, what changed).
(() => {
  const Native = MutationObserver;
  const LIMIT = 1000, BUDGET = 250, KEY = '__pwLoopGuard';
  let run = 0, since = 0, armed = false, told = false;
  const channel = new MessageChannel();
  channel.port1.onmessage = () => { run = 0; armed = false; };
  const generations = new WeakMap(), made = new WeakMap();
  const describe = (node) => {
    try {
      const el = node.nodeType === 1 ? node : node.parentElement;
      return el ? el.cloneNode(false).outerHTML.slice(0, 300) : String(node.nodeName);
    } catch (_) { return '?'; }
  };
  const tell = (callback, records, self) => {
    told = true;
    try {
      const report = {
        url: location.href,
        top: window === top,
        turns: run,
        ms: Math.round(performance.now() - since),
        callback: String(callback).slice(0, 6000),
        made: String((made.get(self) || {}).stack || '').slice(0, 3000),
        records: Array.prototype.slice.call(records, 0, 5).map((r) => ({
          type: r.type, attribute: r.attributeName, was: r.oldValue && String(r.oldValue).slice(0, 200),
          target: describe(r.target),
        })),
      };
      sessionStorage.setItem(KEY, JSON.stringify(report));
      dispatchEvent(new Event('pw-loop-guard'));
    } catch (_) {}
  };
  class Guarded extends Native {
    constructor(callback) {
      if (typeof callback !== 'function') { super(callback); return; }
      super((records, self) => {
        if (!armed) { armed = true; since = performance.now(); channel.port2.postMessage(0); }
        if (++run > LIMIT && performance.now() - since > BUDGET) {
          if (!told) tell(callback, records, self);
          const generation = generations.get(self) || 0;
          setTimeout(() => {
            if ((generations.get(self) || 0) === generation) callback.call(self, records, self);
          }, 0);
          return;
        }
        callback.call(self, records, self);
      });
      made.set(this, new Error());
    }
    disconnect() {
      generations.set(this, (generations.get(this) || 0) + 1);
      return super.disconnect();
    }
  }
  Object.defineProperty(Guarded, 'name', { value: 'MutationObserver' });
  window.MutationObserver = Guarded;
  if ('WebKitMutationObserver' in window) window.WebKitMutationObserver = Guarded;
})();
