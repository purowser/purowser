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
  // The page keeps the engine's own `MutationObserver`: the same function to look at (its source, name, length and
  // prototype), making the engine's own observers. Only what happens when it is called differs, and that goes through
  // proxies, which behave as the functions they stand for; a subclass in its place would read as page script to any
  // script that looks.
  const guarded = (callback) => function (records, self) {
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
  };
  const Guarded = new Proxy(Native, {
    construct(target, args, newTarget) {
      const callback = args[0];
      const rest = typeof callback === 'function' ? [guarded(callback), ...Array.prototype.slice.call(args, 1)] : args;
      const observer = Reflect.construct(target, rest, newTarget === Guarded ? target : newTarget);
      if (typeof callback === 'function') made.set(observer, new Error());
      return observer;
    },
  });
  const disconnect = Native.prototype.disconnect;
  const own = (object, key, value) =>
    Object.defineProperty(object, key, Object.assign({}, Object.getOwnPropertyDescriptor(object, key), { value }));
  const disconnecting = new Proxy(disconnect, {
    apply(target, self, args) {
      if (self && typeof self === 'object') generations.set(self, (generations.get(self) || 0) + 1);
      return Reflect.apply(target, self, args);
    },
  });
  own(Native.prototype, 'disconnect', disconnecting);
  own(Native.prototype, 'constructor', Guarded);
  // A proxy's source reads as a proxy's: asked for theirs, the two show the functions they stand for (and the
  // function that answers shows the engine's own). A frame's own `toString`, asked about this window's, still tells.
  const sources = new WeakMap([[Guarded, Native], [disconnecting, disconnect]]);
  const nativeToString = Function.prototype.toString;
  const toString = {
    toString() {
      return nativeToString.call(sources.get(this) || this);
    },
  }.toString;
  sources.set(toString, nativeToString);
  own(Function.prototype, 'toString', toString);
  own(window, 'MutationObserver', Guarded);
  if ('WebKitMutationObserver' in window) own(window, 'WebKitMutationObserver', Guarded);
})();
