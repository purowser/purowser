// Purowser control helpers. Runs only in Purowser's own content world: invisible to page scripts.
// Defined once per world; each call is `return JSON.stringify(globalThis.__pw.<op>(arg))`.
if (!Object.hasOwn(globalThis, '__pw')) {
  // The page's names stand in for a document's own properties in every world (`<img name=querySelector>` makes
  // `document.querySelector` the picture), and a form's fields for the form's (`<input name=getAttribute>`): one such
  // name would stop every helper on the page. The helpers reach them through their prototypes: `pageDoc` for the
  // document, `realDoc` for an element's, `attrOf` for an attribute. A stand-in is never kept or compared, only read.
  // A window has its elements' names too (`<div id=__pw>`), after what is its own or its prototypes': what the browser
  // keeps there is asked for as the window's own.
  const ownProp = (o, k) => {
    for (let p = Object.getPrototypeOf(o); p; p = Object.getPrototypeOf(p)) {
      const d = Object.getOwnPropertyDescriptor(p, k);
      if (d) return d;
    }
    return undefined;
  };
  const realOf = (o) => {
    const bound = new Map();
    const descs = new Map(); // a document's prototypes don't change: each property looked up once
    return new Proxy(o, {
      get(t, k) {
        let d = descs.get(k);
        if (d === undefined) {
          d = ownProp(t, k) || null;
          descs.set(k, d);
        }
        if (!d) return t[k];
        if (d.get) return d.get.call(t);
        if (typeof d.value !== 'function') return d.value;
        let f = bound.get(k);
        if (!f) { f = d.value.bind(t); bound.set(k, f); }
        return f;
      },
    });
  };
  const realDocs = new WeakMap();
  const realDoc = (d) => {
    let r = realDocs.get(d);
    if (!r) { r = realOf(d); realDocs.set(d, r); }
    return r;
  };
  const pageDoc = realDoc(document);
  // What a point is asked of: an element's shadow root (a page can't name its properties), else its document.
  const hitRoot = (root) => (kindOf(root) === 11 ? root : realDoc(kindOf(root) === 9 ? root : document));
  const ELEMENT_GET_ATTRIBUTE = Element.prototype.getAttribute;
  const ELEMENT_QS = Element.prototype.querySelector;
  // A node's kind, asked of Node's own getter: true of a node of this page's frames too (`instanceof` isn't: each
  // frame has its own `Element`), and past a form field named `nodeType`.
  const NODE_TYPE = Object.getOwnPropertyDescriptor(Node.prototype, 'nodeType').get;
  const kindOf = (n) => {
    if (!n || typeof n !== 'object') return 0;
    try {
      return NODE_TYPE.call(n);
    } catch (e) {
      return 0;
    }
  };
  const attrOf = (el, name) => (kindOf(el) === 1 ? ELEMENT_GET_ATTRIBUTE.call(el, name) : null);
  // A node's parent element, asked of Node's own getter: a form's field named `parentElement` would answer for the
  // form, and a walk up from inside that form would go between the two for ever.
  const NODE_PARENT = Object.getOwnPropertyDescriptor(Node.prototype, 'parentElement').get;
  const parentOf = (n) => (n == null ? null : NODE_PARENT.call(n));
  // A root to search (a document, a shadow root or an element), a document's through its prototypes.
  const R = (root) => (kindOf(root) === 9 ? realDoc(root) : root);
  const ELEMENT_CLOSEST = Element.prototype.closest;
  const ELEMENT_MATCHES = Element.prototype.matches;
  const ELEMENT_QSA = Element.prototype.querySelectorAll;
  const closestOf = (el, sel) => (kindOf(el) === 1 ? ELEMENT_CLOSEST.call(el, sel) : null);
  const matchesOf = (el, sel) => kindOf(el) === 1 && ELEMENT_MATCHES.call(el, sel);
  // A search in a root: an element's through Element's own, a document's through its prototypes, a shadow root as is.
  const qsOf = (root, sel) => (kindOf(root) === 1 ? ELEMENT_QS.call(root, sel) : R(root).querySelector(sel));
  const qsaOf = (root, sel) => (kindOf(root) === 1 ? ELEMENT_QSA.call(root, sel) : R(root).querySelectorAll(sel));
  // A form's fields stand in for the form's own properties (`<input name=tagName>` makes `form.tagName` the field,
  // `name=contains` its `contains`): what the helpers read of any element they meet goes through Element's and Node's
  // own getters and methods, as `parentOf` does. A field named after one would otherwise blind or stop them there.
  const protoGet = (proto, k) => {
    for (let p = proto; p; p = Object.getPrototypeOf(p)) {
      const d = Object.getOwnPropertyDescriptor(p, k);
      if (d) return d.get;
    }
    return undefined;
  };
  const ELEMENT_TAG = protoGet(Element.prototype, 'tagName');
  const ELEMENT_LOCAL_NAME = protoGet(Element.prototype, 'localName');
  const ELEMENT_CHILDREN = protoGet(Element.prototype, 'children');
  const ELEMENT_RECT = Element.prototype.getBoundingClientRect;
  const ELEMENT_RECTS = Element.prototype.getClientRects;
  const RANGE_RECTS = Range.prototype.getClientRects;
  const NODE_ROOT = Node.prototype.getRootNode;
  const NODE_CONTAINS = Node.prototype.contains;
  const tagOf = (el) => (kindOf(el) === 1 ? ELEMENT_TAG.call(el) : '');
  const localOf = (el) => (kindOf(el) === 1 ? ELEMENT_LOCAL_NAME.call(el) : '');
  const childrenOf = (n) => (kindOf(n) === 1 ? ELEMENT_CHILDREN.call(n) : R(n).children);
  const rectOf = (el) => ELEMENT_RECT.call(el);
  const rectsOf = (el) => ELEMENT_RECTS.call(el);
  const rootOf = (n) => NODE_ROOT.call(n);
  const containsOf = (a, b) => kindOf(a) !== 0 && kindOf(b) !== 0 && NODE_CONTAINS.call(a, b);
  const NODE_OWNER_DOCUMENT = protoGet(Node.prototype, 'ownerDocument');
  const NODE_TEXT = protoGet(Node.prototype, 'textContent');
  const NODE_CONNECTED = protoGet(Node.prototype, 'isConnected');
  const HTML_INNER_TEXT = protoGet(HTMLElement.prototype, 'innerText');
  const ELEMENT_HAS_ATTRIBUTE = Element.prototype.hasAttribute;
  const EVENT_DISPATCH = EventTarget.prototype.dispatchEvent;
  const docOf = (n) => (kindOf(n) === 0 ? null : NODE_OWNER_DOCUMENT.call(n));
  const textOf = (n) => (kindOf(n) === 0 ? null : NODE_TEXT.call(n));
  const connectedOf = (n) => kindOf(n) !== 0 && NODE_CONNECTED.call(n);
  // An element's rendered text (undefined for one that has none, an SVG element's: as reading it would give).
  const innerTextOf = (el) => {
    if (kindOf(el) !== 1) return undefined;
    try {
      return HTML_INNER_TEXT.call(el);
    } catch (e) {
      return undefined;
    }
  };
  const hasAttrOf = (el, name) => kindOf(el) === 1 && ELEMENT_HAS_ATTRIBUTE.call(el, name);
  const dispatchOf = (target, event) => EVENT_DISPATCH.call(target, event);
  // Fields the browser typed a saved password into (act.fill_credential): their value is never read back, even if
  // the site turns the field into a text box (a "show password" button). In this world only: the page can't see it.
  const secretFields = new WeakSet();
  // A field whose value is never read back: a password, a payment card's number, expiry or security code, a one-time
  // code, or one the browser filled with a saved password.
  const SECRET_AUTOCOMPLETE = /(^|\s)(cc-number|cc-csc|cc-exp(-month|-year)?|one-time-code|current-password|new-password)(\s|$)/i;
  // What kind of field an element is, for every place that asks: the guard on typing (`stepFacts`), the values never
  // read back (`isSecret`) and the challenge a page shows. A page says it in many ways: `autocomplete`; the field's
  // own names (`name`, `id`, its label, its placeholder), in its code's spelling (`billing_card_number`,
  // `creditCardNumber`, `cvv2`) or in words, in several languages; or only by its shape (a row of one-character
  // boxes, a placeholder of digit groups). Erring to "it is one" costs a question; the other way, a card number typed
  // or read by an agent.
  const saidOf = (text) => String(text || '')
    .replace(/([a-z\d])([A-Z])/g, '$1 $2').replace(/([A-Za-z])(\d)/g, '$1 $2').replace(/(\d)([A-Za-z])/g, '$1 $2')
    .normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/[ıİ]/g, 'i').replace(/ß/g, 'ss')
    .toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();
  const CARD_NUMBER = new RegExp('\\b(' + [
    '(credit |debit |bank |kredi |banka )?(card|cc|kart|karti|karte|carte|tarjeta|cartao|carta|kaart) ?(number|num|no|nr|numarasi|numara|nummer|numero|numer)',
    'cardnumber|ccnumber|ccnum|cardnum|cardno|ccno|kartno|kartnumarasi|kartennummer|kreditkartennummer|primary account number',
  ].join('|') + ')\\b');
  const CARD_ALONE = /^((credit|debit|bank|payment) card|card|cc|kredi karti|banka karti|kart|kreditkarte|karte|carte (bancaire|de credit)|tarjeta( de (credito|debito))?|cartao( de credito)?|carta di credito|creditcard)( no| number| numarasi)?$/;
  const CARD_CODE = /\b(cvv|cvc|csc|cvn|cvv2|cvc2|card (security |verification )?code|card verification|security code|guvenlik kodu|kartenprufnummer|prufnummer|prufziffer|sicherheitscode|cryptogramme|code de securite|codigo de seguridad|codice di sicurezza|veiligheidscode)\b/;
  const CARD_EXPIRY = /\b(exp|expiry|expiration|expires|expire|valid thru|valid until|good thru|son kullanma|skt|ablaufdatum|gultig bis|date d expiration|vencimiento|caducidad|scadenza|validade|vervaldatum|(mm|aa) ?(yy|yyyy|aa|jj))\b/;
  const CODE_CLASS = /\b(otp\w*|\w+otp|pin ?input|verification ?code)\b/;
  const ONE_CODE = /\b(otp\w*|\w+otp|pin ?input|mfa|2 ?fa|tfa|two (factor|step)|2 step|one ?time|(verification|verify|confirmation|auth|authentication|authenticator|login|sign in|security|sms|email|e mail|text|6 digit) (code|kod|kodu|pin)|authenticator|dogrulama kodu|onay kodu|tek kullanimlik|sms kodu|guvenlik kodu|bestatigungscode|einmalcode|einmalpasswort|code de verification|code de confirmation|codigo de verificacion|codice di verifica|verificatiecode|digit \d|(pin|code|digit|character|otp|hane|rakam) \d of \d)\b/;
  const DIGIT_GROUPS = /^\s*([\d•*x#_○●·]{4}[\s-]?){3,4}[\d•*x#_○●·]{0,4}\s*$/i;
  const fieldKinds = new WeakMap();
  const fieldKindOf = (el) => {
    if (kindOf(el) !== 1) return { kind: '', secret: false };
    const tag = tagOf(el);
    const type = (attrOf(el, 'type') || '').toLowerCase();
    const ac = (attrOf(el, 'autocomplete') || '').toLowerCase();
    if ((tag === 'INPUT' && type === 'password') || /(^|\s)(current|new)-password(\s|$)/.test(ac)) return { kind: 'password', secret: true };
    if (/(^|\s)one-time-code(\s|$)/.test(ac)) return { kind: 'code', secret: true };
    // The holder's name and the card's type are a card's, by the page's own word, and no secret.
    if (/(^|\s)cc-/.test(ac)) return { kind: 'card', secret: SECRET_AUTOCOMPLETE.test(ac) };
    if (tag !== 'INPUT' && tag !== 'TEXTAREA' && !el.isContentEditable) return { kind: '', secret: false };
    if (tag === 'INPUT' && /^(hidden|checkbox|radio|submit|button|reset|image|file|range|color|date|datetime-local|time|search|url|email)$/.test(type)) return { kind: '', secret: false };
    const placeholder = attrOf(el, 'placeholder') || '';
    // Each name by itself: the words of two of them ("input-text" and "Code postal") never make a third thing.
    const names = [attrOf(el, 'name'), el.id, attrOf(el, 'aria-label'), placeholder, attrOf(el, 'title'),
      attrOf(el, 'data-testid'), attrOf(el, 'data-test'), attrOf(el, 'data-elements-stable-field-name'),
      attrOf(el, 'data-fieldtype'), name(el)].filter(Boolean).map(saidOf);
    const says = (re) => names.some((n) => re.test(n));
    // A field whose whole name is the card ("Credit card:", `name=card`) is its number.
    // Its class is a name of its own, read for what only a card's or a code's field is called there (`card-number`,
    // `cvv`, a library's code boxes): never for a word that needs another beside it.
    const klass = saidOf(attrOf(el, 'class'));
    if (says(CARD_NUMBER) || DIGIT_GROUPS.test(placeholder) || says(CARD_ALONE) || CARD_NUMBER.test(klass)) return { kind: 'card', secret: true };
    if (says(ONE_CODE) || says(ONE_TIME) || CODE_CLASS.test(klass)) return { kind: 'code', secret: true };
    if (says(CARD_CODE) || says(CARD_EXPIRY) || CARD_CODE.test(klass)) return { kind: 'card', secret: true };
    // A row of one-character boxes (four to eight of them): a code typed a digit a box.
    if (tag === 'INPUT' && attrOf(el, 'maxlength') === '1') {
      for (let box = parentOf(el), i = 0; box && kindOf(box) === 1 && i < 3; box = parentOf(box), i++) {
        const n = qsaOf(box, 'input[maxlength="1"]').length;
        if (n >= 4 && n <= 8) return { kind: 'code', secret: true };
        if (n > 8) break;
      }
    }
    return { kind: '', secret: false };
  };
  // Asked for every field of a tree: kept while the element says the same of itself.
  const fieldKind = (el) => {
    const sig = `${attrOf(el, 'autocomplete')}|${attrOf(el, 'type')}|${attrOf(el, 'name')}|${el.id}|${attrOf(el, 'placeholder')}|${attrOf(el, 'aria-label')}|${attrOf(el, 'maxlength')}|${attrOf(el, 'class')}`;
    const kept = fieldKinds.get(el);
    if (kept && kept.sig === sig) return kept.is;
    const is = fieldKindOf(el);
    fieldKinds.set(el, { sig, is });
    return is;
  };
  const isSecret = (el) => el.type === 'password' || secretFields.has(el) || fieldKind(el).secret;
  // What the user typed into a card's or a code's field is not in an agent's picture of the page either: drawn as
  // dots, as a password is, while the picture is taken (`page.screenshot`), and put back after. `quiet`: a picture for
  // the user, which no agent is given: no part of the page is newly watched for the state token.
  let coveredFields = [];
  const secretsCover = ({ on, quiet }) => {
    // What the page changed itself is counted; what this changes for the picture isn't a change of the page.
    seen(observer.takeRecords());
    for (const [el, was, styled] of coveredFields) {
      if (was === null) el.style.removeProperty('-webkit-text-security');
      else el.style.setProperty('-webkit-text-security', was[0], was[1]);
      if (!styled && attrOf(el, 'style') === '') el.removeAttribute('style');
    }
    coveredFields = [];
    if (on) {
      const fields = 'input, textarea';
      for (const el of quiet ? deepIn(document, fields) : deepQuery(fields)) {
        if (el.type === 'password' || !el.value || !isSecret(el)) continue;
        const was = el.style.getPropertyValue('-webkit-text-security');
        coveredFields.push([el, was ? [was, el.style.getPropertyPriority('-webkit-text-security')] : null, attrOf(el, 'style') !== null]);
        el.style.setProperty('-webkit-text-security', 'disc', 'important');
      }
    }
    observer.takeRecords();
    return { covered: coveredFields.length };
  };
  const refs = new WeakMap(); // element -> ref
  const els = new Map(); // ref -> WeakRef(element)
  // An element gone for good (collected) takes its entry with it: a feed or a chat hands out refs all day. What this
  // document handed out is kept as ranges, so its ref still answers as one of its elements that went, not as
  // another page's.
  const collected = typeof FinalizationRegistry === 'function' ? new FinalizationRegistry((r) => {
    const weak = els.get(r);
    if (weak && !weak.deref()) els.delete(r);
  }) : null;
  const handedOut = []; // [first, end) ranges of the refs this document gave
  const ownRef = (r) => handedOut.some(([a, b]) => r >= a && r < b);
  // Refs name one element for the life of the tab: every call raises `next` to the tab's floor (the highest ref
  // any of its documents handed out, `refsFrom`), so a new, reloaded or restored (back / forward) document never
  // reuses a number an agent may still hold. A ref below `next` that this document doesn't know is from another
  // one: refused as stale instead of acting on whatever element got its number.
  let next = 1;
  const refsFrom = (floor) => {
    if (floor > next) next = floor;
    return next;
  };
  // A look that leaves nothing behind, for the browser's own inspector (what an agent is given of the page, shown to
  // the user). It is an agent's look by the same code, and no agent can tell that it happened: an element without a
  // number is told by the one an agent's look would give it now, kept here and dropped with the next such look
  // (`look`: its number; the calls of one look share it); no root is newly watched for the state token; and what the
  // helpers keep between calls is put back as it was. `f`'s answer, and the number after the last one told.
  let trying = null;
  let tried = null;
  const trial = (look, floor, f) => {
    // Changes that wait are counted first, as they would be.
    seen(observer.takeRecords());
    if (!tried || tried.look !== look) {
      tried = { look, next: 1, refs: new WeakMap(), els: new Map(), roots: new Set(),
        names: new WeakMap(), facts: new WeakMap(), rowWords: new WeakMap() };
    }
    tried.next = Math.max(tried.next, next, floor);
    const kept = { names, facts, rowWords, draggables, tableMemo, regionMemo, keysWanted, uploadVia };
    ({ names, facts, rowWords } = tried);
    draggables = null;
    tableMemo = null;
    trying = tried;
    try {
      return [f(), tried.next];
    } finally {
      trying = null;
      ({ names, facts, rowWords, draggables, tableMemo, regionMemo, keysWanted, uploadVia } = kept);
    }
  };
  const FROM_BEFORE =
    'that ref is from the page as it was before it changed (it navigated, reloaded or went back): look at it again with view';

  // ── What the state token counts (D-27) ──────────────────────────────────────────────────────────────────
  // Changes that matter to an agent's next action, counted as they happen, so reading the token is cheap: walking
  // the whole tree after every action cost 10–60 ms on a 5k-node page (T2-ACT). Counted: an element that can be
  // acted on, a heading or an alert came, went, or had its text or attributes changed; an element around one had
  // its attributes changed (it may have been shown or hidden); a form value or the focus changed; a frame loaded.
  // Not counted: scrolling, and changes away from such elements (a ticker in a plain paragraph).
  const docId = Math.random().toString(36).slice(2, 10);
  // The same as a number, for the settle baseline: a new document is a reaction to the action, whatever its own
  // activity count says.
  const DOC = parseInt(docId, 36) || 1;
  let changes = 0;
  const watched = new WeakSet();
  // Shadow roots and same-origin frame documents watched besides this document (their form fields count too).
  const roots = [];
  // HEADING / ALERT are defined further down; read when a change comes, long after this runs.
  const relevantSel = () => INTERACTIVE + ',' + HEADING + ',' + ALERT;
  const relevant = (r) => {
    const sel = relevantSel();
    const t = r.target;
    if (r.type === 'characterData') {
      const p = parentOf(t);
      return !!(p && closestOf(p, sel));
    }
    if (kindOf(t) === 1 && (matchesOf(t, sel) || closestOf(t, sel))) return true;
    if (r.type === 'attributes') return kindOf(t) === 1 && qsOf(t, sel) !== null;
    for (const list of [r.addedNodes, r.removedNodes]) {
      for (const n of list) if (kindOf(n) === 1 && (matchesOf(n, sel) || qsOf(n, sel))) return true;
    }
    return false;
  };
  // A burst this large is a re-render of the page: counted without looking at each record.
  const BURST = 200;
  const matters = (records) => records.length > BURST || records.some(relevant);
  // What an element is, apart from where it is and its state (`name`, `factsOf`), kept until the DOM changes
  // anywhere (or the window is resized): computing thousands of names again lays the page out (`innerText`), which
  // made a view after an action take 40 ms more on a 5k-node page. A value, the focus or scrolling don't change it.
  let names = new WeakMap();
  let facts = new WeakMap();
  // Whether the page has draggable elements (`dnd`), kept like the names: a query of the whole document per node
  // would cost a big page's walk dearly.
  let draggables = null;
  let rowWords = new WeakMap();
  const forget = () => {
    names = new WeakMap();
    facts = new WeakMap();
    rowWords = new WeakMap();
    draggables = null;
    noParts = false;
  };
  const seen = (records) => {
    if (!records.length) return;
    forget();
    if (matters(records)) changes++;
  };
  const observer = new MutationObserver(seen);
  addEventListener('resize', forget);
  const bump = () => {
    changes++;
  };
  const watch = (root) => {
    if (!root || watched.has(root)) return;
    watched.add(root);
    observer.observe(root, { subtree: true, childList: true, attributes: true, characterData: true });
    if (root !== document) roots.push(new WeakRef(root));
    if (kindOf(root) === 9) {
      for (const type of ['input', 'change', 'focusin', 'focusout', 'reset']) R(root).addEventListener(type, bump, true);
      R(root).addEventListener('load', (e) => {
        if (e.target && tagOf(e.target) && FRAMES.has(tagOf(e.target))) {
          forget();
          changes++;
        }
      }, true);
    }
  };
  // Compact in the walk we already make. A page can drop all its roots without adding another.
  // Keep live detached hosts for reuse, but a frame's previous document no longer belongs to the page.
  const visitRoots = (visit) => {
    visit(document);
    let kept = 0;
    for (const ref of roots) {
      const root = ref.deref();
      if (!root) continue;
      const frame = kindOf(root) === 9;
      if (frame) {
        const owner = realDoc(root).defaultView?.frameElement;
        if (!connectedOf(owner) || frameDoc(owner) !== root) continue;
      }
      roots[kept++] = ref;
      if (frame || connectedOf(root.host)) visit(root);
    }
    roots.length = kept;
  };
  watch(document);
  // The token: this document, the changes counted so far, and the URL with the form fields' values (a value or a
  // checkbox a page script sets fires no event).
  const token = () => {
    seen(observer.takeRecords());
    let values = location.href;
    const valuesIn = (root) => {
      for (const el of R(root).querySelectorAll('input, textarea, select')) {
        if (el.type === 'checkbox' || el.type === 'radio') values += el.checked ? '1' : '0';
        else if (tagOf(el) === 'SELECT') values += '|' + el.selectedIndex;
        else if (!isSecret(el)) values += '|' + el.value;
      }
    };
    visitRoots(valuesIn);
    if (trying) trying.roots.forEach(valuesIn);
    return 's:' + docId + '.' + changes.toString(36) + '.' + hash(values);
  };

  const INTERACTIVE = [
    'a[href]', 'a:not([href])', 'button', 'input:not([type=hidden])', 'select', 'textarea', 'summary', '[contenteditable=""]',
    '[contenteditable=true]', '[onclick]', '[tabindex]:not([tabindex="-1"])',
    '[role=button]', '[role=link]', '[role=checkbox]', '[role=radio]', '[role=switch]', '[role=tab]',
    '[role=menuitem]', '[role=option]', '[role=textbox]', '[role=combobox]', '[role=searchbox]',
    '[draggable=true]',
  ].join(',');
  // Where a dragged element can go, on a page with draggable elements: named sections and lists (a board's
  // columns), listed even when empty so a drop has a ref to aim at.
  const DROP_ZONES = 'section[aria-label], section[aria-labelledby], [role=region][aria-label], [role=list][aria-label], ' +
    '[role=group][aria-label], [ondrop]';
  const ITEM = 'article, [role="article"], li, [role="listitem"]';
  // A data table's row is an item too, so a link in it reads with the row's other cells (a job's city, a file's
  // size). Rows of layout tables are not: no header cells, no caption, no table role.
  const ROW = 'tr, [role="row"]';
  // A row's own words: its cells' shown text outside links, buttons and fields (those are lines of their own), cell
  // by cell ("Berlin | Full-time"). Text there for screen readers only (a 1px box) is not shown. Kept like the names.
  const rowText = (r) => {
    let t = rowWords.get(r);
    if (t !== undefined) return t;
    t = cutAt([...(r.cells || childrenOf(r))].map((c) => {
      let s = '';
      const w = pageDoc.createTreeWalker(c, NodeFilter.SHOW_TEXT);
      for (let x = w.nextNode(); x; x = w.nextNode()) {
        const p = parentOf(x);
        if (!p || !x.data.trim()) continue;
        const i = closestOf(p, INTERACTIVE);
        if (i && containsOf(c, i)) continue;
        const b = rectOf(p);
        if (b.width > 1 && b.height > 1) s += ' ' + x.data;
      }
      return clean(s);
    }).filter(Boolean).join(' | '), 120);
    rowWords.set(r, t);
    return t;
  };
  // Only a row with words of its own says anything its lines don't.
  // Whether a table holds data (not layout), once per table in one call: asked for every row, a header search
  // through the whole table each time made a list of thousands of rows quadratic (seconds per view).
  let tableMemo = null;
  const dataTable = (t) => {
    if (!tableMemo) {
      tableMemo = new WeakMap();
      queueMicrotask(() => {
        tableMemo = null;
      });
    }
    let v = tableMemo.get(t);
    if (v === undefined) {
      const rl = attrOf(t, 'role');
      v = rl !== 'presentation' && rl !== 'none' &&
        !!(t.tHead || t.caption || rl === 'table' || rl === 'grid' || rl === 'treegrid' || qsOf(t, 'th'));
      tableMemo.set(t, v);
    }
    return v;
  };
  const dataRow = (r) => {
    if (tagOf(r) === 'TR') {
      const t = closestOf(r, 'table');
      if (!t || r.cells.length < 2 || !dataTable(t)) return false;
    }
    return !!rowText(r);
  };
  // The item an element belongs to (a post, a result, a data row; a board's column).
  const itemOf = (el, drops) => {
    const sel = (drops ? ITEM + ',' + DROP_ZONES : ITEM) + ',' + ROW;
    let item = parentOf(el) && closestOf(parentOf(el), sel);
    while (item && matchesOf(item, ROW) && !dataRow(item)) item = parentOf(item) && closestOf(parentOf(item), sel);
    return item;
  };
  const dnd = () => {
    if (draggables === null) draggables = !!pageDoc.querySelector('[draggable=true]');
    return draggables;
  };

  const refOf = (el) => {
    let r = refs.get(el);
    if (!r && trying) {
      r = trying.refs.get(el);
      if (!r) {
        r = trying.next++;
        trying.refs.set(el, r);
        trying.els.set(r, new WeakRef(el));
      }
      return r;
    }
    if (!r) {
      r = next++;
      refs.set(el, r);
      els.set(r, new WeakRef(el));
      if (collected) collected.register(el, r);
      const last = handedOut[handedOut.length - 1];
      if (last && last[1] === r) last[1] = r + 1;
      else handedOut.push([r, r + 1]);
    }
    return r;
  };
  // The element a number is of (its weak reference): one this document handed out, or one a look that leaves nothing
  // behind told (`trial`).
  const weakOf = (r) => (trying && trying.els.get(r)) || els.get(r);

  const role = (el) => {
    const explicit = attrOf(el, 'role');
    if (explicit) return explicit.split(' ')[0];
    const tag = tagOf(el).toLowerCase();
    const type = (attrOf(el, 'type') || '').toLowerCase();
    if (tag === 'a') return 'link';
    if (tag === 'button' || tag === 'summary') return 'button';
    if (tag === 'select') return el.multiple ? 'listbox' : 'combobox';
    if (tag === 'textarea') return 'textbox';
    if (tag === 'input') {
      if (['button', 'submit', 'reset', 'image'].includes(type)) return 'button';
      if (type === 'checkbox') return 'checkbox';
      if (type === 'radio') return 'radio';
      if (type === 'range') return 'slider';
      if (type === 'search') return 'searchbox';
      return 'textbox';
    }
    if (el.isContentEditable) return 'textbox';
    if (tag === 'article') return 'article';
    if (tag === 'li') return 'listitem';
    if (tag === 'tr') return 'row';
    return 'generic';
  };

  // Text only: SVG elements hand out objects where HTML has strings (`className` is an SVGAnimatedString).
  const asText = (s) => (typeof s === 'string' ? s : s && typeof s.baseVal === 'string' ? s.baseVal : '');
  // The first `n` units of a text. Most emoji are two: a cut between them would leave half of one, which is no text.
  const cutAt = (s, n) => (s.length > n ? s.slice(0, n).replace(/[\ud800-\udbff]$/, '') : s);
  const oneLine = (s) => asText(s).replace(/\s+/g, ' ').trim();
  const clean = (s) => cutAt(oneLine(s), 120);

  const name = (el) => {
    let n = names.get(el);
    if (n === undefined) {
      n = nameOf(el);
      names.set(el, n);
    }
    return n;
  };

  // The elements an attribute of `el` names by their ids, in its own tree (a component's, a frame's, else the page's).
  const namedIn = (el, attr) => {
    const ids = (attrOf(el, attr) || '').split(/\s+/).filter(Boolean);
    const root = ids.length ? rootOf(el) : null;
    return kindOf(root) === 9 || kindOf(root) === 11 ? ids.map((id) => R(root).getElementById(id)).filter(Boolean) : [];
  };

  // What an attribute says: nothing where a page's code wrote a value it didn't have (`aria-label="undefined"`, on every
  // field of a widget many sites use).
  const saysOf = (el, attr) => {
    const said = attrOf(el, attr);
    return /^\s*(undefined|null|NaN|\[object Object\])\s*$/.test(said || '') ? '' : said;
  };
  // Whether `el` holds more than one field, those that web components draw in it too. One it can't look all through does.
  const ENTRIES = 'input:not([type=hidden]), select, textarea';
  const manyFields = (el) => {
    if (qsaOf(el, ENTRIES).length > 1) return true;
    if (!hasParts(el)) return false;
    let found = 0;
    let most = 200;
    const walk = (n) => Array.from(rendered(n)).some((c) => kindOf(c) === 1 &&
      (most-- <= 0 || (matchesOf(c, ENTRIES) && ++found > 1) || walk(c)));
    return walk(el);
  };
  // For a field with no name of its own: what the element around it says (a select box made of a labelled element and a text
  // field in it), as long as that holds no other field and isn't an area of the page, whose name is for all that is in it.
  const AREAS = 'form, main, nav, section, article, aside, header, footer, dialog, table' +
    ['form', 'search', 'main', 'navigation', 'region', 'article', 'complementary', 'banner', 'contentinfo', 'dialog',
      'alertdialog', 'table', 'grid', 'tabpanel'].map((role) => `, [role=${role}]`).join('');
  const boxSays = (el) => {
    for (let box = upOf(el), i = 0; box && i < 6; box = upOf(box), i++) {
      if (matchesOf(box, AREAS) || manyFields(box)) break;
      const said = saysOf(box, 'aria-label');
      if (said) return said;
    }
    return '';
  };
  // `words`: what an element shows; for the rule on sends, also as its own tree has it (`plainName`).
  const nameOf = (el, words = wordsOf) => {
    const label = saysOf(el, 'aria-label');
    if (label) return clean(label);
    const by = clean(namedIn(el, 'aria-labelledby').map((e) => words(e) || '').join(' '));
    if (by) return by;
    if (el.labels && el.labels.length) return clean([...el.labels].map((l) => words(l)).join(' '));
    const tag = tagOf(el).toLowerCase();
    if (tag === 'input' && ['button', 'submit', 'reset'].includes(el.type)) return clean(el.value);
    const field = tag === 'input' || tag === 'select' || tag === 'textarea';
    return (field ? '' : clean(words(el))) || clean(saysOf(el, 'alt') || saysOf(el, 'title') || saysOf(el, 'placeholder') ||
      (field ? boxSays(el) : el.querySelector?.('img[alt]')?.getAttribute('alt')));
  };

  // Computed style from the element's own window (it may live in a same-origin frame).
  const cs = (el) => realDoc(docOf(el)).defaultView.getComputedStyle(el);

  // A same-origin frame's document, or null (cross-origin, or not loaded).
  const frameDoc = (el) => {
    try {
      return el.contentDocument && el.contentDocument.documentElement ? el.contentDocument : null;
    } catch (e) {
      return null;
    }
  };

  // Where an element's own viewport sits in the top-level viewport: the sum of the enclosing frames' content-box
  // origins. [0, 0] in the top document.
  const frameOffset = (el) => {
    let x = 0;
    let y = 0;
    for (let doc = docOf(el); doc !== document;) {
      const fe = realDoc(doc).defaultView?.frameElement;
      if (!fe) break;
      const r = rectOf(fe);
      const st = cs(fe);
      x += r.left + fe.clientLeft + parseFloat(st.paddingLeft || 0);
      y += r.top + fe.clientTop + parseFloat(st.paddingTop || 0);
      doc = docOf(fe);
    }
    return [x, y];
  };

  // A frame this document can't enter (another site's): where the frame's own viewport lies in this one's, for what
  // the browser reads inside it by other means, with its name and address (what the two sides both know). `bring`:
  // scrolled into view first. With a point of the frame's own (`x`, `y`): whether the frame shows there (inside it,
  // in this viewport, nothing over it).
  const frameBox = ({ ref, bring, x, y }) => {
    const weak = weakOf(ref);
    const el = weak && weak.deref();
    if (!el || !connectedOf(el)) return { error: 'ref_not_found', reason: 'the frame is gone' };
    let r = rectOf(el);
    const view = realDoc(docOf(el)).defaultView;
    if (bring && (r.top < 0 || r.left < 0 || r.bottom > view.innerHeight || r.right > view.innerWidth)) {
      el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      r = rectOf(el);
    }
    if (!visible(el, r)) return { error: 'not_actionable', reason: 'invisible' };
    const st = cs(el);
    const pad = (side) => parseFloat(st['padding' + side] || 0);
    const [ox, oy] = frameOffset(el);
    const left = r.left + el.clientLeft + pad('Left');
    const top = r.top + el.clientTop + pad('Top');
    const box = { x: left + ox, y: top + oy, w: el.clientWidth - pad('Left') - pad('Right'),
      h: el.clientHeight - pad('Top') - pad('Bottom'), name: attrOf(el, 'name') || '', src: el.src || '' };
    if (x !== undefined) {
      if (x < 0 || y < 0 || x > box.w || y > box.h) return { error: 'not_actionable', reason: 'outside the frame' };
      // A frame taller or wider than the viewport, its point out of sight: the page comes to the point (as with the
      // keyboard), once the wheel hasn't brought it.
      if (bring && (top + y < 0 || top + y > view.innerHeight || left + x < 0 || left + x > view.innerWidth)) {
        const doc = realDoc(docOf(el)).scrollingElement || realDoc(docOf(el)).documentElement;
        doc.scrollBy({ left: left + x - view.innerWidth / 2, top: top + y - view.innerHeight / 2, behavior: 'instant' });
        return frameBox({ ref, x, y });
      }
      const px = left + x;
      const py = top + y;
      if (px < 0 || py < 0 || px > view.innerWidth || py > view.innerHeight) return { error: 'not_actionable', reason: 'outside the viewport' };
      if (covered(el, px, py)) return { error: 'not_actionable', reason: 'covered' };
    }
    return box;
  };

  // The element of this document that holds a frame it can't see (one inside a closed shadow root): the visible
  // element whose box is the frame's size, give or take a border and padding; of equal ones, the innermost. Only a
  // first aim: the pointer tells where the frame really is before anything is pressed in it. Listed as a frame.
  const frameHost = ({ w, h }) => {
    let best = null;
    for (const el of pageDoc.querySelectorAll('body *')) {
      if (FRAMES.has(tagOf(el))) continue;
      const r = rectOf(el);
      const dw = r.width - w;
      const dh = r.height - h;
      if (dw < -1.5 || dh < -1.5 || dw > 40 || dh > 40 || !visible(el, r)) continue;
      const d = dw + dh;
      if (!best || d < best.d || (d === best.d && containsOf(best.el, el))) best = { el, d };
    }
    if (!best) return null;
    const n = node(best.el);
    n.role = 'frame';
    n.name = '';
    n.ops = [];
    return n;
  };

  // Where this document last saw the pointer, in its own viewport (`under` starts the watch).
  const pointerSeen = () => ({ at: pointer });

  // This document's own account of itself, for the frame element that holds it to be told from the others.
  // `fields`: whether the document has a field a person fills in (a sign-in, a payment form): such a frame's text is
  // read with the page's (`tree.read`); an advertisement's isn't.
  const frameSelf = () => ({ href: location.href, name: window.name || '', inner: [innerWidth, innerHeight], doc: DOC,
    fields: !!pageDoc.querySelector('input:not([type=hidden]):not([type=submit]):not([type=button]), select, textarea') });

  const visible = (el, r) => {
    if (r.width <= 0 || r.height <= 0) return false;
    const s = cs(el);
    if (s.visibility === 'hidden' || s.display === 'none') return false;
    if (Number(s.opacity) > 0) return true;
    // A check box or radio button made see-through over a box drawn for it is still what a press there hits.
    if (!matchesOf(el, 'input[type=checkbox], input[type=radio]') || r.width < 8 || r.height < 8) return false;
    const root = rootOf(el);
    const hit = hitRoot(root).elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return hit === el;
  };

  // The dialogs shown over the page, in the viewport: a modal `<dialog>`, or an element that says it is a dialog.
  const DIALOGS = 'dialog[open], [role=dialog], [role=alertdialog], [aria-modal=true]';
  const openDialogs = () => [...pageDoc.querySelectorAll(DIALOGS)]
    .filter((d) => {
      const r = rectOf(d);
      return r.width > 0 && r.height > 0 && r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth
        && getComputedStyle(d).visibility !== 'hidden';
    });
  const openDialog = () => openDialogs().length > 0;

  // Whether something else is on top of the element at viewport point (x, y).
  const covered = (el, x, y) => {
    // Inside a shadow root, the document's hit test returns the host; ask the element's own root.
    const hit = hitRoot(rootOf(el)).elementFromPoint(x, y);
    return !!hit && !holds(el, hit) && !holds(hit, el) && !draws(hit, el);
  };
  // A canvas that says what it is, over an element beside it (the cells of a date grid): it draws what the element
  // says, for those who see it, and takes the press for it. (A canvas over the whole page draws nothing of it.)
  const draws = (hit, el) => {
    if (tagOf(hit) !== 'CANVAS' || !(attrOf(hit, 'role') || attrOf(hit, 'aria-label'))) return false;
    const box = upOf(hit);
    if (!box || box === pageDoc.body || !holds(box, el)) return false;
    const c = rectOf(hit);
    const r = rectOf(el);
    return r.left >= c.left - 1 && r.top >= c.top - 1 && r.right <= c.right + 1 && r.bottom <= c.bottom + 1;
  };

  // Elements that read where in them they were pressed: a press on another point of one is another press.
  const PLACE_MATTERS = 'canvas, img, svg, video, map, input[type=range], input[type=image], [role=slider], [role=scrollbar], [role=separator]';

  // The deepest element at a point, through shadow roots. (For words put into a web component the engine gives their
  // slot, which has no box of its own: they stand in the element around it.)
  const deepAt = (root, x, y) => {
    let el = root.elementFromPoint(x, y);
    for (let inside = el && shadowOf(el); inside; inside = el && shadowOf(el)) {
      const inner = inside.elementFromPoint(x, y);
      if (!inner || inner === el) break;
      el = inner;
    }
    while (tagOf(el) === 'SLOT') el = upOf(el);
    return el;
  };
  // The same for a point of the page's viewport, into frames of its own site too.
  const pageAt = (x, y) => {
    let el = deepAt(pageDoc, x, y);
    while (el && FRAMES.has(tagOf(el)) && frameDoc(el)) {
      const inside = realDoc(frameDoc(el));
      const [ox, oy] = frameOffset(inside.documentElement);
      const inner = deepAt(inside, x - ox, y - oy);
      if (!inner) break;
      el = inner;
    }
    return el;
  };

  // A link that leads somewhere. One that goes nowhere by itself (`#`) does what its page's code says, as a button.
  const leads = (n) => tagOf(n) === 'A' && !/^\s*(#?\s*$|javascript:)/i.test(attrOf(n, 'href') || '');
  // Whether two links lead to one page: the same address, but for what only one of them says besides (`&from=hover`).
  const samePage = (a, b) => {
    const [p, q] = [a, b].map((n) => {
      try { return leads(n) ? new URL(n.href) : null; } catch (e) { return null; }
    });
    const within = (s, all) => [...s.searchParams].every(([k, v]) => all.searchParams.getAll(k).includes(v));
    return !!p && !!q && p.origin + p.pathname + p.hash === q.origin + q.pathname + q.hash && (within(p, q) || within(q, p));
  };

  const siteOf = (el) => {
    try { return new URL(el.src).host; } catch (e) { return ''; }
  };
  // What lies over an element at a point of its own (in its document's viewport), or null. `ref`: it. `by`: it in
  // words, for an answer to the agent. `other`: a press there acts on another control (`pressedOf`, as the rule for
  // what sends or deletes sees it), and not on one the element is in, nor on a second link to the same page. `free`:
  // the nearest point of the element that a press reaches.
  const overAt = (el, x, y) => {
    if (!covered(el, x, y)) {
      // Nothing in its own document; the frame it is in can lie under something of the page around it.
      const view = docOf(el) !== document && realDoc(docOf(el)).defaultView;
      const frame = view && view.frameElement;
      if (!frame) return null;
      const [ox, oy] = frameOffset(el);
      const [fx, fy] = frameOffset(frame);
      const over = overAt(frame, x + ox - fx, y + oy - fy);
      return over && { ...over, free: null };
    }
    const root = hitRoot(rootOf(el));
    const hit = deepAt(root, x, y);
    const around = new Set();
    for (let n = el; n; n = upOf(n)) around.add(n);
    const takes = pressedOf(hit);
    const control = declaresPress(takes) || takesText(takes);
    const other = control && !around.has(takes) && !samePage(takes, pressedOf(el));
    let box = hit;
    while (box && !around.has(box) && !ownRegion(box)) box = upOf(box);
    const by = [
      (control || cs(takes).cursor === 'pointer') && ((role(takes) === 'generic' ? '' : role(takes)) + quoted(nameOf(takes))).trim(),
      box && !around.has(box) && ownRegion(box) + quoted(labelOf(box)),
    ].filter(Boolean).join(' in ') || quoted(clean(innerTextOf(hit))).trim() ||
      (tagOf(hit) === 'IFRAME' ? `a frame${quoted(clean(attrOf(hit, 'title')) || siteOf(hit))}` : 'something else');
    let free = null;
    if (!closestOf(el, PLACE_MATTERS)) {
      const part = shownPart(el, rectOf(el));
      const view = realDoc(docOf(el)).defaultView;
      let near = Infinity;
      for (const u of [0.5, 0.25, 0.75, 0.08, 0.92]) {
        for (const v of [0.5, 0.25, 0.75, 0.08, 0.92]) {
          const px = part.left + (part.right - part.left) * u;
          const py = part.top + (part.bottom - part.top) * v;
          const d = Math.hypot(px - x, py - y);
          if (d >= near || px < 0 || py < 0 || px >= view.innerWidth || py >= view.innerHeight) continue;
          const at = root.elementFromPoint(px, py);
          if (at && holds(el, at)) {
            near = d;
            free = [px, py];
          }
        }
      }
    }
    return { ref: refOf(hit), by, other, free };
  };

  // The part of the element's box `r` that the boxes it is in show: a box that clips what overflows it (a strip
  // scrolled to its start, a list scrolled to its top, a card that cuts a long line) hides the rest, and a press
  // there lands on the box. Empty (`right <= left` or `bottom <= top`) when none of it shows.
  const shownPart = (el, r) => {
    let s = { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
    if (docOf(el) !== document) return s;
    const doc = pageDoc.scrollingElement || pageDoc.documentElement;
    const own = getComputedStyle(el).position;
    if (own === 'fixed') return s;
    // A box placed absolutely is cut only by the boxes its placing box is in (a menu that hangs out of a bar that
    // clips is shown whole when the bar doesn't place it).
    let loose = own === 'absolute';
    for (let n = parentOf(el); n && n !== doc && n !== pageDoc.body; n = parentOf(n)) {
      const cs = getComputedStyle(n);
      if (cs.position === 'fixed') break;
      const places = cs.position !== 'static' || cs.transform !== 'none' || cs.filter !== 'none' ||
        /paint|layout|strict|content/.test(cs.contain || '');
      if (loose && !places) continue;
      loose = cs.position === 'absolute';
      // A box of none of its own (an inline element, `display: contents`) clips nothing.
      if (cs.display === 'inline' || cs.display === 'contents') continue;
      const clipsX = cs.overflowX !== 'visible', clipsY = cs.overflowY !== 'visible';
      if (!clipsX && !clipsY) continue;
      const b = rectOf(n);
      const left = b.left + n.clientLeft, top = b.top + n.clientTop;
      if (clipsX) s = { ...s, left: Math.max(s.left, left), right: Math.min(s.right, left + n.clientWidth) };
      if (clipsY) s = { ...s, top: Math.max(s.top, top), bottom: Math.min(s.bottom, top + n.clientHeight) };
    }
    return s;
  };

  const enabled = (el) => !el.disabled && attrOf(el, 'aria-disabled') !== 'true';

  const NOT_TEXT = ['button', 'submit', 'reset', 'image', 'checkbox', 'radio', 'range', 'file', 'color', 'hidden'];

  // Whether `act.fill` can put text into the element.
  const editable = (el) => {
    if (el.isContentEditable) return true;
    if (tagOf(el) === 'TEXTAREA') return !el.readOnly;
    if (tagOf(el) === 'INPUT') return !NOT_TEXT.includes((el.type || '').toLowerCase()) && !el.readOnly;
    return false;
  };

  const REGIONS = {
    nav: 'nav', header: 'header', footer: 'footer', aside: 'aside', dialog: 'dialog', search: 'search', menu: 'menu',
    navigation: 'nav', banner: 'header', contentinfo: 'footer', complementary: 'aside', alertdialog: 'dialog',
    menubar: 'menu',
  };

  // The region an element itself establishes (by landmark role or tag), or null.
  const ownRegion = (e) => {
    const r = attrOf(e, 'role');
    if (r && REGIONS[r]) return REGIONS[r];
    const tag = tagOf(e).toLowerCase();
    // <header> / <footer> inside <article> or <section> are not page regions.
    if ((tag === 'header' || tag === 'footer') && closestOf(parentOf(e), 'article,section,main')) return null;
    return REGIONS[tag] && !r ? REGIONS[tag] : null;
  };

  // The nearest enclosing region outside the main content. Results are memoized per view (`regionMemo`), so
  // siblings share their ancestors' answers instead of walking up again.
  // Weak: what the last view found keeps no element alive once the page lets it go (a view may not come again).
  let regionMemo = new WeakMap();
  // Whether this view gives each element its `key` (`view({keys})`).
  let keysWanted = false;
  // An element's own name in the markup, for finding it again after the page loaded anew: its id, else its form
  // name. One that looks made for the moment (a framework's counter, a long run of digits) is no name at all.
  const madeUp = (s) => /^[:_]|\d{4,}|^(?:radix|headlessui|react|mui|ember|ext-gen|yui_|j_id)/i.test(s);
  const keyOf = (el) => {
    const id = attrOf(el, 'id');
    if (id && !madeUp(id)) return 'id:' + id;
    const name = attrOf(el, 'name');
    if (name && !madeUp(name)) return 'name:' + name;
    return null;
  };
  const region = (el) => {
    const path = [];
    let found = null;
    for (let e = parentOf(el); e && e !== pageDoc.body; e = parentOf(e)) {
      if (regionMemo.has(e)) {
        found = regionMemo.get(e);
        break;
      }
      path.push(e);
      const own = ownRegion(e);
      if (own) {
        found = own;
        break;
      }
    }
    // Every element walked shares the answer: either inside `found`, or (if it ended at body) nothing.
    for (const e of path) regionMemo.set(e, found);
    return found || undefined;
  };

  const formName = (el) => {
    let f = el.form;
    for (let n = el; n && !f; n = rootOf(n).host) f = closestOf(n, 'form,[role=form],[role=search]');
    if (!f) return undefined;
    const label = attrOf(f, 'aria-label') || namedIn(f, 'aria-labelledby').map((e) => wordsOf(e) || '').join(' ') ||
      attrOf(f, 'name') || attrOf(f, 'id');
    return clean(label) || (attrOf(f, 'role') === 'search' ? 'search' : 'form');
  };

  // The tooltip of the cell a control fills ("4 hours" around the button "4h"): the pointer on the control shows it.
  const cellTitle = (el) => {
    for (let up = upOf(el), n = 0; up && n < 2; up = upOf(up), n++) {
      const t = attrOf(up, 'title');
      if (!t) continue;
      const [own, cell] = [rectOf(el), rectOf(up)];
      return cell.width * cell.height <= 2 * own.width * own.height ? t : '';
    }
    return '';
  };
  const description = (el) => {
    const t = namedIn(el, 'aria-describedby').map((e) => wordsOf(e) || '').join(' ');
    return clean(t || attrOf(el, 'aria-description') || attrOf(el, 'title') || cellTitle(el)) || undefined;
  };

  // Where a link goes: `#fragment` on the same page, a path on the page's own site, else the full URL; none for `#`
  // and `javascript:`.
  const linkUrl = (el) => {
    const raw = attrOf(el, 'href');
    if (!raw || raw === '#' || /^\s*javascript:/i.test(raw)) return undefined;
    let u;
    try {
      u = new URL(el.href);
    } catch (_) {
      return undefined;
    }
    // Relative to the page: a link within this page is its `#fragment`, one on this site its path.
    const here = u.origin === location.origin && u.pathname === location.pathname && u.search === location.search;
    const s = here && u.hash ? u.hash : u.origin === location.origin ? u.pathname + u.search + u.hash : u.href;
    return s.length > 300 ? cutAt(s, 300) + '…' : s;
  };

  // The parts of a node that change only with the DOM (see `facts`).
  const factsOf = (el) => {
    let f = facts.get(el);
    if (f) return f;
    const rl = role(el);
    f = { role: rl, name: name(el), ops: editable(el) ? ['click', 'fill', 'focus'] : ['click', 'focus'] };
    if (attrOf(el, 'draggable') === 'true') f.ops.push('drag');
    // What only some tools take, so they come on with such a page: a password (the user types it, or a saved
    // sign-in fills it), a file to upload.
    if (tagOf(el) === 'INPUT') {
      const t = (el.type || '').toLowerCase();
      if (t === 'password') f.ops.push('secret');
      else if (t === 'file') f.ops.push('upload');
    }
    if (rl === 'link') {
      const url = linkUrl(el);
      if (url) f.url = url;
    }
    // The item it belongs to: links and buttons of a list are told apart by it.
    const item = itemOf(el, dnd());
    // A section listed as a drop zone is a region, whatever its tag's role.
    if (item && (role(item) !== rl || (dnd() && matchesOf(item, DROP_ZONES)))) f.within = refOf(item);
    const form = formName(el);
    if (form) f.form = form;
    const reg = region(el);
    if (reg) f.region = reg;
    const desc = description(el);
    if (desc && desc !== f.name) f.description = desc;
    facts.set(el, f);
    return f;
  };

  // What a control says of itself, only what is so. (Some pages write `undefined` for no.)
  const SAYS = ['pressed', 'selected', 'current', 'expanded', 'invalid'];
  const says = (el) => SAYS.filter((k) => {
    const v = attrOf(el, 'aria-' + k);
    return v === null ? k === 'expanded' && tagOf(el) === 'SUMMARY' && !!parentOf(el).open : !/^(false|undefined|null)?$/.test(v);
  });

  const OPTIONS_SHOWN = 8;
  const node = (el) => {
    const r = rectOf(el);
    const [ox, oy] = frameOffset(el);
    const f = factsOf(el);
    // A check box or radio button hidden inside a label that shows is there to use: its label is pressed for it.
    const vis = visible(el, r) || !!labelInstead(el);
    const top = { left: r.left + ox, top: r.top + oy, right: r.right + ox, bottom: r.bottom + oy };
    const n = {
      ref: refOf(el),
      role: f.role,
      name: f.name,
      state: {
        enabled: enabled(el),
        visible: vis,
        in_viewport: vis && top.bottom > 0 && top.right > 0 && top.top < innerHeight && top.left < innerWidth,
        focused: realDoc(docOf(el)).activeElement === el && (docOf(el) === document || pageDoc.hasFocus()),
      },
      // Top-level viewport coordinates, also for elements inside frames.
      box: [Math.round(top.left), Math.round(top.top), Math.round(r.width), Math.round(r.height)],
      ops: uploadVia.has(el) && !f.ops.includes('upload') ? [...f.ops, 'upload'] : f.ops,
    };
    if (n.state.in_viewport) {
      const at = labelInstead(el);
      const p = at ? rectOf(at) : r;
      n.state.obscured = covered(at || el, p.left + p.width / 2, p.top + p.height / 2);
    }
    if (f.url) n.url = f.url;
    if (f.within !== undefined) n.within = f.within;
    if (el.type === 'checkbox' || el.type === 'radio') n.state.checked = !!el.checked;
    else if (attrOf(el, 'aria-checked')) n.state.checked = attrOf(el, 'aria-checked') === 'true';
    const aria = says(el);
    if (aria.length) n.state.aria = aria;
    if ('value' in el && tagOf(el) !== 'BUTTON' && !isSecret(el) && typeof el.value === 'string') {
      n.value = el.value;
    } else if (hasAttrOf(el, 'contenteditable') && el.isContentEditable) {
      // A rich text box (a chat's message box): what it holds, as a field's value.
      const t = oneLine(innerTextOf(el) || '');
      n.value = t.length > 200 ? cutAt(t, 200) + '…' : t;
    }
    // A drop-down list's choices, so it is set with `select` at once instead of opened to see them (its menu
    // can't be opened anyway: `popsUp`). The first few and how many there are.
    if (tagOf(el) === 'SELECT') {
      const opts = [...el.options].filter((o) => !o.disabled).map((o) => clean(o.label || textOf(o)));
      n.options = opts.slice(0, OPTIONS_SHOWN);
      if (opts.length > OPTIONS_SHOWN) n.option_count = opts.length;
    }
    if (f.form) n.form = f.form;
    if (f.region) n.region = f.region;
    if (f.description) n.description = f.description;
    if (keysWanted) {
      const k = keyOf(el);
      if (k) n.key = k;
    }
    return n;
  };

  const hash = (s) => {
    let h = 5381;
    for (let i = 0; i < s.length; i++) h = ((h << 5) + h + s.charCodeAt(i)) | 0;
    return (h >>> 0).toString(16);
  };

  // Visible interactive nodes. Within the byte budget, what is on screen comes first, then the rest by distance
  // from the viewport; the result keeps document order. Unnamed generic wrappers are noise and are left out.
  const HEADING = 'h1,h2,h3,h4,h5,h6,[role=heading]';
  // Messages the page announces (a refused form's error): listed with their text, so an agent sees why.
  const ALERT = '[role=alert]';

  // Elements matching `selector` in document order, including inside open shadow roots (in place of their host).
  // Fast path: one native query per root; shadow hosts are found with a walk only where shadow roots exist.
  const SHADOW_SCAN_LIMIT = 50000;
  // The elements a page can give a shadow root (and custom elements). This world reaches into closed roots too, and
  // would into the engine's own inside form controls and media (the parts of a text field): those aren't the
  // page's, and every field would cost a walk. Only the page's own roots are asked for.
  const HOSTS = new Set(['ARTICLE', 'ASIDE', 'BLOCKQUOTE', 'BODY', 'DIV', 'FOOTER', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6',
    'HEADER', 'MAIN', 'NAV', 'P', 'SECTION', 'SPAN']);
  const shadowOf = (el) => (HOSTS.has(tagOf(el)) || localOf(el).includes('-') ? el.shadowRoot : null);
  const FRAMES = new Set(['IFRAME', 'FRAME']);
  // Matches of `selector` inside `root` (a document, a shadow root or an element) and in the open shadow roots
  // and same-origin frames within it, in document order (a host's shadow content follows the host).
  const deepIn = (root, selector) => {
    const out = [];
    const matches = Array.from(R(root).querySelectorAll(selector));
    // Hosts directly in this root (not inside a nested shadow root), with their expanded content.
    const local = [];
    const w = R(kindOf(root) === 9 ? root : docOf(root)).createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
    let n = 0;
    for (let el = w.nextNode(); el && n < SHADOW_SCAN_LIMIT; el = w.nextNode(), n++) {
      if (shadowOf(el)) noParts = false;
      else if (!FRAMES.has(tagOf(el)) || !frameDoc(el)) continue;
      local.push(el);
    }
    let i = 0;
    for (const host of local) {
      // Matches up to and including the host keep their order; the host's shadow content follows it.
      while (i < matches.length && (matches[i] === host ||
        host.compareDocumentPosition(matches[i]) & Node.DOCUMENT_POSITION_PRECEDING)) out.push(matches[i++]);
      out.push(...deepIn(shadowOf(host) || frameDoc(host), selector));
    }
    while (i < matches.length) out.push(matches[i++]);
    return out;
  };
  // The document's elements that hold another root: a shadow root, a frame's document it can read.
  const hostsHere = () => {
    const hosts = [];
    const w = pageDoc.createTreeWalker(pageDoc.documentElement, NodeFilter.SHOW_ELEMENT);
    let n = 0;
    for (let el = w.nextNode(); el && n < SHADOW_SCAN_LIMIT; el = w.nextNode(), n++) {
      if (shadowOf(el) || (FRAMES.has(tagOf(el)) && frameDoc(el))) hosts.push(el);
    }
    return hosts;
  };
  const deepQuery = (selector) => {
    const hosts = hostsHere();
    // Their changes count for the state token from now on.
    for (const host of hosts) {
      const root = shadowOf(host) || frameDoc(host);
      if (!trying) watch(root);
      else if (!watched.has(root)) trying.roots.add(root);
    }
    noParts = true;
    if (!hosts.length) return Array.from(pageDoc.querySelectorAll(selector));
    return deepIn(document, selector);
  };
  // The first match of `selector`, inside shadow roots too (`document.querySelector` first: the common case).
  const deepFirst = (selector) => pageDoc.querySelector(selector) || deepQuery(selector)[0] || null;

  // Whether an element is drawn, wherever it stands. `innerText` of one that isn't gives all the text in it, a style
  // sheet's and a script's too.
  const isDrawn = (el) => {
    let n = el;
    while (n && cs(n).display === 'contents') n = upOf(n);
    return !!n && rectsOf(n).length > 0;
  };

  // Whether a piece of text of its own is drawn (an element without a box, or a shadow root, holds it).
  const textDrawn = (t) => {
    if (!t.data.trim()) return false;
    const range = realDoc(docOf(t)).createRange();
    range.selectNodeContents(t);
    return RANGE_RECTS.call(range).length > 0;
  };
  // The text drawn of what a shadow root holds, block by block. Of an element without a box of its own
  // (`display: contents`, as a slot) `innerText` gives everything too: its parts are read one by one.
  const shownIn = (root) => {
    let said = '';
    const seen = cs(kindOf(root) === 1 ? root : root.host).visibility === 'visible';
    const apart = () => { if (said && !said.endsWith('\n')) said += '\n'; };
    for (const c of Array.from(root.childNodes)) {
      if (kindOf(c) === 3 && seen && textDrawn(c)) said += c.data.replace(/\s+/g, ' ');
      if (kindOf(c) !== 1 || !isDrawn(c)) continue;
      const { display } = cs(c);
      const own = display === 'contents' ? shownIn(c) : innerTextOf(c);
      if (!own) continue;
      const block = !/^inline/.test(display);
      if (block) apart();
      said += own;
      if (block) apart();
    }
    return said.replace(/\n$/, '');
  };

  // The page's text as shown, shadow roots included (`innerText` stops at a shadow host): the document's, then
  // each open shadow root's and same-origin frame's.
  const deepText = (top = pageDoc.body) => {
    const parts = [top ? innerTextOf(top) : ''];
    const scan = (root, depth) => {
      if (depth > 8) return;
      const w = R(kindOf(root) === 9 ? root : docOf(root)).createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
      let n = 0;
      for (let el = w.nextNode(); el && n < SHADOW_SCAN_LIMIT; el = w.nextNode(), n++) {
        const inner = shadowOf(el) || (FRAMES.has(tagOf(el)) && frameDoc(el));
        if (!inner || !isDrawn(el)) continue;
        const t = kindOf(inner) === 9 ? innerTextOf(realDoc(inner).body) : shownIn(inner);
        if (t) parts.push(t);
        scan(inner, depth + 1);
      }
    };
    if (top) scan(top, 0);
    return parts.join('\n');
  };

  // Child nodes as rendered: a shadow host's shadow tree, a slot's assigned nodes.
  const rendered = (el) => {
    const shadow = shadowOf(el);
    if (shadow) return shadow.childNodes;
    if (tagOf(el) === 'SLOT') {
      const assigned = el.assignedNodes({ flatten: true });
      return assigned.length ? assigned : el.childNodes;
    }
    return el.childNodes;
  };

  // Up the tree as it is drawn: out of a shadow root to its host, and from what was put into a web component to the slot
  // it stands in. (`assignedSlot` says nothing of a closed root's.)
  const upOf = (el) => {
    const up = parentOf(el);
    if (!up) return kindOf(rootOf(el)) === 11 ? rootOf(el).host || null : null;
    const shadow = shadowOf(up);
    return (shadow && Array.from(shadow.querySelectorAll('slot')).find((s) => s.assignedNodes().includes(el))) || up;
  };
  // Whether `b` is `a` or is drawn inside it: in its own tree, or through the components between the two.
  const holds = (a, b) => {
    if (containsOf(a, b)) return true;
    if (rootOf(a) === rootOf(b)) return false;
    let n = b;
    while (n && n !== a) n = upOf(n);
    return !!n;
  };
  // The nearest element around `el`, itself included, that matches.
  const aroundOf = (el, selector) => {
    let n = el;
    while (n && !matchesOf(n, selector)) n = upOf(n);
    return n;
  };
  // Whether a web component draws some of what an element shows: it is one, or among the first `most` elements in it
  // is one, or a slot. `noParts`: the last search of the whole page (`deepQuery`) met no web component.
  let noParts = false;
  const hasParts = (el, most = 200) => {
    if (noParts || kindOf(el) !== 1) return false;
    if (shadowOf(el)) return true;
    const inside = qsaOf(el, '*');
    for (let i = 0; i < inside.length && i < most; i++) if (tagOf(inside[i]) === 'SLOT' || shadowOf(inside[i])) return true;
    return false;
  };
  // The elements that match drawn inside `el`, in the order drawn.
  const drawnIn = (el, selector, most = 3000) => {
    if (!hasParts(el, most)) return Array.from(qsaOf(el, selector));
    const out = [];
    const walk = (n) => {
      for (const c of Array.from(rendered(n))) {
        if (kindOf(c) !== 1 || most-- <= 0) continue;
        if (matchesOf(c, selector)) out.push(c);
        walk(c);
      }
    };
    walk(el);
    return out;
  };
  // The words an element shows. `innerText` has those of its own tree: none that a component in it draws, and none that
  // were put into its slots. Where there are such parts, the words as drawn, parted as `innerText` parts them: by blocks.
  const wordsOf = (el) => {
    if (!hasParts(el)) return innerTextOf(el);
    let said = '';
    let most = 400;
    const walk = (n, shows) => {
      if (kindOf(n) === 3 && shows) said += n.data;
      if (kindOf(n) !== 1 || most-- <= 0 || /^(svg|TEXTAREA|SELECT)$/.test(tagOf(n))) return;
      const { display, visibility } = cs(n);
      if (display === 'none') return;
      const apart = tagOf(n) === 'BR' || !/^(inline|contents)/.test(display) ? ' ' : '';
      said += apart;
      for (const c of Array.from(rendered(n))) walk(c, visibility === 'visible');
      said += apart;
    };
    walk(el, true);
    return said;
  };

  // An item that elements say they are `within`: listed (once, before its first element) so its text is there.
  const itemName = (item) => cutAt(matchesOf(item, ROW) ? rowText(item) : name(item) || clean(innerTextOf(item)) || '', 200);
  const itemNode = (item) => {
    const n = node(item);
    n.ops = [];
    n.name = itemName(item);
    delete n.within;
    return n;
  };

  // Hidden file inputs and the control on screen that opens each (a site's "Attach" button over an invisible
  // `<input type=file>`): that control is where `upload` goes, so it gets the `upload` op. Its label, else the one
  // button near the input, or the one of several near it whose name says files.
  let uploadVia = new WeakMap();
  const UPLOAD_WORDS = /attach|upload|file|photo|image|picture|media|gallery|anhang|datei|bild|fichier|pi[eè]ce|archivo|adjunt|foto/i;
  const triggerOf = (input) => {
    const labels = [...(input.labels || [])].filter(shown);
    if (labels.length) return labels[0];
    let up = parentOf(input) || (rootOf(input) && rootOf(input).host);
    for (let depth = 0; up && depth < 4; depth++) {
      const near = [...up.querySelectorAll('button,[role=button],label,a[href]')].filter((b) => b !== input && shown(b));
      if (near.length) {
        return near.find((b) => UPLOAD_WORDS.test(name(b) || '')) || (near.length === 1 ? near[0] : null);
      }
      up = parentOf(up) || (up.parentNode && up.parentNode.host);
    }
    return null;
  };
  const findUploadTriggers = (els) => {
    uploadVia = new WeakMap();
    for (const input of els) {
      if (tagOf(input) !== 'INPUT' || (input.type || '').toLowerCase() !== 'file' || input.disabled) continue;
      if (visible(input, rectOf(input))) continue;
      const t = triggerOf(input);
      if (t && !uploadVia.has(t)) uploadVia.set(t, input);
    }
  };
  // The file input `el` gives files to: itself, or the hidden one it opens (`findUploadTriggers`).
  const fileInputOf = (el) => {
    if (tagOf(el) === 'INPUT' && (el.type || '').toLowerCase() === 'file') return el;
    if (!uploadVia.has(el)) findUploadTriggers(deepQuery('input[type=file]'));
    const input = uploadVia.get(el);
    return input && connectedOf(input) ? input : null;
  };

  // What the last walk over the page (`all`) listed, as words only, for what the journal says of an element acted on
  // (`descOf`): the list, where an element stands in it (`at`), and what was found out from it (`apart`). Nothing of
  // it goes to an agent, and no element is kept by it.
  let walked = { list: [], at: new WeakMap(), apart: new WeakMap() };

  // Interactive nodes in document order, each with the heading it stands under (`_h`): the nearest one before it, as
  // a rule. A card is named further on, though: a link or a button around a heading stands under that one, and so does
  // what a list item or an article shows before its first heading (a picture, a star button before the title). The
  // nearest before those is the title of the card before.
  const all = () => {
    // Changes not delivered yet drop the names kept (none should be: they arrive before this task runs).
    seen(observer.takeRecords());
    const out = [];
    // The element of each, and the heading it stands under.
    const at = [];
    const by = [];
    const listed = new Set();
    let heading;
    let words;
    const list = (n, el) => {
      if (heading) n._h = words;
      out.push(n);
      at.push(el);
      by.push(heading);
    };
    // The boxes whose first heading was met: a later one doesn't reach back.
    const titled = new Set();
    const headed = (h, text) => {
      heading = h;
      words = text;
      const item = itemOf(h, drops);
      const boxes = item ? [item] : [];
      for (let e = closestOf(h, INTERACTIVE); e; e = closestOf(parentOf(e), INTERACTIVE)) {
        // (A plain box that hears clicks or takes the keyboard may be the whole page, and an editor holds a document.)
        if (!/^(generic|textbox)$/.test(role(e))) boxes.push(e);
      }
      for (const box of boxes) {
        if (titled.has(box)) continue;
        titled.add(box);
        // (In document order, all that was listed since the box began is in it.)
        for (let k = out.length - 1; k >= 0 && containsOf(box, at[k]); k--) {
          if (by[k] && containsOf(box, by[k])) continue;
          // What opens a part of a menu stands before that part's heading.
          if (box === item && out[k].region === 'nav') continue;
          out[k]._h = text;
          by[k] = h;
        }
      }
    };
    const drops = dnd();
    const found = deepQuery(HEADING + ',' + ALERT + ',' + INTERACTIVE + (drops ? ',' + DROP_ZONES : '') + ',iframe,frame');
    findUploadTriggers(found);
    for (const el of found) {
      if (FRAMES.has(tagOf(el))) {
        // A frame we can't enter (cross-origin): listed so the agent knows content is there.
        if (frameDoc(el)) continue;
        const r = rectOf(el);
        if (r.width < 20 || r.height < 20 || !visible(el, r)) continue;
        const n = node(el);
        n.role = 'frame';
        n.name = clean(attrOf(el, 'title') || attrOf(el, 'aria-label')) ||
          siteOf(el);
        n.ops = [];
        list(n, el);
        continue;
      }
      if (matchesOf(el, ALERT) && !matchesOf(el, INTERACTIVE)) {
        const said = clean(wordsOf(el));
        const r = rectOf(el);
        if (!said || !visible(el, r)) continue;
        const n = node(el);
        n.role = 'alert';
        n.name = cutAt(said, 300);
        n.ops = [];
        list(n, el);
        continue;
      }
      if (drops && matchesOf(el, DROP_ZONES) && !matchesOf(el, INTERACTIVE)) {
        if (listed.has(refOf(el))) continue;
        const r = rectOf(el);
        if (r.width < 2 || r.height < 2 || !visible(el, r)) continue;
        const n = itemNode(el);
        n.role = attrOf(el, 'role') || 'region';
        n.name = name(el) || n.name;
        listed.add(n.ref);
        list(n, el);
        continue;
      }
      if (matchesOf(el, HEADING) && !matchesOf(el, INTERACTIVE)) {
        const r = rectOf(el);
        const text = r.width > 0 && r.height > 0 && clean(wordsOf(el));
        if (text) headed(el, text);
        continue;
      }
      // A link without an address is a control when the page makes it one (a script's click: a sort menu, a
      // "show more"), shown by the hand cursor; otherwise it's only a named spot in the page.
      if (tagOf(el) === 'A' && !hasAttrOf(el, 'href') && !hasAttrOf(el, 'role') && !hasAttrOf(el, 'onclick') &&
        !hasAttrOf(el, 'tabindex') && getComputedStyle(el).cursor !== 'pointer') continue;
      const n = node(el);
      if (!n.state.visible) continue;
      if (n.role === 'generic' && !n.name && !editable(el)) continue;
      if (n.within !== undefined && !listed.has(n.within)) {
        const item = itemOf(el, drops);
        const i = itemNode(item);
        i._item = true;
        listed.add(n.within);
        list(i, item);
      }
      listed.add(n.ref);
      list(n, el);
    }
    walked = { at: new WeakMap(), apart: new WeakMap(),
      list: out.map((n) => ({ ref: n.ref, role: n.role, name: n.name || '', url: n.url || '', within: n.within, under: n._h })) };
    at.forEach((el, i) => walked.at.set(el, walked.list[i]));
    return out;
  };

  // A walk for `walked` alone: what an agent was given, and a look of the inspector's going on, stay as they are.
  const walkAgain = () => {
    const going = tried;
    try {
      trial({}, 0, all);
    } finally {
      tried = going;
    }
  };

  // Replaces each node's heading text with an index into a shared `headings` list.
  const indexHeadings = (nodes) => {
    const headings = [];
    const index = new Map();
    for (const n of nodes) {
      if (n._h === undefined) continue;
      if (!index.has(n._h)) {
        index.set(n._h, headings.length);
        headings.push(n._h);
      }
      n.heading = index.get(n._h);
      delete n._h;
    }
    return headings;
  };

  const distance = (n) => {
    const [x, y, w, h] = n.box;
    // A hidden element (no box, at 0,0) is not near the screen: it is kept last, not first.
    if (!n.state.visible) return Infinity;
    if (n.state.in_viewport) return 0;
    // How far past the screen's edges it lies, sideways too: the later months of a calendar and the later cards of a
    // strip stand beside the screen, and never come before what is on it.
    const past = (at, size, room) => (at + size <= 0 ? -(at + size) : at >= room ? at - room : 0);
    return 1 + past(x, w, innerWidth) + past(y, h, innerHeight);
  };

  // Dashes and quotes as one of each, for comparing (`same_marks` in `pw_core::page_text`): `7–15` finds `7-15`.
  const sameMarks = (s) => s.replace(/[\u2010-\u2015\u2212\ufe58\ufe63\uff0d]/g, '-')
    .replace(/[\u2018\u2019\u201b\u2032\uff07]/g, "'").replace(/[\u201c\u201d\u201f\u2033\uff02]/g, '"');
  const lowMarks = (s) => sameMarks(String(s).toLowerCase());
  // The words of a `find`, as `pw_core::page_text` takes them: lowercase, no punctuation around them, a plural as
  // its singular (it finds both).
  const findWords = (find) => {
    const out = [];
    for (const raw of String(find).split(/\s+/)) {
      const t = raw.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '');
      let w = lowMarks(t || raw);
      if (!w) continue;
      if ([...w].length > 3 && w.endsWith('s') && !w.endsWith('ss')) w = w.slice(0, -1);
      if (!out.includes(w)) out.push(w);
    }
    return out;
  };

  // Text on the page with all of `want` in it that no control holds (a chat's message, a label): the smallest
  // visible element holding it, given a ref, so it can be hovered (its controls often show only then) or clicked.
  // The nearest to the screen first, a few.
  const TEXT_HITS = 12;
  // The elements `word` stands in: the one around its piece of text; of a word in pieces, one line of them (a search
  // that marks each letter it matched has an element for every one), the one around them all.
  const holdersOf = (word) => {
    const pieces = [];
    const starts = [];
    let all = '';
    const walker = pageDoc.createTreeWalker(pageDoc.body, NodeFilter.SHOW_TEXT);
    for (let t = walker.nextNode(); t; t = walker.nextNode()) {
      if (!t.nodeValue || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|TITLE)$/.test(tagOf(parentOf(t)) || '')) continue;
      pieces.push(t);
      starts.push(all.length);
      all += lowMarks(t.nodeValue);
    }
    const out = [];
    let i = 0;
    for (let at = all.indexOf(word); at >= 0;) {
      while (i + 1 < starts.length && starts[i + 1] <= at) i++;
      const end = i + 1 < starts.length ? starts[i + 1] : all.length;
      if (at + word.length <= end) {
        out.push(parentOf(pieces[i]));
        // Once for a piece, and on to what begins in it and ends in the next.
        at = all.indexOf(word, Math.max(at + 1, end - word.length + 1));
        continue;
      }
      let last = i;
      while (last + 1 < starts.length && starts[last + 1] < at + word.length) last++;
      let around = parentOf(pieces[i]);
      while (around && !containsOf(around, pieces[last])) around = parentOf(around);
      const inLine = (t) => {
        for (let e = parentOf(t); e && e !== around; e = parentOf(e)) if (!/^(inline|contents)/.test(cs(e).display)) return false;
        return true;
      };
      if (around && pieces.slice(i, last + 1).every(inLine)) out.push(around);
      at = all.indexOf(word, at + 1);
    }
    return out;
  };
  const textHits = (want, listed) => {
    if (!pageDoc.body) return [];
    const hits = new Set();
    for (let el of holdersOf(want[0])) {
      // Up to the element that holds all the words (a message split over a few nodes).
      for (let depth = 0; el && depth < 4; depth++) {
        const text = lowMarks(innerTextOf(el) || '');
        if (want.every((w) => text.includes(w))) break;
        el = parentOf(el);
      }
      if (!el || hits.has(el) || el === pageDoc.body) continue;
      const text = (innerTextOf(el) || '').replace(/\s+/g, ' ').trim();
      if (!text || text.length > 600 || !want.every((w) => lowMarks(text).includes(w))) continue;
      // A control's own words, the control listed with them already (not any focusable box around: a chat's
      // whole log can be one).
      const control = closestOf(el, INTERACTIVE);
      if (control && listed.has(refs.get(control) || (trying && trying.refs.get(control)))) continue;
      if (!visible(el, rectOf(el))) continue;
      hits.add(el);
    }
    return [...hits].map((el) => {
      const n = node(el);
      n.role = 'text';
      n.name = clean(innerTextOf(el));
      n.ops = ['click'];
      return n;
    }).sort((a, b) => distance(a) - distance(b)).slice(0, TEXT_HITS);
  };

  // A `find` that hits this many items or fewer lists each whole, up to this many of its elements.
  const FIND_WHOLE_ITEMS = 5;
  const FIND_ITEM_ELEMENTS = 8;

  // `arg`: the byte budget, or `{budget, find}`.
  const view = (arg) => {
    const budget = typeof arg === 'number' ? arg : arg && arg.budget;
    regionMemo = new WeakMap();
    keysWanted = !!(arg && typeof arg === 'object' && arg.keys);
    const want = arg && typeof arg === 'object' && arg.find ? findWords(arg.find) : null;
    let nodes = all();
    if (want && want.length) {
      // The elements with the words in what names them or where they are (their heading: a section by its name),
      // with the items (rows, posts) they are in.
      const has = (n) => {
        const t = lowMarks([n.name, n.value, n.description, n._h, n.form, n.region, n.options && n.options.join(' ')]
          .filter(Boolean).join(' '));
        return want.every((w) => t.includes(w));
      };
      const hit = new Set(nodes.filter((n) => !n._item && has(n)).map((n) => n.ref));
      let words = null;
      if (!hit.size && !(words = textHits(want, new Set())).length) {
        // Nothing says it: a kind of element, or the one with the keys, may be meant (`textbox`, `focused`).
        const kind = (n) => want.every((w) => n.role === w || (w === 'focused' && n.state.focused) ||
          lowMarks(n.name || '').includes(w));
        for (const n of nodes) if (!n._item && kind(n)) hit.add(n.ref);
      }
      const items = new Set(nodes.filter((n) => hit.has(n.ref) && n.within !== undefined).map((n) => n.within));
      // When a few items have the words (in an element or in their own text), each comes whole, its other buttons
      // and links too (a row's "Save" beside the title that matched), so acting on it needs no second look. Many
      // items: a scan of a list; each comes with the elements that matched.
      const matched = new Set([...items, ...nodes.filter((n) => n._item && has(n)).map((n) => n.ref)]);
      const whole = matched.size <= FIND_WHOLE_ITEMS ? matched : new Set();
      for (const r of whole) items.add(r);
      const per = new Map();
      nodes = nodes.filter((n) => {
        if (n._item) return items.has(n.ref);
        if (hit.has(n.ref)) return true;
        if (!whole.has(n.within)) return false;
        per.set(n.within, (per.get(n.within) || 0) + 1);
        // An element that came with its item, not for the words: kept within a budget only after the hits.
        n._extra = true;
        return per.get(n.within) <= FIND_ITEM_ELEMENTS;
      });
      // And the page's text with the words, where no control has them.
      const listed = new Set(nodes.map((n) => n.ref));
      for (const n of words || textHits(want, listed)) if (!listed.has(n.ref)) nodes.push(n);
    }
    // Within a budget, the nodes nearest the viewport, by their serialized size; without one, all of them.
    let kept = nodes;
    if (budget) {
      // An item (a row, a post) comes with the first of its elements kept, never alone: its box starts above
      // theirs, so by distance alone it would be kept where they are cut.
      const at = new Map(nodes.map((n, i) => [n.ref, i]));
      // While a dialog or an overlay is over the page (a search box, a sign-in, a consent prompt), what it covers
      // comes after what is in view and not covered: else the page behind it, first in the document, takes the budget
      // and the dialog, often last, is cut. An overlay is told by what it covers: at least half of what is in view
      // (a sticky header covers a few). Without either the order is the page's.
      const inView = nodes.filter((n) => n.state.in_viewport).length;
      const covering = nodes.filter((n) => n.state.obscured).length;
      const over = covering > 0 && (covering * 2 >= inView || openDialog());
      const order = nodes.map((n, i) => i).filter((i) => !nodes[i]._item)
        .sort((a, b) => (!!nodes[a]._extra - !!nodes[b]._extra) || distance(nodes[a]) - distance(nodes[b])
          || (over ? !!nodes[a].state.obscured - !!nodes[b].state.obscured : 0));
      // (An element's key isn't for a model to read, so it takes no room from the rest.)
      const sizeOf = (n) => JSON.stringify(n).length - (n.key ? JSON.stringify(n.key).length + 7 : 0);
      const keep = new Set();
      let bytes = 0;
      for (const i of order) {
        const item = nodes[i].within === undefined ? undefined : at.get(nodes[i].within);
        const with_item = item !== undefined && !keep.has(item);
        const size = sizeOf(nodes[i]) + (with_item ? sizeOf(nodes[item]) : 0);
        if (bytes + size > budget) break;
        bytes += size;
        keep.add(i);
        if (with_item) keep.add(item);
      }
      kept = nodes.filter((n, i) => keep.has(i));
    }
    // Where elements were left out before kept ones (a list in columns: the first column's lower items are below
    // the screen, the next column's top ones on it): said at that place, so a list with a hole isn't read as whole.
    const gaps = [];
    if (kept.length < nodes.length) {
      let skipped = 0;
      const keptRefs = new Set(kept.map((n) => n.ref));
      for (const n of nodes) {
        if (keptRefs.has(n.ref)) {
          if (skipped) gaps.push({ before: n.ref, left_out: skipped });
          skipped = 0;
        } else if (!n._item) {
          skipped++;
        }
      }
    }
    for (const n of nodes) { delete n._item; delete n._extra; }
    // Where the elements left out are: their headings, in page order, bounded.
    const outline = [];
    if (kept.length < nodes.length) {
      const shown = new Set(kept);
      let bytes = 0;
      for (const n of nodes) {
        if (shown.has(n) || n._h === undefined || outline.includes(n._h)) continue;
        if (outline.length === 30 || bytes > 600) { outline.push('…'); break; }
        const h = n._h.length > 80 ? cutAt(n._h, 80) + '…' : n._h;
        outline.push(h);
        bytes += h.length + 3;
      }
    }
    // Forms among the elements left out (a text field and a button), outside a header, footer, navigation or search:
    // at most two, so a form far down can be acted on without a search.
    const forms_beyond = [];
    if (kept.length < nodes.length) {
      const shown = new Set(kept);
      const byForm = new Map();
      for (const n of nodes) {
        if (shown.has(n) || !n.form) continue;
        if (!byForm.has(n.form)) byForm.set(n.form, []);
        byForm.get(n.form).push(n);
      }
      for (const [form, ns] of byForm) {
        if (forms_beyond.length === 2) break;
        const fields = ns.filter((n) => (n.ops || []).includes('fill')).slice(0, 5);
        const button = ns.find((n) => n.role === 'button');
        if (!fields.length || !button) continue;
        const weak = weakOf(button.ref);
        const el = weak && weak.deref();
        if (el && closestOf(el, 'header, footer, nav, search, [role=banner], [role=contentinfo], [role=navigation], [role=search]')) continue;
        forms_beyond.push({ name: form, fields: [...fields, button].map((n) => ({ node: n.ref, role: n.role, name: n.name || '' })) });
      }
    }
    const state = token();
    const headings = indexHeadings(kept);
    const viewport = viewportNow();
    return { state, viewport, headings, nodes: kept, truncated: kept.length < nodes.length, outline, gaps, forms_beyond };
  };


  const find = (target) => {
    if (target.ref !== undefined) {
      const weak = weakOf(target.ref);
      if (!weak) {
        if (ownRef(target.ref)) return { error: 'ref_stale' };
        return target.ref < next ? { error: 'ref_stale', reason: FROM_BEFORE } : { error: 'ref_not_found' };
      }
      const el = weak.deref();
      if (!el || !connectedOf(el)) return { error: 'ref_stale' };
      return { el };
    }
    if (target.selector !== undefined) {
      let el;
      try {
        el = deepFirst(target.selector);
      } catch (e) {
        const other = /(^|\s|>)text=|:has-text\(|:text\(|^xpath=|^\/\//.test(target.selector);
        return {
          error: 'invalid_request',
          reason: other
            ? "not CSS (`text=` and `:has-text()` are another tool's selectors): use a ref from view (view with `find` and the element's words gives text a ref too), or CSS"
            : 'not a valid CSS selector: use a ref from view, or CSS',
        };
      }
      return el ? { el } : { error: 'ref_not_found', reason: 'no element matches the selector (shadow roots included)' };
    }
    if (target.point !== undefined) {
      const el = pageAt(target.point[0], target.point[1]);
      return el ? { el, point: target.point } : { error: 'ref_not_found', reason: 'no element at that point' };
    }
    return { error: 'invalid_request', reason: 'empty target' };
  };

  // Where to turn the wheel, and how far, for the page to scroll to an element outside the viewport as it does
  // under a hand (`bring_into_view`). Null where the wheel isn't the way: the element is in a frame, in a box that
  // scrolls on its own, fixed in place, off to the side, or no part of the page under the pointer takes the wheel.
  // How a hand brings a target it can't see into view: the wheel, over what has to scroll, one box at a time from
  // the outside in (the page until the box the target is in shows, then that box until the target shows in it), up
  // and down or sideways. One turn is answered at a time (`{ x, y, dx, dy }`, where the pointer goes and how far the
  // wheel turns); the caller turns it and asks again. `null`: the wheel isn't the way (a frame of another site, a
  // fixed box, nothing left to scroll, no place where the wheel goes to that box), and the target is scrolled to from
  // script.
  const bringPlan = (el, r) => {
    if (docOf(el) !== document || !(r.width > 0 && r.height > 0)) return null;
    const doc = pageDoc.scrollingElement || pageDoc.documentElement;
    const up = (n) => parentOf(n) || (rootOf(n) && rootOf(n).host);
    const scrolls = (v) => v === 'auto' || v === 'scroll' || v === 'overlay';
    const boxes = [];
    for (let n = el; n instanceof Element && n !== doc && n !== pageDoc.body; n = up(n)) {
      const cs = getComputedStyle(n);
      if (cs.position === 'fixed') return null;
      if (n === el) continue;
      const sx = scrolls(cs.overflowX) && n.scrollWidth > n.clientWidth + 1;
      const sy = scrolls(cs.overflowY) && n.scrollHeight > n.clientHeight + 1;
      if (sx || sy) boxes.unshift(n);
    }
    const shows = (b) => {
      const br = rectOf(b);
      const left = br.left + b.clientLeft, top = br.top + b.clientTop;
      return { left, top, right: left + b.clientWidth, bottom: top + b.clientHeight };
    };
    const meet = (a, b) => ({ left: Math.max(a.left, b.left), top: Math.max(a.top, b.top), right: Math.min(a.right, b.right), bottom: Math.min(a.bottom, b.bottom) });
    const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
    const levels = [doc, ...boxes];
    let seen = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    for (let i = 0; i < levels.length; i++) {
      const box = levels[i];
      const area = box === doc ? seen : meet(shows(box), seen);
      if (area.right - area.left < 8 || area.bottom - area.top < 8) return null;
      const inner = i + 1 < levels.length ? rectOf(levels[i + 1]) : r;
      // The target's middle, as far as the next box lets it come: what has to show in this box.
      const tx = clamp(r.left + r.width / 2, inner.left + 4, inner.right - 4);
      const ty = clamp(r.top + r.height / 2, inner.top + 4, inner.bottom - 4);
      const fits = i + 1 < levels.length
        ? tx >= area.left + 6 && tx <= area.right - 6 && ty >= area.top + 6 && ty <= area.bottom - 6
        : r.left >= area.left && r.right <= area.right && r.top >= area.top && r.bottom <= area.bottom;
      if (fits) { seen = area; continue; }
      const want = [
        tx < area.left || tx > area.right || (i + 1 === levels.length && (r.left < area.left || r.right > area.right)) ? tx - (area.left + area.right) / 2 : 0,
        ty < area.top || ty > area.bottom || (i + 1 === levels.length && (r.top < area.top || r.bottom > area.bottom)) ? ty - (area.top + area.bottom) / 2 : 0,
      ];
      // A stroke of the fingers at a time (`pointer::STROKE`); a target farther than a few strokes is scrolled to
      // from script, as with the keyboard.
      if (Math.abs(want[0]) > 6 * STROKE || Math.abs(want[1]) > 6 * STROKE) return null;
      const stroke = (v) => Math.max(-STROKE, Math.min(STROKE, v));
      const [dx, dy] = room(box, stroke(want[0]), stroke(want[1]));
      if (Math.abs(dx) < 2 && Math.abs(dy) < 2) return null;
      // A place in what shows of this box where the wheel goes to it (not to a box inside, not into a frame).
      const spots = [[0.5, 0.5], [0.5, 0.3], [0.3, 0.5], [0.7, 0.5], [0.5, 0.7], [0.15, 0.5], [0.85, 0.5], [0.5, 0.12], [0.5, 0.88]];
      const free = spots.map(([fx, fy]) => [area.left + (area.right - area.left) * fx, area.top + (area.bottom - area.top) * fy])
        .find(([px, py]) => {
          const at = pageDoc.elementFromPoint(px, py);
          return at && !(at instanceof HTMLIFrameElement) && scrollerOf(at, dx, dy) === box;
        });
      if (!free) return null;
      wheeled = { box: new WeakRef(box), left: box.scrollLeft, top: box.scrollTop, wx: dx, wy: dy };
      return { x: free[0], y: free[1], dx, dy };
    }
    return null;
  };

  // Returns the viewport point to act at, or why the target can't be acted on. A target that already lies whole and
  // uncovered in the viewport stays where it is (a hand doesn't scroll to what it sees); one that doesn't is scrolled
  // to the middle. With `target.wheel`, a target the wheel can bring is answered as `{ bring }` instead, for the
  // caller to turn the wheel and ask again.
  // The element last located, and where it was then (`under` tells whether it has moved since). It is held, where `els`
  // holds none: one that the page draws anew while the pointer is on its way is garbage from then on, and with it would go
  // what the new one is known by (`drawnAnew`). Until the action's first look at what came of it (`activitySince`): what
  // the page took out by then is the page's to forget.
  let placed = null;
  // A check box or radio button the page hides and draws in its own way inside its label (see-through, or one that a
  // press goes past: no pointer events, the drawn box over it): a person presses the label. The label that shows, or
  // null.
  const labelInstead = (el) => {
    if (!matchesOf(el, 'input[type=checkbox], input[type=radio]')) return null;
    const r = rectOf(el);
    if (visible(el, r) && cs(el).pointerEvents !== 'none') {
      // (Nothing is hit outside the viewport: asked again once it is in view.)
      const hit = hitRoot(rootOf(el)).elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      if (!hit || holds(el, hit)) return null;
    }
    return [...(el.labels || [])].find((l) => visible(l, rectOf(l))) || null;
  };

  const locate = (target) => {
    const f = find(target);
    if (f.error) return f;
    if (f.point) {
      // Whatever is there is what was asked for.
      placed = null;
      return { ref: refOf(f.el), x: f.point[0], y: f.point[1], pressable: !!keysOf(f.el), desc: descOf(f.el) };
    }
    // Where to act: the element, or the label in its place; what was asked for keeps its ref and its own state.
    const asked = f.el;
    let el = labelInstead(asked) || asked;
    // What it is comes along with a no, too: the journal names what couldn't be acted on.
    const no = (reason, over) => ({ error: 'not_actionable', reason, over, desc: descOf(asked) });
    let r = rectOf(el);
    const inView = docOf(el) === document && r.width > 0 && r.height > 0 && r.top >= 0 && r.left >= 0 &&
      r.bottom <= innerHeight && r.right <= innerWidth && !covered(el, r.left + r.width / 2, r.top + r.height / 2) &&
      (({ left, top, right, bottom }) => right > left && bottom > top)(shownPart(el, r));
    if (!inView) {
      const bring = target.wheel ? bringPlan(el, r) : null;
      if (bring) return { bring };
      el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      el = labelInstead(asked) || asked;
      r = rectOf(el);
    }
    if (!visible(el, r)) return no('invisible');
    if (!enabled(asked)) return no('disabled');
    // The middle of what shows of it (all of it, unless a box it is in cuts it).
    const part = shownPart(el, r);
    const shows = part.right > part.left && part.bottom > part.top;
    let x = shows ? (part.left + part.right) / 2 : r.left + r.width / 2;
    let y = shows ? (part.top + part.bottom) / 2 : r.top + r.height / 2;
    let over = shows ? overAt(el, x, y) : null;
    // A list with words drawn over its middle that aren't its label: it opens from any point of it, as from its arrow.
    if (over && over.free && !over.other && tagOf(el) === 'SELECT') {
      [x, y] = over.free;
      over = null;
    }
    // Keys for a field that has them already: they go there whatever is drawn over it (an editor lays its text over the
    // field that takes the keys), unless that is a dialog the field isn't in.
    const typing = !!target.keys && activeElement() === asked && !!over &&
      closestOf(els.get(over.ref).deref(), DIALOGS) === closestOf(asked, DIALOGS);
    if (!shows) return no('out of sight: a box around it cuts it off (turn its slide to it, or scroll that box)');
    if (over && !typing) return no('covered', over.by);
    // A hand doesn't land on the exact middle every time: with `target.hand` (two numbers in 0..1), a few pixels
    // off it (at most six, and a quarter of the element's size), where that point is the element's own. Not where
    // the place of a press is its meaning: an element that reads it (a slider, a picture, a canvas) gets the
    // middle, and so does a field across, unless it is a text field with nothing in it (where a press lands in
    // text is where the caret goes; other fields have parts side by side).
    if (Array.isArray(target.hand) && !closestOf(el, PLACE_MATTERS)) {
      const off = (size, u) => Math.min(6, size / 4) * (2 * u - 1);
      const field = el.isContentEditable || matchesOf(el, 'input, textarea, select');
      const TEXT = ['text', 'search', 'email', 'url', 'tel', 'password', 'number'];
      const empty = el.isContentEditable ? !textOf(el) : (matchesOf(el, 'textarea') || (matchesOf(el, 'input') && TEXT.includes(el.type))) && !el.value;
      const hx = field && !empty ? x : x + off(r.width, target.hand[0]);
      const hy = y + off(r.height, target.hand[1]);
      const root = rootOf(el);
      const hit = hitRoot(root).elementFromPoint(hx, hy);
      if (hit && holds(el, hit)) { x = hx; y = hy; }
    }
    const [ox, oy] = frameOffset(el);
    placed = { ref: refOf(asked), el, left: r.left + ox, top: r.top + oy };
    return { ref: placed.ref, x: x + ox, y: y + oy, pressable: !!keysOf(asked), desc: descOf(asked) };
  };

  // ── An element's address, for another visit ─────────────────────────────────────────────────────────────────
  // What the journal says of an element acted on, so that a workflow, a test or a program finds it again: never its
  // number. Every one of them looks in this order: the role, the name, the heading over it, which one it is
  // (`find` in workflow_runner.js and export.rs).

  // The part of an element's name that stays from one visit to the next, without what counts things: of "0 reposts.
  // Repost" it is "Repost", of "Cart (3)" "Cart".
  const steadyName = (name) => {
    const runs = [[]];
    for (const part of name.replace(/\s*[([]\d[\d.,\s]*[)\]]$/, '').split('. ')) {
      if (/\d/.test(part)) runs.push([]); else runs[runs.length - 1].push(part);
    }
    return runs.map((r) => r.join('. ').trim()).reduce((x, y) => (y.length > x.length ? y : x)) || name;
  };
  // The words of a text between its numbers (a price, an hour, a count), each run on its own.
  const runsOf = (words) => words.split(/\S*\d\S*/).map((r) => r.trim());
  // A heading's words that stay.
  const steadyWords = (words) => {
    const run = runsOf(words).reduce((x, y) => (y.length > x.length ? y : x));
    return run.length > 2 ? run : words;
  };
  // Those of `list` whose `text` is `want`, else those that have it in theirs.
  const fitting = (list, text, want) => {
    const low = (n) => String(text(n) || '').toLowerCase();
    const same = list.filter((n) => low(n) === want.toLowerCase());
    return same.length ? same : list.filter((n) => low(n).includes(want.toLowerCase()));
  };
  // The words an item is found by, which no other item of its role has: its title, else the name of a link in it, else
  // how a run of its words begins. Where there are none, which of those that have its words it is (`nth`).
  const itemWords = (item, title) => {
    const kind = walked.list.filter((n) => n.role === item.role);
    const own = (w) => w.length > 2 && fitting([item], (n) => n.name, w).length > 0 &&
      !kind.some((n) => n !== item && n.name.toLowerCase().includes(w.toLowerCase()));
    const trim = (w) => w.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}!?.)%]+$/gu, '');
    // The fewest words of a run, from its first on, that will do.
    const fewest = (run) => {
      const words = run.split(' ');
      for (let k = 1; k <= words.length; k++) {
        const w = trim(words.slice(0, k).join(' '));
        if ((w.length >= 8 || k === words.length) && own(w)) return w;
      }
      return null;
    };
    const links = walked.list.filter((n) => n.within === item.ref && n.role === 'link' && /^\p{L}/u.test(n.name)).map((n) => n.name);
    const by = [title || '', ...links.filter((l) => !/\d/.test(l))].find(own) || fewest(runsOf(item.name)[0]) || links.find(own) ||
      runsOf(item.name).slice(1).filter((r) => r.length > 7 && r.includes(' ')).map(fewest).find(Boolean) || fewest(item.name);
    if (by) return { by };
    const words = trim(cutAt(item.name, 60)) || item.name;
    const nth = fitting(kind, (n) => n.name, words).indexOf(item) + 1;
    return nth > 1 ? { by: words, nth } : { by: words };
  };
  // What the addresses of two links share: the longest run of parts that are the same at the same places ("/status/" of
  // "/anna/status/12" and "/ben/status/345").
  const sharedPath = (a, b) => {
    const [x, y] = [a, b].map((u) => u.replace(/^\w+:\/\/[^/?#]*/, '').replace(/[?#].*$/, '').split('/').filter(Boolean));
    if (x.length !== y.length) return '';
    let best = '';
    let run = '';
    x.forEach((part, i) => {
      run = part === y[i] ? `${run || '/'}${part}${i < x.length - 1 ? '/' : ''}` : '';
      if (run.length > best.length) best = run;
    });
    return best;
  };
  // Controls with a name of their own, whatever list they stand in.
  const FIELDS = ['textbox', 'searchbox', 'combobox', 'listbox', 'spinbutton', 'slider', 'checkbox', 'radio', 'switch'];
  // What tells an element from the others of its role that have its name (`me` and the item it is in, as the last walk
  // listed them): the words to look for, where its whole name isn't it (`by`); how many a look for them comes to on the
  // page (`of`); and where that isn't one, the item's words, the heading over it where that says something (`under`),
  // and which one it is there (`nth`, from the second on). `among`: others of the item's kind have an element like it;
  // how each of them finds its own (by its words, else by what such links' addresses share, by its place).
  const tellApart = (me, item) => {
    const kind = walked.list.filter((n) => n.role === me.role);
    const near = item ? kind.filter((n) => n.within === me.within) : kind;
    const named = (list, words) => (words ? fitting(list, (n) => n.name, words) : list);
    const only = (words) => named(near, words).length === 1 && named(near, words)[0] === me;
    // A number that tells it from its neighbours is no count: "Page (2)" next to "Page (3)".
    const steady = steadyName(me.name);
    const want = named(near, steady).includes(me) && (only(steady) || !only(me.name)) ? steady : me.name;
    const nth = (list) => (list.indexOf(me) > 0 ? { nth: list.indexOf(me) + 1 } : {});
    const place = () => {
      const alike = named(near, want);
      const words = me.under && alike.length > 1 && steadyWords(me.under);
      const there = words ? fitting(alike, (n) => n.under, words) : alike;
      return there.length < alike.length && there.includes(me) ? { under: words, ...nth(there) } : nth(alike);
    };
    const own = { of: Math.max(named(kind, want).length, 1) };
    if (want !== me.name) own.by = want;
    if (own.of > 1) Object.assign(own, place());
    if (!item) return { own };
    const items = new Set(walked.list.filter((n) => n.role === item.role && n !== item).map((n) => n.ref));
    const others = kind.filter((n) => items.has(n.within));
    if (want && named(others, want).length) {
      own.among = { by: want, ...place() };
    } else if (others.length && !(want && FIELDS.includes(me.role))) {
      const url = others.map((n) => sharedPath(me.url, n.url)).reduce((x, y) => (y.length > x.length ? y : x));
      own.among = { ...(url && { url }), ...nth(near.filter((n) => n.url.includes(url))) };
    }
    return { own, item: itemWords(item, me.under) };
  };
  // What stands on an element with a long name, where that name cut off at a line's end would lose it (it is the name's
  // last words) or says no more than it (it is the name's first sentence). Any other part would hide what the press means.
  const shownOf = (name, words) => {
    const [all, some] = [name.toLowerCase(), words.toLowerCase()];
    // (A letter that is two in small ones would shift the rest.)
    if (all.length !== name.length || some.length >= all.length || !/\p{L}{2}/u.test(words)) return '';
    const at = all.length - some.length;
    if (all.endsWith(some) && !/[\p{L}\p{N}]/u.test(name[at - 1])) return name.slice(at);
    return all.startsWith(some) && /^[.!?]\s/.test(name.slice(some.length)) ? name.slice(0, some.length) : '';
  };
  // The element an action is about to act on, as the journal names it (it may be gone after the action): by its role
  // and name as an agent's view lists it, and with what tells it from others (`tellApart`).
  const descOf = (el) => {
    const f = factsOf(el);
    const r = rectOf(el);
    const [ox, oy] = frameOffset(el);
    // What isn't a control is listed as what it is (a message, a card), or found by its words alone (`textHits`).
    const plain = !matchesOf(el, INTERACTIVE);
    // A control the last walk didn't list (it came since, or nobody looked at the page: a script's own selector, the
    // user's recording) is walked for: what is like it isn't known otherwise.
    if (!plain && !walked.at.has(el)) walkAgain();
    const me = walked.at.get(el);
    const known = plain && me ? me : { role: plain && f.role === 'generic' ? 'text' : f.role, name: f.name || (plain && clean(innerTextOf(el))) || '' };
    const desc = {
      ref: refOf(el),
      role: known.role,
      name: cutAt(known.name, 200),
      at: [[r.left + ox, r.top + oy, r.width, r.height], [scrollX, scrollY]],
    };
    if (f.url) desc.url = f.url;
    // For a line of the browser's list of steps (`NAME_IN_LINE` letters of a name). Not of a field: that may be typed.
    if (desc.name.length > 46 && !editable(el) && !/^(INPUT|SELECT|TEXTAREA)$/.test(tagOf(el))) {
      desc.shown = shownOf(desc.name, clean(wordsOf(el))) || undefined;
    }
    const around = f.within === undefined ? undefined : weakOf(f.within).deref();
    const listed = around && walked.at.get(around);
    const words = around && (listed ? listed.name : itemName(around));
    // An item that is nothing but the element, and maybe a number (a menu's entry), is no item to look for.
    const bare = (w) => runsOf(w).filter(Boolean).join(' ') || w;
    const item = words === undefined || bare(words) === bare(desc.name) ? undefined : around;
    let apart = walked.apart.get(el);
    if (me && !apart) {
      apart = tellApart(me, item && listed);
      walked.apart.set(el, apart);
    }
    if (apart) Object.assign(desc, apart.own);
    if (item) desc.within = { role: listed ? listed.role : role(item), name: words, ...(apart && apart.item) };
    return desc;
  };

  // A trusted click on these opens a menu or panel of the browser itself, drawn on the user's screen over whatever
  // they are doing, even for a tab in the background: never clicked, they are set from the page instead.
  const popsUp = (el) => {
    const sel = el instanceof HTMLOptionElement || el instanceof HTMLOptGroupElement ? closestOf(el, 'select') : el;
    if (sel instanceof HTMLSelectElement && !sel.multiple && sel.size <= 1) {
      const labels = [...sel.options].map((o) => JSON.stringify(cutAt(o.label.trim(), 60)));
      const shown = labels.slice(0, 20).join(', ') + (labels.length > 20 ? `, … (${labels.length} options)` : '');
      return `a drop-down list: opening it would show the browser's own menu on the user's screen. Use select with the option's label: ${shown}`;
    }
    if (el instanceof HTMLInputElement && el.type === 'color') {
      return "a color field: opening it would show the system's color panel on the user's screen. Use fill with a value like #336699";
    }
    return null;
  };

  // Whether keys that open the focused field's menu (arrows, Space) would put it on the user's screen: why, or null.
  const focusPopsUp = () => {
    const el = activeElement();
    return { why: el && el !== pageDoc.body ? popsUp(el) : null };
  };

  // `locate` for where the keys are to go (`act.type`, `act.press`).
  const locateToType = (target) => locate({ ...target, keys: true });
  // `locate` for a mouse action, with the settle baseline (`activityMark`) taken in the same call.
  const locateMarked = (target) => {
    const at = locate(target);
    if (at.bring) return at;
    if (!at.error) {
      const el = els.get(at.ref) && els.get(at.ref).deref();
      const why = el && popsUp(el);
      if (why) return { error: 'not_actionable', reason: why };
      const m = activityMark();
      at.mark = m.count;
      at.markRaw = m.raw;
      at.markDoc = DOC;
    }
    return at;
  };

  // The page's `:hover` rules, applied to the element hovered from script and the elements around it: events from
  // script don't make the engine match `:hover`, so controls that show only under the pointer (a message's
  // reactions) wouldn't. Each rule is copied with `:hover` as an attribute this sets; a press elsewhere, or the next
  // hover, ends it, as moving the pointer would. Style sheets of other sites can't be read and are left as they are.
  const HOVER_MARK = 'data-pw-hover';
  let hovered = null;
  let hoverSheet = null;
  const endHover = () => {
    for (const el of pageDoc.querySelectorAll('[' + HOVER_MARK + ']')) el.removeAttribute(HOVER_MARK);
    if (hoverSheet) hoverSheet.remove();
    hoverSheet = null;
    hovered = null;
  };
  const hoverRules = () => {
    const out = [];
    const walk = (rules, wrap) => {
      for (const rule of rules) {
        if (out.length > 4000) return;
        if (rule.selectorText !== undefined && rule.selectorText.includes(':hover')) {
          const sel = rule.selectorText.replace(/:hover\b/g, '[' + HOVER_MARK + ']');
          out.push(wrap(sel + '{' + rule.style.cssText + '}'));
        } else if (rule.cssRules && rule.conditionText !== undefined) {
          const at = rule.constructor.name === 'CSSSupportsRule' ? '@supports ' : '@media ';
          walk(rule.cssRules, (r) => wrap(at + rule.conditionText + '{' + r + '}'));
        }
      }
    };
    for (const sheet of pageDoc.styleSheets) {
      let rules;
      try {
        rules = sheet.cssRules;
      } catch (e) {
        continue;
      }
      walk(rules, (r) => r);
    }
    return out;
  };
  const forceHover = (el) => {
    endHover();
    const rules = hoverRules();
    if (!rules.length) return;
    for (let at = el; kindOf(at) === 1; at = parentOf(at) || (rootOf(at) && rootOf(at).host)) {
      at.setAttribute(HOVER_MARK, '');
    }
    hoverSheet = pageDoc.createElement('style');
    hoverSheet.textContent = rules.join('\n');
    (pageDoc.head || pageDoc.documentElement).append(hoverSheet);
    hovered = el;
  };
  addEventListener('pointerdown', (e) => {
    if (hovered && e.isTrusted && !(e.target instanceof Node && containsOf(hovered, e.target))) endHover();
  }, true);

  // Script hover (see `act_hover`): the events a pointer leaving the last element hovered and entering this one's
  // center fires, and the page's `:hover` look.
  let lastHover = null;
  const hover = (target) => {
    const at = locate(target);
    if (at.error) return at;
    const el = els.get(at.ref).deref();
    const init = { bubbles: true, cancelable: true, composed: true, clientX: at.x, clientY: at.y, view: window };
    const fire = (node, types) => {
      for (const type of types) {
        const edge = type.endsWith('enter') || type.endsWith('leave');
        const Ev = type.startsWith('pointer') ? PointerEvent : MouseEvent;
        dispatchOf(node, new Ev(type, { ...init, bubbles: !edge, cancelable: !edge }));
      }
    };
    if (lastHover && lastHover !== el && connectedOf(lastHover)) {
      fire(lastHover, ['pointerout', 'pointerleave', 'mouseout', 'mouseleave']);
    }
    fire(el, ['pointerover', 'pointerenter', 'mouseover', 'mouseenter', 'pointermove', 'mousemove']);
    lastHover = el;
    forceHover(el);
    return { ref: at.ref };
  };

  // Whether the pointer is over the element (`act_hover`, after its pointer arrived): the engine's own `:hover`.
  const pointerOver = ({ ref }) => {
    const el = els.get(ref) && els.get(ref).deref();
    return { over: !!el && matchesOf(el, ':hover') };
  };

  // A drag with the pointer itself (`act_drag`): where it starts and ends, and whether a press, moves and a
  // release are all it takes. A draggable element, a link or an image starts the system's own drag instead, which
  // follows the user's real pointer: those stay with `drag` below.
  const dragPlan = ({ target, to }) => {
    const from = locate(target);
    if (from.error) return from;
    const dest = find(to);
    if (dest.error) return dest;
    const src = els.get(from.ref).deref();
    const r = rectOf(dest.el);
    const [ox, oy] = dest.point ? [0, 0] : frameOffset(dest.el);
    const tx = dest.point ? dest.point[0] : r.left + r.width / 2 + ox;
    const ty = dest.point ? dest.point[1] : r.top + r.height / 2 + oy;
    // Selected text is dragged by the system too, when the press lands on it.
    const picked = getSelection && getSelection();
    const system = !!closestOf(src, '[draggable=true], a[href], img') || (!!picked && !picked.isCollapsed);
    if (system) {
      // Whether the page starts its drag, or turns it down and drags by the pointer itself (`dragTold`).
      dragSeen = { started: false, refused: false };
      const seen = dragSeen;
      addEventListener('dragstart', (e) => { seen.started = true; setTimeout(() => { seen.refused = e.defaultPrevented; }, 0); },
        { once: true });
    }
    return { ref: from.ref, x: from.x, y: from.y, tx, ty, pointer: !system, system, desc: from.desc };
  };
  // The pointer's way from one element to another inside the same box (a message and its own buttons, shown only
  // while the message is under the pointer): the points of it that fall outside that box are left out, so the
  // pointer crosses a gap in one step, as a hand that knows the way does, and what the box shows stays shown.
  // `keep: null`: nothing to leave out (the two share no box but the page's).
  const gapless = ({ from, points }) => {
    const end = points[points.length - 1];
    const a = pageDoc.elementFromPoint(from[0], from[1]);
    const b = pageDoc.elementFromPoint(end[0], end[1]);
    if (!a || !b) return { keep: null };
    let box = a;
    while (box && !containsOf(box, b)) box = parentOf(box);
    if (!box || box === pageDoc.body || box === pageDoc.documentElement) return { keep: null };
    return {
      keep: points.map(([x, y], i) => {
        if (i === points.length - 1) return true;
        const at = pageDoc.elementFromPoint(x, y);
        return !!at && containsOf(box, at);
      }),
    };
  };
  let dragSeen = null;
  const dragTold = () => ({ started: !!(dragSeen && dragSeen.started), refused: !!(dragSeen && dragSeen.refused) });

  // Script drag (see `act_drag`): HTML5 drag and drop when the source is draggable, else a pointer / mouse
  // press, moves and release, as sortable lists and sliders listen for.
  const drag = ({ target, to }) => {
    const from = locate(target);
    if (from.error) return from;
    const dest = find(to);
    if (dest.error) return dest;
    const src = els.get(from.ref).deref();
    const dst = dest.el;
    const r = rectOf(dst);
    const tx = dest.point ? dest.point[0] : r.left + r.width / 2;
    const ty = dest.point ? dest.point[1] : r.top + r.height / 2;
    const base = { bubbles: true, cancelable: true, composed: true, view: window };
    if (src.draggable) {
      const dt = new DataTransfer();
      dispatchOf(src, new DragEvent('dragstart', { ...base, clientX: from.x, clientY: from.y, dataTransfer: dt }));
      for (const type of ['dragenter', 'dragover']) {
        dispatchOf(dst, new DragEvent(type, { ...base, clientX: tx, clientY: ty, dataTransfer: dt }));
      }
      dispatchOf(dst, new DragEvent('drop', { ...base, clientX: tx, clientY: ty, dataTransfer: dt }));
      dispatchOf(src, new DragEvent('dragend', { ...base, clientX: tx, clientY: ty, dataTransfer: dt }));
    } else {
      const at = (x, y) => ({ ...base, clientX: x, clientY: y, button: 0, buttons: 1, pointerId: 1, isPrimary: true });
      dispatchOf(src, new PointerEvent('pointerdown', at(from.x, from.y)));
      dispatchOf(src, new MouseEvent('mousedown', at(from.x, from.y)));
      const steps = 8;
      for (let i = 1; i <= steps; i++) {
        const x = from.x + ((tx - from.x) * i) / steps;
        const y = from.y + ((ty - from.y) * i) / steps;
        const over = pageDoc.elementFromPoint(x, y) || dst;
        dispatchOf(over, new PointerEvent('pointermove', at(x, y)));
        dispatchOf(over, new MouseEvent('mousemove', at(x, y)));
      }
      const end = { ...at(tx, ty), buttons: 0 };
      dispatchOf(dst, new PointerEvent('pointerup', end));
      dispatchOf(dst, new MouseEvent('mouseup', end));
    }
    return { ref: from.ref };
  };

  const fill = ({ target, value, secret }) => {
    const f = find(target);
    if (f.error) return f;
    const el = f.el;
    if (!enabled(el)) return { error: 'not_actionable', reason: 'disabled' };
    if (!editable(el)) return { error: 'not_actionable', reason: 'not editable' };
    // A saved password goes only into a password field, where reading it back is impossible.
    if (secret) {
      if (!(el instanceof HTMLInputElement) || el.type !== 'password') {
        return { error: 'not_actionable', reason: 'not a password field: a saved password goes only into one' };
      }
      secretFields.add(el);
    }
    el.scrollIntoView({ block: 'center', behavior: 'instant' });
    const desc = descOf(el);
    el.focus();
    if (el.isContentEditable) {
      el.textContent = value;
    } else {
      // The prototype setter keeps frameworks that track the value (React and similar) in sync.
      const proto = Object.getPrototypeOf(el);
      const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
      setter ? setter.call(el, value) : (el.value = value);
    }
    dispatchOf(el, new Event('input', { bubbles: true }));
    dispatchOf(el, new Event('change', { bubbles: true }));
    return { ref: refOf(el), desc };
  };

  // The focused element, inside same-document shadow roots and frames too.
  const activeElement = () => {
    let el = pageDoc.activeElement;
    for (;;) {
      const shadow = el && shadowOf(el);
      if (shadow && shadow.activeElement) el = shadow.activeElement;
      else if (el && FRAMES.has(tagOf(el)) && frameDoc(el)) el = frameDoc(el).activeElement;
      else break;
    }
    return el;
  };

  // The ref of the focused element, or 0.
  const focused = () => {
    const el = activeElement();
    return { ref: el && el !== pageDoc.body ? refOf(el) : 0 };
  };
  // The field that took the place of `ref` as it got the focus (a search box that swaps itself for its full version, a
  // line that opens into an editor): `ref` is gone from the page or no longer shows, and the focus is in a field of its
  // kind at the point pressed (x, y). 0: none.
  const standIn = ({ ref, x, y }) => {
    const weak = els.get(ref);
    const old = weak && weak.deref();
    const el = activeElement();
    if (!old || !el || !editable(el)) return { ref: 0 };
    // The box around it was asked for (an editor's): its press put the caret in the field inside.
    if (el !== old && connectedOf(old) && holds(old, el)) return { ref: refOf(el) };
    if (connectedOf(old) && visible(old, rectOf(old))) return { ref: 0 };
    const kind = (e) => {
      const t = tagOf(e) === 'INPUT' ? (e.type || '').toLowerCase() : 'text';
      return t === 'search' ? 'text' : t;
    };
    const r = rectOf(el);
    const [ox, oy] = frameOffset(el);
    const there = x >= r.left + ox && x <= r.right + ox && y >= r.top + oy && y <= r.bottom + oy;
    return { ref: there && kind(el) === kind(old) ? refOf(el) : 0 };
  };
  // Whether keys typed into the focused field may overlap (the next going down before the last comes up, as under a
  // quick hand): not into a field that takes a character or few (a code's boxes move on as a key comes up).
  const keysMayOverlap = () => {
    const el = activeElement();
    const max = el && typeof el.maxLength === 'number' ? el.maxLength : -1;
    return { may: !(max > 0 && max <= 4) };
  };

  // Selects all of the focused field's content, so the next key replaces it. `empty`: nothing to delete.
  const selectContents = () => {
    const el = activeElement();
    if (!el || el === pageDoc.body) return { empty: true };
    if (typeof el.select === 'function' && typeof el.value === 'string') {
      el.select();
      return { empty: el.value === '' };
    }
    if (el.isContentEditable) {
      realDoc(docOf(el)).getSelection().selectAllChildren(el);
      return { empty: (textOf(el) || '') === '' };
    }
    return { empty: true };
  };

  // Role, name and (optionally) whether the target matches a CSS selector: for matching agent notes.
  const describe = ({ target, selector }) => {
    const f = find(target);
    if (f.error) return { role: '', name: '', matches: false };
    let matches = false;
    if (selector) {
      try {
        matches = matchesOf(f.el, selector);
      } catch (e) {
        matches = false;
      }
    }
    return { role: role(f.el), name: name(f.el), matches };
  };

  // Whether an action may send (`hold_send`), cheaply, before the whole tree is read: a click's target (its role and
  // name, and whether it submits a form that posts), or Enter's field (its form's submit controls).
  // A form's own properties, read past the page's names: a field named `elements`, `action` or `method` stands in for
  // the form's property of that name in every world, so the prototype's getters are asked.
  const formGetter = (prop) => Object.getOwnPropertyDescriptor(HTMLFormElement.prototype, prop).get;
  const FORM_ELEMENTS = formGetter('elements');
  const FORM_ACTION = formGetter('action');
  const FORM_METHOD = formGetter('method');
  const formEls = (form) => Array.from(FORM_ELEMENTS.call(form));
  const submits = (el) => !!el.form && ((tagOf(el) === 'BUTTON' && (el.type || 'submit') === 'submit') ||
    (tagOf(el) === 'INPUT' && (el.type === 'submit' || el.type === 'image')));
  // What a press or a key lands on, for the rule that holds a send (`hold_for`). Everything here is read, nothing
  // judged: the words are the host's.
  const typeOf = (el) => (attrOf(el, 'type') || '').toLowerCase();
  // An element text is put into: a press on it puts the caret there, whatever stands around it.
  const takesText = (el) => {
    const tag = tagOf(el);
    return tag === 'TEXTAREA' || tag === 'SELECT' || (kindOf(el) === 1 && el.isContentEditable) ||
      (tag === 'INPUT' && !/^(button|submit|reset|image|checkbox|radio|file|range|color)$/.test(typeOf(el)));
  };
  const CHOICE_ROLES = /^(checkbox|radio|switch|option|menuitemcheckbox|menuitemradio)$/;
  const isChoice = (el) => (tagOf(el) === 'INPUT' && /^(checkbox|radio)$/.test(typeOf(el))) || tagOf(el) === 'OPTION' ||
    CHOICE_ROLES.test((attrOf(el, 'role') || '').split(' ')[0]);
  // A request method a link or a button is given in the page's own code (several libraries read these).
  const methodOf = (el) => {
    const m = attrOf(el, 'data-method') || attrOf(el, 'data-turbo-method') || attrOf(el, 'formmethod') || '';
    if (m) return m.toUpperCase();
    for (const verb of ['post', 'put', 'patch', 'delete']) {
      if (hasAttrOf(el, `hx-${verb}`) || hasAttrOf(el, `data-hx-${verb}`)) return verb.toUpperCase();
    }
    return '';
  };
  const declaresPress = (el) => {
    const tag = tagOf(el);
    return tag === 'BUTTON' || tag === 'SUMMARY' || tag === 'OPTION' || (tag === 'A' && hasAttrOf(el, 'href')) ||
      (tag === 'INPUT' && /^(button|submit|reset|image|checkbox|radio)$/.test(typeOf(el))) ||
      /^(button|link|menuitem|menuitemcheckbox|menuitemradio|tab|option|switch|checkbox|radio|treeitem)$/
        .test((attrOf(el, 'role') || '').split(' ')[0]) ||
      hasAttrOf(el, 'onclick') || methodOf(el) !== '';
  };
  // The element a press on `el` acts on: `el` where it takes text; else the nearest element around it that says
  // it is pressed (a button, a link, a role, a handler in its markup); else the one the page gave a pointer; else
  // `el` itself.
  const pressedOf = (el) => {
    if (!el || kindOf(el) !== 1) return null;
    if (takesText(el)) return el;
    if (tagOf(el) === 'LABEL' && el.control) return el.control;
    for (let e = el; e; e = upOf(e)) {
      if (declaresPress(e)) return e;
      if (tagOf(e) === 'LABEL' && e.control) return e.control;
      if (tagOf(e) === 'BODY') break;
    }
    let shown = null;
    for (let e = el; e && tagOf(e) !== 'BODY' && tagOf(e) !== 'HTML'; e = upOf(e)) {
      if (cs(e).cursor !== 'pointer') break;
      shown = e;
    }
    return shown || el;
  };
  // What an element with no name of its own says of itself in the page's code: its action, its ids, its icon; and the
  // web component whose only control it is.
  const hintsOf = (el) => {
    const ids = (n) => [attrOf(n, 'title'), attrOf(n, 'data-action'), attrOf(n, 'data-testid'), attrOf(n, 'data-test'),
      attrOf(n, 'data-cy'), attrOf(n, 'data-qa'), n.id, attrOf(n, 'name'), attrOf(n, 'value'), attrOf(n, 'class')];
    const said = ids(el);
    for (const icon of Array.from(qsaOf(el, 'svg, use, i, img, span[class*=icon]')).slice(0, 4)) {
      said.push(attrOf(icon, 'class'), attrOf(icon, 'href'), attrOf(icon, 'xlink:href'), attrOf(icon, 'data-icon'),
        attrOf(icon, 'aria-label'), (attrOf(icon, 'src') || '').split('/').pop());
    }
    for (const part of drawnIn(el, '*').filter(shadowOf).slice(0, 4)) said.push(attrOf(part, 'name'), attrOf(part, 'icon'));
    for (let root = rootOf(el); kindOf(root) === 11 && root.querySelectorAll(INTERACTIVE).length < 2; root = rootOf(root.host)) {
      said.push(...ids(root.host));
    }
    return cutAt(said.filter(Boolean).join(' '), 300);
  };
  // An element's name by the words of its own tree alone. The rule asks this one too: what else a component draws in it
  // must not make less of it (a number beside "OK").
  const plainName = (el) => nameOf(el, innerTextOf);
  // The heading of the dialog or the form an element stands in, or of the next one around that has any: what a bare "OK"
  // there agrees to.
  const headingOf = (el) => {
    const BOX = 'dialog, [role=dialog], [role=alertdialog], [aria-modal=true], form';
    for (let box = aroundOf(el, BOX); box; box = aroundOf(upOf(box), BOX)) {
      const said = clean(attrOf(box, 'aria-label')) ||
        clean(namedIn(box, 'aria-labelledby').map((e) => wordsOf(e) || '').join(' ')) ||
        clean(wordsOf(drawnIn(box, 'h1, h2, h3, h4, legend, [role=heading]')[0]));
      if (said) return said;
    }
    return '';
  };
  // The elements of the form a press is about, or of the region the page calls one: what a send is shown by.
  const membersOf = (el, form) => {
    const box = form || aroundOf(el, '[role=form], [role=search]');
    const all = new Set(form ? formEls(form) : []);
    for (const e of box ? drawnIn(box, INTERACTIVE) : []) if (!form || !e.form || e.form === form) all.add(e);
    return [...all].map(refOf);
  };
  const buttonOf = (b) => ({ ref: refOf(b), role: role(b), name: name(b), plain: plainName(b), hints: plainName(b) ? '' : hintsOf(b) });
  const BUTTONS = 'button, [role=button], input[type=button], input[type=submit]';
  const typedInto = (root) => drawnIn(root, 'input, textarea, select, [contenteditable=""], [contenteditable=true]')
    .filter((e) => takesText(e) && typeOf(e) !== 'hidden' && shown(e));
  const formOf = (form, via) => {
    if (!form) return null;
    const els = formEls(form);
    const passwords = els.filter((e) => tagOf(e) === 'INPUT' && typeOf(e) === 'password');
    const others = els.filter((e) => takesText(e) && !/^(hidden|password)$/.test(typeOf(e)) && tagOf(e) !== 'SELECT' && shown(e));
    const picks = [];
    for (const e of els) {
      if (tagOf(e) === 'SELECT') {
        for (const o of Array.from(e.selectedOptions || [])) picks.push(clean(o.text), clean(o.value));
      } else if (tagOf(e) === 'INPUT' && typeOf(e) === 'radio' && e.checked) {
        picks.push(name(e), clean(e.value));
      }
    }
    const method = ((via && attrOf(via, 'formmethod')) || attrOf(form, 'method') || '').toLowerCase();
    // A component's button is none of the form's own: the component sends the form by its script.
    const made = drawnIn(form, BUTTONS).filter((b) => rootOf(b) !== rootOf(form));
    return {
      post: method === 'post',
      password: passwords.length > 0,
      // A sign-in by its shape: one password that isn't a new one, and little else to type.
      signIn: passwords.length === 1 && !/new-password/.test(attrOf(passwords[0], 'autocomplete') || '') && others.length <= 2,
      buttons: [...els.filter(submits), ...made].slice(0, 12).map(buttonOf),
      address: String((via && via.formAction) || FORM_ACTION.call(form) || ''),
      picks: picks.filter(Boolean).slice(0, 16),
      fields: els.filter((e) => takesText(e) && typeOf(e) !== 'hidden').length,
    };
  };
  // The buttons of the box around a field that stands in no form: the nearest box that holds no other field.
  const nearOf = (el) => {
    let box = upOf(el);
    for (let i = 0; box && i < 6 && tagOf(box) !== 'BODY'; i++, box = upOf(box)) {
      if (typedInto(box).length > 1) return [];
      const buttons = drawnIn(box, BUTTONS);
      if (buttons.length) return buttons.slice(0, 8).map(buttonOf);
    }
    return [];
  };
  // Which of Enter and Space presses an element that has the keys.
  const keysOf = (el) => {
    if (!el || takesText(el)) return '';
    const tag = tagOf(el);
    if (tag === 'A') return hasAttrOf(el, 'href') ? 'enter' : '';
    if (tag === 'INPUT' && /^(checkbox|radio)$/.test(typeOf(el))) return 'space';
    if (declaresPress(el)) return 'both';
    return hasAttrOf(el, 'tabindex') && pressedOf(el) === el && cs(el).cursor === 'pointer' ? 'both' : '';
  };
  // A press inside a form that posts, on something that isn't its button, is not held. If the form is sent by it
  // after all (a handler that submits), the submission is stopped here, and the element is known from then on as
  // one that submits: the next press on it is held and shown. A form sent by `submit()` in the page's script raises
  // no event, and is not seen here.
  const submitsAnyway = new WeakSet();
  // Hears a press and what its form does, before the page does: at the window of the document they are in (a frame's
  // events don't come to the page's), and at the root of the component that holds the form (a `submit` doesn't leave it).
  // Gives what stops the hearing.
  const hear = (form, heard) => {
    const at = [realDoc(docOf(form)).defaultView, rootOf(form)].filter((n, i) => i === 0 || kindOf(n) === 11);
    for (const n of at) for (const type in heard) n.addEventListener(type, heard[type], true);
    return () => {
      for (const n of at) for (const type in heard) n.removeEventListener(type, heard[type], true);
    };
  };
  let pressWatch = null;
  const pressWatchEnd = () => {
    const w = pressWatch;
    pressWatch = null;
    if (!w) return { stopped: false };
    w.off();
    return { stopped: w.stopped };
  };
  const watchPress = (el, form) => {
    pressWatchEnd();
    const w = { stopped: false };
    const onSubmit = (e) => {
      if (e.target !== form) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      w.stopped = true;
      submitsAnyway.add(el);
    };
    const deaf = hear(form, { submit: onSubmit });
    // Ended by the action that armed it, as soon as it has pressed (`press_watched`); never kept past a moment more
    // (a person who takes the tab over and sends the form themselves is not stopped).
    const timer = setTimeout(() => { if (pressWatch === w) pressWatchEnd(); }, 2500);
    w.off = () => { deaf(); clearTimeout(timer); };
    pressWatch = w;
  };
  const NOTHING = { ref: 0, role: '', name: '', plain: '', hints: '', submit: false, href: '', method: '', choice: false, watched: false,
    actsAtOnce: false, onChange: false, heading: '', keys: '', form: null, members: [], near: [], message: false, text: false,
    oneLine: false, manyLines: false, click: true };
  const sendsVia = ({ target, to, watch }) => {
    let at;
    if (target) {
      const f = find(target);
      if (f.error) return f;
      at = f.el;
    } else {
      at = activeElement();
    }
    if (!at) return NOTHING;
    // (A component that came to life since the last look is no change of the page's tree.)
    noParts = false;
    const el = pressedOf(at) || at;
    let click = true;
    if (to) {
      // A drag: a click only where both of its ends are in the same pressed element.
      const end = find(to);
      click = !end.error && !takesText(el) && holds(el, end.el);
    }
    const form = el.form || aroundOf(el, 'form');
    const text = takesText(el);
    const choice = isChoice(el);
    const a = tagOf(el) === 'A' ? el : null;
    const href = a && /^https?:/i.test(a.href || '') ? String(a.href) : '';
    const submit = submits(el) || submitsAnyway.has(el);
    const formed = formOf(form, submits(el) ? el : null);
    // A choice that sends its form as it is made, by the handler in its markup. (One a script attached is not seen
    // here: the press is watched for it.)
    const SUBMITS = /\b(submit|requestSubmit|__doPostBack)\s*\(|\.click\s*\(/;
    const changes = (e) => !!e && SUBMITS.test(`${attrOf(e, 'onchange') || ''} ${attrOf(e, 'oninput') || ''}`);
    // Only an action about to press arms the watch (`watch`), and only where it could matter. An earlier one's
    // watch ends here whatever this one presses.
    if (watch) pressWatchEnd();
    const watched = !!watch && click && !!formed && formed.post && !formed.signIn && !submit && (!text || tagOf(el) === 'SELECT');
    if (watched) watchPress(el, form);
    return {
      // What the page calls it in its code: for an element with no name, and for a field (a chat's box is known by
      // its `name` as often as by its words).
      ref: refOf(el), role: role(el), name: name(el), plain: plainName(el), hints: plainName(el) && !text ? '' : hintsOf(el),
      submit, href, method: methodOf(el), choice, watched,
      actsAtOnce: (choice || tagOf(el) === 'SELECT') && !(form && formEls(form).some(submits)),
      onChange: (choice || tagOf(el) === 'SELECT') && (changes(el) || changes(form)),
      heading: headingOf(el), keys: keysOf(at === el ? el : at), form: formed, members: membersOf(el, form),
      near: text && !form ? nearOf(el) : [],
      message: text && (attrOf(el, 'enterkeyhint') || '').toLowerCase() === 'send',
      text, click,
      oneLine: tagOf(el) === 'INPUT' && text,
      // An editable region's own field (an input inside it inherits `isContentEditable`) is still one line.
      manyLines: tagOf(el) === 'TEXTAREA' || (el.isContentEditable && tagOf(el) !== 'INPUT'),
    };
  };

  // D-50: what the user's yes lets go is what the form holds at the press. Armed before the user is asked: the form's
  // snapshot (every field, hidden ones included, and where it goes) stays here, in the browser's own world, and is
  // never handed out. The press's click on the element and the form's submit are compared with it on the window's
  // capture phase, and stopped if anything differs (a page that rewrites the form as the press begins). The form is
  // read past the page's own names: a field named `elements` or `action` stands in for the form's own properties in
  // every world, so the prototype's getters are asked.
  let sendGuard = null;
  const formSnap = (form, via) => {
    // Its own fields, and the ones its components draw: the user is shown both.
    const own = formEls(form);
    const rows = [...own, ...drawnIn(form, 'input, textarea, select').filter((e) => !own.includes(e))].map((e) => {
      const tag = tagOf(e);
      const type = (attrOf(e, 'type') || '').toLowerCase();
      const value = tag === 'INPUT' && (type === 'checkbox' || type === 'radio') ? `${e.checked}:${e.value}`
        : tag === 'SELECT' ? Array.from(e.options).filter((o) => o.selected).map((o) => o.value).join('\u0001')
        : 'value' in e ? String(e.value) : '';
      return [tag, type, attrOf(e, 'name') || e.id || '', e.disabled ? 0 : 1, value];
    });
    const attr = (name) => (via && via.getAttribute && attrOf(via, name)) || '';
    return { where: JSON.stringify([FORM_ACTION.call(form), FORM_METHOD.call(form), attr('formaction'), attr('formmethod')]), rows };
  };
  // What changed, in words for the agent: a field's name (one line, short) and whether it was hidden, never a value.
  const snapChange = (a, b) => {
    if (a.where !== b.where) return 'where the form goes';
    if (a.rows.length !== b.rows.length) return 'the form\'s fields';
    for (let i = 0; i < a.rows.length; i++) {
      if (JSON.stringify(a.rows[i]) === JSON.stringify(b.rows[i])) continue;
      const [, type, name] = b.rows[i];
      const shown = cutAt(clean(String(name).replace(/[\u0000-\u001f\u007f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '')), 40) || 'unnamed';
      return `${type === 'hidden' ? 'a hidden field' : 'the field'} “${shown}”`;
    }
    return '';
  };
  const sendGuardEnd = () => {
    const g = sendGuard;
    sendGuard = null;
    if (!g) return { armed: false, stopped: '', what: '' };
    g.off();
    return { armed: true, stopped: g.stopped, what: g.what, clicked: g.clicked, submitted: g.submitted };
  };
  const sendGuardArm = ({ target }) => {
    sendGuardEnd();
    pressWatchEnd();
    const f = target ? find(target) : { el: activeElement() };
    if (f.error) return f;
    const el = f.el;
    const form = el && (el.form || aroundOf(el, 'form'));
    if (!form) return { armed: false };
    const at = formSnap(form, el);
    const g = { stopped: '', what: '', clicked: false, submitted: false };
    const stop = (e, how) => {
      const what = snapChange(at, formSnap(form, el));
      if (!what) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (!g.stopped) { g.stopped = how; g.what = what; }
    };
    const onClick = (e) => {
      if (!e.isTrusted || !e.composedPath().includes(el)) return;
      g.clicked = true;
      stop(e, 'click');
    };
    const onSubmit = (e) => {
      if (e.target !== form) return;
      g.submitted = true;
      stop(e, 'submit');
    };
    const deaf = hear(form, { click: onClick, submit: onSubmit });
    // The user's answer has a time limit of its own; whatever happens, never kept past this.
    const timer = setTimeout(() => { if (sendGuard === g) sendGuardEnd(); }, 180000);
    g.off = () => { deaf(); clearTimeout(timer); };
    sendGuard = g;
    return { armed: true };
  };

  // What a step of the built-in assistant aims at, for the user's question before it: the element's role and
  // name, whether it is a plain link (it only goes to an address), the kind of field it is if it is one the
  // assistant never types into, and the site.
  const stepFacts = ({ target }) => {
    const f = target ? find(target) : { el: activeElement() };
    if (f.error) return { error: f.error };
    const el = f.el;
    const site = location.hostname;
    if (!el) return { role: '', name: '', link: false, field: '', site };
    const a = closestOf(el, 'a[href]');
    const href = a ? (attrOf(a, 'href') || '').trim() : '';
    const link = !!a && /^https?:/i.test(a.href) && href !== '' && !href.startsWith('#') && !hasAttrOf(a, 'onclick') &&
      !closestOf(el, 'button, [role=button]');
    const input = closestOf(el, 'input, textarea, select, [contenteditable=""], [contenteditable=true]') || el;
    return { role: role(el), name: name(el), link, field: fieldKind(input).kind, site };
  };

  // `capitals`: not there, but the same words are with other capitals.
  const hasText = (text) => {
    if (!pageDoc.body) return { ok: false };
    const says = [innerTextOf(pageDoc.body), deepText()];
    if (says.some((s) => s.includes(text))) return { ok: true };
    return { ok: false, capitals: says.some((s) => s.toLowerCase().includes(text.toLowerCase())) };
  };

  // Structured extraction (`tree.extract`). Only visible content; layout tables are skipped.
  const cellText = (el) => clean(innerTextOf(el) || textOf(el) || '');
  const shown = (el) => {
    const r = rectOf(el);
    return r.width > 0 && r.height > 0 && cs(el).visibility !== 'hidden';
  };
  // The page's main heading as it shows, one line of it and without its numbers (an order's, a date's): what a test of
  // what was done here looks for at its end.
  const mainHeading = () => {
    const h = deepIn(document, 'h1, [role=heading][aria-level="1"]').find((el) => shown(el) && oneLine(innerTextOf(el)));
    const lines = h ? innerTextOf(h).split('\n').map(oneLine) : [''];
    return { text: steadyWords(lines.reduce((x, y) => (y.length > x.length ? y : x))) };
  };
  const extract = ({ kinds, target, max }) => {
    let root = document;
    if (target) {
      const f = find(target);
      if (f.error) return f;
      root = f.el;
    }
    const want = (k) => !kinds.length || kinds.includes(k);
    // The scope element itself counts too (extracting "this form").
    const all = (sel) => [...(root !== document && matchesOf(root, sel) ? [root] : []),
      ...(root === document ? deepQuery(sel) : deepIn(root, sel))].filter(shown);
    const out = {};
    if (want('tables')) {
      out.tables = [];
      for (const t of all('table')) {
        if (out.tables.length >= max) break;
        const rows = [...t.rows].filter((r) => shown(r));
        const isLayout = attrOf(t, 'role') === 'presentation' || qsOf(t, 'table') ||
          rows.every((r) => r.cells.length <= 1);
        if (isLayout || !rows.length) continue;
        let headers = [];
        let body = rows;
        const head = t.tHead && t.tHead.rows[0];
        if (head) {
          headers = [...head.cells].map(cellText);
          body = rows.filter((r) => parentOf(r) !== t.tHead);
        } else if ([...rows[0].cells].every((c) => tagOf(c) === 'TH')) {
          headers = [...rows[0].cells].map(cellText);
          body = rows.slice(1);
        }
        out.tables.push({
          ref: refOf(t),
          caption: t.caption ? cellText(t.caption) : '',
          headers,
          rows: body.slice(0, max).map((r) => [...r.cells].map(cellText)),
          more_rows: Math.max(0, body.length - max),
        });
      }
    }
    if (want('lists')) {
      out.lists = [];
      for (const l of all('ul, ol')) {
        if (out.lists.length >= max) break;
        // Navigation menus are links, not data; nested lists are part of their parent.
        if (closestOf(l, 'nav') || closestOf(parentOf(l), 'ul, ol')) continue;
        const items = [...childrenOf(l)].filter((c) => tagOf(c) === 'LI' && shown(c)).map(cellText).filter(Boolean);
        if (items.length < 2) continue;
        out.lists.push({ ref: refOf(l), ordered: tagOf(l) === 'OL', items: items.slice(0, max),
          more_items: Math.max(0, items.length - max) });
      }
    }
    if (want('forms')) {
      out.forms = [];
      const fieldOf = (el) => {
        const tag = tagOf(el).toLowerCase();
        const type = tag === 'input' ? (el.type || 'text') : tag;
        const f = { ref: refOf(el), type, name: el.name || '', label: name(el), required: el.required,
          disabled: el.disabled };
        if (type === 'checkbox' || type === 'radio') f.checked = el.checked;
        else if (!isSecret(el) && type !== 'file') f.value = el.value;
        if (tag === 'select') f.options = [...el.options].map((o) => clean(o.text));
        return f;
      };
      const forms = all('form');
      // Fields outside any form count as one implicit form when there are some.
      const loose = all('input, select, textarea').filter((e) => !e.form && e.type !== 'hidden');
      for (const form of forms.slice(0, max)) {
        const fields = formEls(form).filter((e) => /^(INPUT|SELECT|TEXTAREA)$/.test(tagOf(e)) &&
          e.type !== 'hidden' && e.type !== 'submit' && e.type !== 'button' && e.type !== 'reset' && shown(e));
        const submit = formEls(form).filter((e) => (tagOf(e) === 'BUTTON' && (e.type || 'submit') === 'submit') ||
          (tagOf(e) === 'INPUT' && (e.type === 'submit' || e.type === 'image'))).filter(shown);
        out.forms.push({ ref: refOf(form), name: attrOf(form, 'name') || attrOf(form, 'aria-label') || '',
          action: attrOf(form, 'action') ? FORM_ACTION.call(form) : '', method: (attrOf(form, 'method') || '').toLowerCase(),
          fields: fields.slice(0, max).map(fieldOf), submit: submit.map(refOf) });
      }
      if (loose.length && out.forms.length < max) {
        out.forms.push({ ref: refOf(root === document ? pageDoc.body : root), name: '', action: '', method: '',
          fields: loose.slice(0, max).map(fieldOf), submit: [] });
      }
    }
    if (want('jsonld')) {
      out.jsonld = [];
      for (const s of R(root).querySelectorAll('script[type="application/ld+json"]')) {
        if (out.jsonld.length >= max) break;
        try {
          out.jsonld.push(JSON.parse(textOf(s)));
        } catch (e) {}
      }
    }
    // Only when asked for: a page has many images and few callers want them.
    if (kinds.includes('images')) {
      out.images = [];
      for (const img of all('img')) {
        if (out.images.length >= max) break;
        const r = rectOf(img);
        // Icons and spacers aren't what anyone looks for.
        if (r.width < 32 || r.height < 32) continue;
        let src = img.currentSrc || img.src || '';
        // A lazy image keeps its address aside until it's scrolled to.
        if (!/^https?:/.test(src)) src = img.dataset.src || img.dataset.lazySrc || img.dataset.original || src;
        if (!/^https?:/.test(src)) continue;
        const a = closestOf(img, 'a[href]');
        const im = { ref: refOf(img), src, alt: clean(attrOf(img, 'alt') || ''),
          width: img.naturalWidth || Math.round(r.width), height: img.naturalHeight || Math.round(r.height) };
        if (a && /^https?:/.test(a.href)) im.link = a.href;
        out.images.push(im);
      }
    }
    if (want('meta') && root === document) {
      const meta = {};
      if (pageDoc.title) meta.title = clean(pageDoc.title);
      if (pageDoc.documentElement.lang) meta.lang = pageDoc.documentElement.lang;
      const canonical = pageDoc.querySelector('link[rel="canonical"]');
      if (canonical && canonical.href) meta.canonical = canonical.href;
      for (const m of pageDoc.querySelectorAll('meta[name], meta[property]')) {
        const key = (attrOf(m, 'property') || attrOf(m, 'name')).toLowerCase();
        const v = attrOf(m, 'content');
        if (v && (key === 'description' || key === 'author' || key === 'keywords' || key.startsWith('og:') ||
            key.startsWith('twitter:') || key.startsWith('article:'))) meta[key] = cutAt(oneLine(v), 500);
      }
      out.meta = meta;
    }
    return out;
  };

  // A selector that finds this element again after navigation (for agent notes): a unique id, test id, name
  // or label if there is one, else a short tag / nth-of-type path up to a uniquely identified ancestor.
  const cssEscape = (v) => (window.CSS && CSS.escape ? CSS.escape(v) : v.replace(/["\\\]\[]/g, '\\$&'));
  const unique = (sel, doc) => {
    try {
      return R(doc).querySelectorAll(sel).length === 1;
    } catch (e) {
      return false;
    }
  };
  const stableSelector = (el) => {
    const doc = docOf(el);
    const tag = tagOf(el).toLowerCase();
    const tries = [];
    const id = attrOf(el, 'id');
    if (id && !/\d{4,}/.test(id)) tries.push('#' + cssEscape(id));
    for (const a of ['data-testid', 'data-test', 'data-qa', 'name', 'aria-label']) {
      const v = attrOf(el, a);
      if (v) tries.push(`${tag}[${a}="${v.replace(/"/g, '\\"')}"]`);
    }
    for (const t of tries) if (unique(t, doc)) return t;
    const parts = [];
    for (let e = el; e && e !== R(doc).documentElement && parts.length < 6; e = parentOf(e)) {
      const id = attrOf(e, 'id');
      if (e !== el && id && !/\d{4,}/.test(id) && unique('#' + cssEscape(id), doc)) {
        parts.unshift('#' + cssEscape(id));
        break;
      }
      let p = tagOf(e).toLowerCase();
      const same = parentOf(e) ? [...childrenOf(parentOf(e))].filter((c) => tagOf(c) === tagOf(e)) : [];
      if (same.length > 1) p += `:nth-of-type(${same.indexOf(e) + 1})`;
      parts.unshift(p);
    }
    return parts.join(' > ');
  };

  // What an agent note stores about an element (`notes.add` with a ref).
  const noteTarget = (target) => {
    const f = find(target);
    if (f.error) return f;
    return { selector: stableSelector(f.el), role: role(f.el), name: name(f.el) };
  };

  // Refs of the view's elements each note selector matches (attaching notes to `tree.view` nodes).
  const noteRefs = (selectors) => {
    const out = {};
    for (const [id, sel] of Object.entries(selectors)) {
      try {
        out[id] = deepQuery(sel).map(refOf);
      } catch (e) {
        out[id] = [];
      }
    }
    return out;
  };

  const exists = (selector) => {
    try {
      return { ok: !!deepFirst(selector) };
    } catch (e) {
      return { ok: false };
    }
  };

  // The first element a CSS selector matches (shadow roots included), as a ref; none for no match or no valid CSS.
  // Asked of a frame of another site when the page's own document matches nothing.
  const selectorRef = (selector) => {
    try {
      const el = deepFirst(selector);
      return { ref: el ? refOf(el) : null };
    } catch (e) {
      return { ref: null };
    }
  };

  // The page's frame elements (shadow roots included), as refs: where frames of another site may be.
  const frameElements = () => deepQuery('iframe, frame').map(refOf);

  // What a wheel turned over `el` scrolls: the nearest box around it with room left that way, else the document.
  const hasRoom = (box, dx, dy) =>
    (dy > 0 && box.scrollTop + box.clientHeight < box.scrollHeight - 1) || (dy < 0 && box.scrollTop > 0) ||
    (dx > 0 && box.scrollLeft + box.clientWidth < box.scrollWidth - 1) || (dx < 0 && box.scrollLeft > 0);
  const scrollerOf = (el, dx, dy) => {
    const doc = pageDoc.scrollingElement || pageDoc.documentElement;
    for (let n = el; n && n !== doc && n !== pageDoc.body; n = parentOf(n) || (rootOf(n) && rootOf(n).host)) {
      if (!(n instanceof Element)) break;
      const cs = getComputedStyle(n);
      const scrolls = (v) => v === 'auto' || v === 'scroll' || v === 'overlay';
      if (((dy && scrolls(cs.overflowY)) || (dx && scrolls(cs.overflowX))) && hasRoom(n, dx, dy)) return n;
    }
    return doc;
  };
  // The farthest one stroke of the fingers on a trackpad goes (`pointer::STROKE`), and the most one scroll turns.
  const STROKE = 2000;
  const MOST_SCROLL = 3 * STROKE;
  const room = (box, dx, dy) => [
    dx > 0 ? Math.min(dx, box.scrollWidth - box.clientWidth - box.scrollLeft) : Math.max(dx, -box.scrollLeft),
    dy > 0 ? Math.min(dy, box.scrollHeight - box.clientHeight - box.scrollTop) : Math.max(dy, -box.scrollTop),
  ];
  // A scroll by a distance with the wheel (`act_scroll`): where the pointer goes for it, and what is there to
  // scroll. With a target, over the target (a list inside the page scrolls); without, over a part of the page
  // where the page itself takes the wheel. `ok: false`: no such place (every candidate lies over a box of its own).
  let wheeled = null;
  const wheelPlan = ({ target, dx, dy }) => {
    dx = dx || 0; dy = dy || 0;
    const doc = pageDoc.scrollingElement || pageDoc.documentElement;
    let x, y, box, ref = 0;
    if (target) {
      const f = find(target);
      if (f.error) return f;
      let r = rectOf(f.el);
      if (r.bottom <= 0 || r.top >= innerHeight || r.right <= 0 || r.left >= innerWidth) {
        f.el.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
        r = rectOf(f.el);
      }
      const left = Math.max(r.left, 0), right = Math.min(r.right, innerWidth);
      const top = Math.max(r.top, 0), bottom = Math.min(r.bottom, innerHeight);
      if (right <= left || bottom <= top) return { error: 'not_actionable', reason: 'invisible' };
      const [ox, oy] = frameOffset(f.el);
      x = (left + right) / 2 + ox; y = (top + bottom) / 2 + oy;
      box = scrollerOf(realDoc(docOf(f.el)).elementFromPoint((left + right) / 2, (top + bottom) / 2) || f.el, dx, dy);
      ref = refOf(f.el);
    } else {
      const spots = [[0.5, 0.5], [0.5, 0.3], [0.3, 0.5], [0.7, 0.5], [0.5, 0.7], [0.15, 0.5], [0.85, 0.5], [0.5, 0.12]];
      const free = spots.map(([fx, fy]) => [innerWidth * fx, innerHeight * fy])
        .find(([px, py]) => { const el = pageDoc.elementFromPoint(px, py); return el && !(el instanceof HTMLIFrameElement) && scrollerOf(el, dx, dy) === doc; });
      if (!free) return { ok: false };
      [x, y] = free;
      box = doc;
    }
    // As far as there is to go, a few strokes at most: a scroll asked for farther goes that far (its answer says
    // where it got), never a run of strokes past the end of the page.
    const most = (v) => Math.max(-MOST_SCROLL, Math.min(MOST_SCROLL, v));
    const [wx, wy] = room(box, most(dx), most(dy));
    wheeled = { box: new WeakRef(box), left: box.scrollLeft, top: box.scrollTop, wx, wy };
    return { ok: true, ref, x, y, wx, wy };
  };
  // How far the wheel's scroll still is from where it was to end (it travels over a few frames).
  const wheelLeft = () => {
    const box = wheeled && wheeled.box.deref();
    if (!box) return { x: 0, y: 0 };
    return { x: wheeled.wx - (box.scrollLeft - wheeled.left), y: wheeled.wy - (box.scrollTop - wheeled.top) };
  };
  // The rest of the way from script, where the wheel didn't take the box all of it.
  const wheelFinish = () => {
    const box = wheeled && wheeled.box.deref();
    const left = wheelLeft();
    if (box) box.scrollBy({ left: left.x, top: left.y, behavior: 'instant' });
    return { ref: 0 };
  };

  const scroll = ({ target, dx, dy }) => {
    if (target) {
      const f = find(target);
      if (f.error) return f;
      f.el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      return { ref: refOf(f.el) };
    }
    const was = scrollY;
    window.scrollBy({ left: dx || 0, top: dy || 0, behavior: 'instant' });
    // The engine fires `scroll` at its next frame, which an agent's unseen window may draw late: the page's own
    // listeners (a feed that loads more at its bottom) are told now, while the action waits for what they do.
    // `pageDoc` is the document read through its prototypes already (`realDoc`), not a node to hand a getter.
    if (scrollY !== was) pageDoc.dispatchEvent(new Event('scroll', { bubbles: true }));
    return { ref: 0 };
  };

  // Where a scroll leaves the page, against where it was (`act_scroll`): how far down, how tall the page is, how
  // many items (rows, posts, list items) it holds and the last one's words, and whether it shows that it's loading.
  // The biggest run of elements of one kind side by side (same parent, tag and first class), at least five: a list
  // drawn with plain `div`s, as many sites draw their feeds, which ITEM and ROW don't see.
  const repeatedRun = () => {
    let best = [];
    for (const parent of pageDoc.querySelectorAll('body *')) {
      if (parent.childElementCount < 5) continue;
      const groups = new Map();
      for (const c of childrenOf(parent)) {
        const k = tagOf(c) + '.' + (c.classList[0] || '');
        const g = groups.get(k);
        if (g) g.push(c); else groups.set(k, [c]);
      }
      for (const g of groups.values()) if (g.length > best.length) best = g;
    }
    return best.length >= 5 ? best.filter((el) => rectOf(el).height > 0) : [];
  };

  const scrollMark = () => {
    const doc = pageDoc.scrollingElement || pageDoc.documentElement;
    let items = deepQuery(ITEM + ',' + ROW).filter((el) => rectOf(el).height > 0);
    const run = repeatedRun();
    if (run.length > items.length) items = run;
    const last = items.length ? cutAt(clean(innerTextOf(items[items.length - 1]) || ''), 60) : '';
    const busy = deepQuery('[aria-busy=true],[role=progressbar]').some(shown);
    return { y: Math.round(scrollY), h: doc.scrollHeight, view: innerHeight, items: items.length, last, busy };
  };

  const focus = (target) => {
    const f = find(target);
    if (f.error) return f;
    f.el.focus();
    return focused().ref === refOf(f.el) ? { ref: refOf(f.el), desc: descOf(f.el) } : { error: 'not_actionable', reason: 'not focusable' };
  };

  const checkedOf = (target) => {
    const f = find(target);
    if (f.error) return f;
    const el = f.el;
    const aria = attrOf(el, 'aria-checked');
    if (!('checked' in el) && aria === null) return { error: 'not_actionable', reason: 'not checkable' };
    return { ref: refOf(el), checked: 'checked' in el ? !!el.checked : aria === 'true', desc: descOf(el) };
  };

  // The image an element shows (`act.copy_image`): itself, or the first image inside it.
  const imageOf = (target) => {
    const f = find(target);
    if (f.error) return f;
    const img = tagOf(f.el) === 'IMG' ? f.el : deepIn(f.el, 'img')[0];
    if (!img) return { error: 'not_actionable', reason: 'no image there' };
    return { ref: refOf(img), src: img.currentSrc || img.src || '' };
  };

  // The file an element offers (the assistant's `read_file`): the link it is or is in, else an embedded document's
  // address (an object, embed or frame), else the first link inside it.
  const fileOf = (target) => {
    const f = find(target);
    if (f.error) return f;
    const el = f.el;
    const a = closestOf(el, 'a[href]') || (matchesOf(el, 'object[data], embed[src], iframe[src]') ? el : null) || deepIn(el, 'a[href]')[0];
    const src = !a ? '' : tagOf(a) === 'OBJECT' ? a.data : tagOf(a) === 'A' ? a.href : a.src;
    if (!src) return { error: 'not_actionable', reason: 'no link to a file there' };
    return { ref: refOf(a), src };
  };

  // Gives a file from the agent's own clipboard (`act.paste`) to an element: a file input takes it; anything else
  // gets the paste event sites listen for, then a drop if the paste wasn't taken. The user's clipboard is never
  // involved.
  const pasteFile = ({ target, name, mime, b64 }) => {
    let el = pageDoc.activeElement;
    if (target) {
      const f = find(target);
      if (f.error) return f;
      el = f.el;
    }
    if (!el || el === pageDoc.body || el === pageDoc.documentElement) {
      return { error: 'not_actionable', reason: 'nothing to paste into: give a target' };
    }
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const file = new File([bytes], name, { type: mime });
    const data = () => {
      const dt = new DataTransfer();
      dt.items.add(file);
      return dt;
    };
    // A file input, or the button over a hidden one ("Attach"): the input takes the file.
    const input = fileInputOf(el);
    if (input) {
      input.files = data().files;
      dispatchOf(input, new Event('input', { bubbles: true, composed: true }));
      dispatchOf(input, new Event('change', { bubbles: true, composed: true }));
      return { ref: refOf(el), how: 'input', desc: descOf(el) };
    }
    if (typeof el.focus === 'function') el.focus();
    const paste = new ClipboardEvent('paste', { clipboardData: data(), bubbles: true, cancelable: true });
    dispatchOf(el, paste);
    if (paste.defaultPrevented) return { ref: refOf(el), how: 'paste', desc: descOf(el) };
    const opts = { dataTransfer: data(), bubbles: true, cancelable: true };
    dispatchOf(el, new DragEvent('dragenter', opts));
    dispatchOf(el, new DragEvent('dragover', opts));
    const drop = new DragEvent('drop', opts);
    dispatchOf(el, drop);
    if (drop.defaultPrevented) return { ref: refOf(el), how: 'drop', desc: descOf(el) };
    return { error: 'not_actionable', reason: 'the page took neither a pasted nor a dropped file there' };
  };

  // How `act.upload` gives files to the target: straight to its file input when that input is hidden (the target
  // is it, or the button that opens it), else by clicking the target and answering the file chooser it opens.
  const uploadPlan = ({ target }) => {
    const f = find(target);
    if (f.error) return f;
    const input = fileInputOf(f.el);
    if (!input) return { direct: false };
    return { direct: !visible(input, rectOf(input)), multiple: !!input.multiple };
  };

  // Files (`[{name, mime, b64}]`) given straight to the target's file input, as a chooser would: then `input` and
  // `change`. Answers how many files the input holds.
  const setFiles = ({ target, files }) => {
    const f = find(target);
    if (f.error) return f;
    const input = fileInputOf(f.el);
    if (!input) return { error: 'not_actionable', reason: 'no file input there' };
    if (!input.multiple && files.length > 1) return { error: 'invalid_request', reason: 'this input takes one file' };
    const dt = new DataTransfer();
    for (const x of files) {
      dt.items.add(new File([Uint8Array.from(atob(x.b64), (c) => c.charCodeAt(0))], x.name, { type: x.mime }));
    }
    input.files = dt.files;
    dispatchOf(input, new Event('input', { bubbles: true, composed: true }));
    dispatchOf(input, new Event('change', { bubbles: true, composed: true }));
    return { ref: refOf(f.el), count: input.files.length, desc: descOf(f.el) };
  };

  // The names of the files the target's file input holds (after an upload).
  const heldFiles = ({ target }) => {
    const f = find(target);
    if (f.error) return { names: [] };
    const input = fileInputOf(f.el);
    return { names: input && input.files ? [...input.files].map((x) => x.name) : [] };
  };

  // Picking an option with the keyboard (`act_select`), as a person at a closed list does: a letter typed at the
  // focused list takes it to the next option that starts with it, with no menu. `key`: the letter, when that one
  // press lands on the option asked for (the first with its letter after the one shown); `index`: where it must end.
  const selectPlan = ({ target, value, label }) => {
    const f = find(target);
    if (f.error) return f;
    const el = f.el;
    if (tagOf(el) !== 'SELECT' || el.multiple || el.size > 1 || !enabled(el)) return { ref: refOf(el), key: null, index: -1, item: -1 };
    const options = [...el.options];
    const index = options.findIndex((o) =>
      value !== undefined && value !== null ? o.value === value : clean(textOf(o)) === clean(label));
    const shown = (o) => (o.label || o.text || '').trimStart().toLowerCase();
    const off = (o) => o.disabled || (parentOf(o) instanceof HTMLOptGroupElement && parentOf(o).disabled);
    let key = null;
    if (index >= 0 && index !== el.selectedIndex && !off(options[index])) {
      const letter = shown(options[index])[0];
      if (letter && /^[a-z0-9]$/.test(letter)) {
        const from = Math.max(el.selectedIndex, 0);
        for (let i = 1; i <= options.length; i++) {
          const at = (from + i) % options.length;
          if (!off(options[at]) && shown(options[at]).startsWith(letter)) {
            if (at === index) key = letter;
            break;
          }
        }
      }
    }
    // Where the option is in the list's menu: its items are the list's own, a group's label and a separator each
    // taking one.
    let item = -1;
    if (index >= 0) {
      let n = 0;
      for (const child of childrenOf(el)) {
        if (child instanceof HTMLOptGroupElement) {
          n += 1;
          for (const o of childrenOf(child)) {
            if (o === options[index]) item = n;
            if (o instanceof HTMLOptionElement) n += 1;
          }
        } else if (child instanceof HTMLOptionElement) {
          if (child === options[index]) item = n;
          n += 1;
        } else if (child instanceof HTMLHRElement) {
          n += 1;
        }
      }
    }
    return { ref: refOf(el), key, index, item, off: index >= 0 && off(options[index]), current: el.selectedIndex };
  };
  // An option of a list shown open (`size` above one, or `multiple`) as a hand picks it: where its row is in the list
  // (the list draws its rows itself: they have no box of their own), after the list has turned under the wheel to
  // show it (`{ bring }`, one turn at a time). `{ index: -1 }`: not such a list, or no such option to pick.
  const listPick = ({ target, value, label }) => {
    const f = find(target);
    if (f.error) return f;
    const el = f.el;
    if (tagOf(el) !== 'SELECT' || !(el.multiple || el.size > 1) || !enabled(el)) return { index: -1 };
    const options = [...el.options];
    const index = options.findIndex((o) =>
      value !== undefined && value !== null ? o.value === value : clean(textOf(o)) === clean(label));
    const off = (o) => o.disabled || (parentOf(o) instanceof HTMLOptGroupElement && parentOf(o).disabled);
    if (index < 0 || off(options[index])) return { index: -1 };
    // The list's rows: its options, and a group's label before the group's options.
    const rows = [];
    for (const child of childrenOf(el)) {
      if (child instanceof HTMLOptGroupElement) {
        rows.push(child);
        for (const o of childrenOf(child)) if (o instanceof HTMLOptionElement) rows.push(o);
      } else if (child instanceof HTMLOptionElement) {
        rows.push(child);
      }
    }
    const row = rows.indexOf(options[index]);
    if (row < 0 || !rows.length) return { index: -1 };
    const cs = getComputedStyle(el);
    const padTop = parseFloat(cs.paddingTop) || 0, padBottom = parseFloat(cs.paddingBottom) || 0;
    const height = (el.scrollHeight - padTop - padBottom) / rows.length;
    const r = rectOf(el);
    const top = r.top + el.clientTop;
    const rowTop = padTop + row * height - el.scrollTop;
    const [ox, oy] = frameOffset(el);
    if (rowTop < -1 || rowTop + height > el.clientHeight + 1) {
      const dy = rowTop + height / 2 - el.clientHeight / 2;
      const [, wy] = room(el, 0, dy);
      if (Math.abs(wy) < 1) return { index: -1 };
      wheeled = { box: new WeakRef(el), left: el.scrollLeft, top: el.scrollTop, wx: 0, wy };
      return { bring: { x: r.left + r.width / 2 + ox, y: top + el.clientHeight / 2 + oy, dx: 0, dy: wy } };
    }
    const left = r.left + el.clientLeft;
    return { ref: refOf(el), index, x: left + el.clientWidth / 2 + ox, y: top + rowTop + height / 2 + oy };
  };
  const selectedIs = ({ target, index }) => {
    const f = find(target);
    return { is: !f.error && f.el.selectedIndex === index };
  };

  // The list shows the option already: chosen again by a person it changes nothing, and the page hears nothing.
  // (In a list that takes several, only when it is the one option chosen: a hand's plain press leaves it alone.)
  const shownAlready = (el, opt) =>
    el.multiple ? el.selectedOptions.length === 1 && el.selectedOptions[0] === opt : el.options[el.selectedIndex] === opt;
  const selectShown = ({ target, value, label }) => {
    const f = find(target);
    if (f.error) return f;
    const el = f.el;
    if (tagOf(el) !== 'SELECT') return { ref: refOf(el), already: false, desc: descOf(el) };
    const opt = [...el.options].find((o) =>
      value !== undefined && value !== null ? o.value === value : clean(textOf(o)) === clean(label));
    return { ref: refOf(el), already: !!opt && shownAlready(el, opt), desc: { ...descOf(el), option: opt ? clean(opt.label || textOf(opt)) : undefined } };
  };

  const select = ({ target, value, label }) => {
    const f = find(target);
    if (f.error) return f;
    const el = f.el;
    if (tagOf(el) !== 'SELECT') return { error: 'not_actionable', reason: 'not a select' };
    if (!enabled(el)) return { error: 'not_actionable', reason: 'disabled' };
    const opt = [...el.options].find((o) =>
      value !== undefined && value !== null ? o.value === value : clean(textOf(o)) === clean(label));
    if (!opt) {
      const all = [...el.options].filter((o) => !o.disabled).map((o) => JSON.stringify(clean(o.label || textOf(o))));
      const shown = all.slice(0, 30).join(', ') + (all.length > 30 ? `, … (${all.length} options)` : '');
      return { error: 'not_actionable', reason: `no such option; ${shown ? `the options are ${shown}` : 'the list has none yet'}` };
    }
    if (opt.disabled) return { error: 'not_actionable', reason: 'option disabled' };
    if (shownAlready(el, opt)) return { ref: refOf(el), already: true };
    el.value = opt.value;
    dispatchOf(el, new Event('input', { bubbles: true }));
    dispatchOf(el, new Event('change', { bubbles: true }));
    return { ref: refOf(el) };
  };

  // Settle signals: when the document last changed structurally (nodes added / removed, text changed —
  // attribute churn from animations is ignored) and when a network resource last completed. A node that changed
  // more than once within the last second (a clock, a ticker, a live counter) is "hot": its changes don't break
  // the quiet, so a page with a running clock can still settle.
  let activity = null;
  const HOT_WINDOW = 1000;
  const changedNode = (m) => (kindOf(m.target) === 3 ? m.target.parentNode : m.target);
  // Activity is watched in the document and in the shadow roots and frames a view found (a chat app's conversation
  // in a shadow root reacts there, not in the document).
  let activityObserver = null;
  const activityRoots = new WeakSet();
  const observeActivity = () => {
    for (const r of knownRoots()) {
      if (activityRoots.has(r)) continue;
      activityRoots.add(r);
      activityObserver.observe(r, { childList: true, subtree: true, characterData: true });
    }
  };
  const DATA_REQUESTS = new Set(['fetch', 'xmlhttprequest', 'script']);
  const early = () => (Object.hasOwn(globalThis, '__pwEarly') ? globalThis.__pwEarly : null);
  const startActivity = () => {
    if (activity) {
      observeActivity();
      return;
    }
    // `raw`: every change, hot nodes too (whether anything changed at all, for what an action made appear).
    // From the document's first moment when an agent's tab tracked it (`activity_start.js`), else from now.
    const e = early();
    const t = performance.now();
    // `markAt`: when the last action began (`activityMark`); `lookAt`: the last look while one settles. `wild`: nodes
    // that kept changing with no action on its way (a clock, a ticker): those are the hot ones. A node whose changes
    // come only after presses (a counter's number pressed twice in a second) is no clock: its change is a reaction.
    activity = { dom: e ? e.dom : t, net: e ? e.net : t, data: e ? e.data : t, count: 0, raw: 0, last: new WeakMap(),
      markAt: -Infinity, lookAt: -Infinity, wild: new WeakSet() };
    activityObserver = new MutationObserver((ms) => {
      const now = performance.now();
      activity.raw++;
      let counted = false;
      const settling = now - activity.lookAt < 300;
      for (const m of ms) {
        const node = changedNode(m);
        if (!node) continue;
        const prev = activity.last.get(node);
        activity.last.set(node, now);
        if (!settling && prev !== undefined && now - prev <= 2 * HOT_WINDOW) activity.wild.add(node);
        const afterAnEarlierAction = prev !== undefined && prev < activity.markAt && !activity.wild.has(node);
        if (prev === undefined || now - prev > HOT_WINDOW || afterAnEarlierAction) counted = true;
      }
      if (counted) {
        activity.dom = now;
        activity.count++;
      }
    });
    observeActivity();
    try {
      new PerformanceObserver((list) => {
        activity.net = performance.now();
        activity.count++;
        // Requests that bring content (a script's data, more script): not images, styles' icons or beacons.
        if (list.getEntries().some((e) => DATA_REQUESTS.has(e.initiatorType))) activity.data = performance.now();
      }).observe({ type: 'resource', buffered: false });
    } catch (e) {}
  };

  // What an action made the page show, against a mark taken right before it: images that came up (a pasted photo's
  // preview, a picture sent in a chat) and lines added to its live regions (a chat's message log, a status line,
  // an alert). So the answer says what happened instead of leaving it to a guess.
  const LIVE = '[role=log],[role=status],[role=alert],[role=feed],[aria-live=polite],[aria-live=assertive]';
  let contentMark = null;
  // The document and the shadow roots / frames seen so far (a view finds them): one query each, no tree walk, so
  // the mark costs an action little.
  const knownRoots = () => {
    const found = [];
    visitRoots((root) => found.push(root));
    return found;
  };
  const markContent = () => {
    const imgs = new WeakSet();
    const live = new WeakMap();
    const rs = knownRoots();
    for (const r of rs) {
      for (const el of R(r).querySelectorAll('img,' + LIVE)) {
        if (tagOf(el) === 'IMG') imgs.add(el);
        else live.set(el, { text: innerTextOf(el) || '', label: labelOf(el) });
      }
    }
    contentMark = { doc: DOC, imgs, live, roots: new WeakSet(rs) };
  };
  const textLines = (t) => t.split('\n').map(clean).filter(Boolean);
  const quoted = (words) => (words ? ' “' + cutAt(words, 60) + '”' : '');
  // The name a page gives a region: its label, or an element outside it. Never what the region says.
  const labelOf = (r) => clean(attrOf(r, 'aria-label')) ||
    clean(namedIn(r, 'aria-labelledby').filter((e) => !containsOf(r, e)).map((e) => wordsOf(e) || '').join(' '));
  // A region that spoke, by its role and the name it had before (`was`): the journal keeps this and not the words, so
  // a name that came with them stays out.
  const regionName = (r, was) => {
    const label = labelOf(r);
    return (role(r) === 'generic' ? 'region' : role(r)) + quoted(was && was.label === label ? label : '');
  };
  const contentSince = () => {
    const m = contentMark;
    contentMark = null;
    if (!m || m.doc !== DOC) return { images: [], said: [] };
    const images = [];
    const said = [];
    // Only where the mark looked: a root found since would count all it holds as new.
    const found = knownRoots().filter((r) => m.roots.has(r)).flatMap((r) => Array.from(R(r).querySelectorAll('img,' + LIVE)));
    for (const el of found) {
      if (tagOf(el) === 'IMG') {
        if (m.imgs.has(el) || images.length >= 6) continue;
        const r = rectOf(el);
        if (r.width < 24 || r.height < 24 || !visible(el, r)) continue;
        const alt = cutAt(clean(attrOf(el, 'alt') || ''), 80);
        const w = el.naturalWidth || Math.round(r.width);
        const h = el.naturalHeight || Math.round(r.height);
        const region = closestOf(el, LIVE);
        images.push(`${alt ? '“' + alt + '”' : 'an image'} ${w}×${h}${region ? ' in ' + regionName(region, m.live.get(region)) : ''}`);
        continue;
      }
      if (said.length >= 3) continue;
      const was = m.live.get(el);
      const before = was && was.text;
      const now = innerTextOf(el) || '';
      if (before === now) continue;
      const had = new Map();
      for (const l of textLines(before || '')) had.set(l, (had.get(l) || 0) + 1);
      const added = [];
      for (const l of textLines(now)) {
        const k = had.get(l) || 0;
        if (k) had.set(l, k - 1);
        else added.push(l);
      }
      if (!added.length) continue;
      const text = added.join(' · ');
      said.push(`${regionName(el, was)}: ${text.length > 300 ? cutAt(text, 300) + '…' : text}`);
    }
    return { images, said };
  };

  // Right before an action: starts the tracker if needed and returns the baseline count.
  const activityMark = () => {
    startActivity();
    activity.markAt = performance.now();
    markContent();
    return { count: activity.count, raw: activity.raw, doc: DOC };
  };

  // With `state`, also the state token: the settle loop's last look at the page is the action's result state,
  // without another call.
  const activitySince = (opts) => {
    startActivity();
    const now = performance.now();
    activity.lookAt = now;
    const since = { dom: Math.round(now - activity.dom), net: Math.round(now - activity.net), count: activity.count,
      raw: activity.raw, doc: DOC };
    if (opts && opts.state) {
      placed = null;
      since.state = token();
    }
    if (opts && opts.asked) since.ended = endedOf(opts.asked);
    return since;
  };

  // How long the DOM and the page's data requests have been quiet, and the document's age (for a look at a page
  // that just loaded and may still be filling itself in: `settle_young`). Telemetry, ads and icons don't count.
  const quietness = () => {
    startActivity();
    const now = performance.now();
    return { dom: Math.round(now - activity.dom), net: Math.round(now - activity.data), age: Math.round(now) };
  };

  // Of requests the browser still counts as in flight (`asked.of`: each one's address, how long ago it went out and
  // the browser's id for it), how long ago each ended, by the page's own record of what it loaded; null for one
  // that hasn't. Asked with a look the browser takes anyway (`readiness`, `activitySince`), never by a call of its
  // own. WebKit tells the browser when a request ends, except one answered "not modified": the page gets its kept
  // copy and nothing is said. A record answers for a request that began where the browser saw it go out
  // (`asked.fit`: at most so long before, so long after), and for that one only, for good: it carries the id of
  // the request it answered. The browser asks only about a request with no other to the same address near it; one
  // that two records could answer for is left alone all the same. A request taken for none is waited for as
  // before. A worker's requests aren't in the page's record: one of those answered so still counts until it is
  // too old.
  const endedOf = (asked) => {
    const done = early() ? early().done : [];
    const now = performance.now();
    const bare = (u) => String(u).split('#')[0];
    const [before, after] = asked.fit;
    return asked.of.map(([url, age, id]) => {
      const fits = done.filter((d) => {
        const off = now - d[1] - age;
        return (d[3] === undefined || d[3] === id) && bare(d[0]) === bare(url) && off > -after && off < before;
      });
      if (fits.length !== 1) return null;
      fits[0][3] = id;
      return Math.max(0, Math.round(now - fits[0][2]));
    });
  };

  // Whether a page that just loaded is ready (`page.open` / `navigate`): how long the DOM and the network have
  // been quiet, a busy marker still shown, and the first of the site's ready hooks (selectors) not there yet.
  const BUSY = '[aria-busy="true"], [role="progressbar"], [class*="skeleton" i], [class*="shimmer" i], ' +
    '[data-testid*="skeleton" i], [data-testid*="spinner" i], [class*="spinner" i], [class*="loading" i]';
  // A spinner by its commonest name, `class="loader"` (the whole word), counts only while it animates: the name is
  // also given to parts that stay (the halves of a chart, an image's wrapper), and those never move. It is told
  // apart from the other markers (`a spinner`): on a page that has its text it belongs to a part further down
  // that loads when scrolled to, and spins for good.
  const LOADER = '[class~="loader" i]';
  const animates = (el) => {
    try {
      return el.getAnimations({ subtree: true }).some((a) => a.playState === 'running') ||
        !!qsOf(el, 'animate, animateTransform, animateMotion');
    } catch (e) {
      return false;
    }
  };
  // Shadow roots count as the page: an app that renders into one (a chat) loads there, its busy markers and its
  // changes too. The busy markers are looked for first: that finds the shadow roots, which activity then watches.
  // A message log or feed still empty counts as busy too: an app shows its frame and message box before its data
  // (as with any busy marker, only while the page keeps changing: an empty conversation settles).
  const LISTS = '[role=log],[role=feed]';
  const FRAME_PARTS = 'footer, nav, header, aside, [role=contentinfo], [role=navigation], [role=banner], ' +
    '[role=complementary]';
  // A busy-looking element saying this much is content that came in, whatever its class says.
  const STALE_MARKER_CHARS = 200;
  const ICON = 48;
  const PLACEHOLDER = '[class*="skeleton" i], [class*="shimmer" i], [data-testid*="skeleton" i]';
  // A marker nobody can see says nothing is loading: a bar for the site's requests left in the page faded out, a
  // spinner kept see-through until it is needed (its own opacity or that of something around it, through shadow
  // roots), and what is clipped to a dot for screen readers alone (a select box's announcer is an empty
  // `role=log`: no message list). One being faded in or out counts (`fadesIn`). What a page says outright
  // (`aria-busy`) isn't a look.
  // Coming into view: an animation or a transition of its own that runs is changing how see-through it is. One
  // inside it that runs (a spinner turning in a wrapper nobody sees) says nothing of that.
  const fadesIn = (el) => {
    try {
      return el.getAnimations().some((a) => a.playState === 'running' && (a.transitionProperty === 'opacity' ||
        (a.effect && a.effect.getKeyframes().some((k) => 'opacity' in k)))) ||
        !!qsOf(el, ':scope > animate[attributeName="opacity"]');
    } catch (e) {
      return false;
    }
  };
  const unseen = (el) => {
    if (attrOf(el, 'aria-busy') === 'true') return false;
    const r = rectOf(el);
    if (r.width < 2 && r.height < 2) return true;
    for (let at = el; kindOf(at) === 1; at = parentOf(at) || (rootOf(at) && rootOf(at).host)) {
      if (Number(cs(at).opacity) === 0 && !fadesIn(at)) return true;
    }
    return false;
  };
  const readiness = ({ selectors, images, asked }) => {
    const markers = deepQuery(BUSY + ',' + LOADER + ',' + LISTS);
    const since = activitySince();
    let busy = null;
    let spinner = false;
    for (const el of markers) {
      if (!shown(el)) continue;
      if (unseen(el)) continue;
      if (matchesOf(el, LOADER) && !matchesOf(el, BUSY)) {
        spinner = spinner || ((innerTextOf(el) || '').trim().length < STALE_MARKER_CHARS && animates(el));
        continue;
      }
      // A class left on what already arrived isn't a placeholder: a table wrapper still named `datatable-loading`
      // around its rows, a tab link named `loading` that fetches its section when clicked.
      if (!matchesOf(el, LISTS) && attrOf(el, 'role') !== 'progressbar' && !attrOf(el, 'aria-busy')) {
        const said = (innerTextOf(el) || '').trim();
        if (said.length >= STALE_MARKER_CHARS) continue;
        // Nor is the grey dot of a logo that never came, which stands still and stays for good. (A spinner may be a
        // picture that moves by itself.)
        const r = rectOf(el);
        if (r.width <= ICON && r.height <= ICON && matchesOf(el, PLACEHOLDER) && !animates(el)) continue;
        if (said && matchesOf(el, 'a[href], button, [role=tab], [role=link], [role=button]')) continue;
      }
      if (matchesOf(el, LISTS)) {
        if (!busy && !(innerTextOf(el) || '').trim()) busy = 'an empty message list to fill';
        continue;
      }
      busy = attrOf(el, 'role') === 'progressbar' ? 'a progress bar' : attrOf(el, 'aria-busy') ? 'aria-busy' : 'a loading placeholder';
      break;
    }
    if (!busy && spinner) busy = 'a spinner';
    let missing = null;
    for (const sel of selectors || []) {
      let found = null;
      try {
        found = deepFirst(sel);
      } catch (e) {}
      if (!found || !shown(found)) {
        missing = sel;
        break;
      }
    }
    // How much the main content already says (inside its shadow roots too): a page that arrives with its text is
    // ready as it loads.
    // The same root `read` takes: on a list of sibling `<article>`s that is the list, not its first item (which
    // says too little to count, and cost every such page the quiet wait).
    const main = pickRoot();
    let content = main ? deepText(main).trim().length : 0;
    // Without a main element, the whole body minus its frame (footer, menus, header, sidebars): a site's footer
    // alone isn't the content arriving (a list its script fetches comes later).
    if (main === pageDoc.body && content) content -= frameText();
    // For a recording: images in view that haven't loaded (what a screenshot right now would miss).
    let pending = 0;
    if (images) {
      for (const img of Array.from(pageDoc.images).slice(0, 300)) {
        if (img.complete) continue;
        const r = rectOf(img);
        if (r.width > 1 && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth) pending++;
      }
    }
    // A document without scripts can't fill itself in later.
    return { dom: since.dom, net: since.net, busy, missing, content, scripts: pageDoc.scripts.length,
      images: pending, ended: asked ? endedOf(asked) : undefined };
  };

  // After the pointer travelled to an element (`mouse_at`): whether the page has seen it arrive at (x, y) yet
  // (moves travel in a queue of their own, which a script call doesn't wait for), and whether the element is still
  // shown there. One that shows only under the pointer (a message's buttons) goes when the way to it leaves what
  // showed it. `moved`: it is shown, but no longer where it was located: the page moved it while the pointer was on
  // its way (something came in above it). `away`: so far that the point is no longer on it, and a press there would land
  // on something else. `over`: what lies over it at the point now (`overAt`), and would take the press.
  let pointer = null;
  // What the last such look saw: what a press there goes to, for the click that may follow (`aim`).
  let saw = null;
  const stays = (r, left, top) => Math.abs(r.left - left) <= 2 && Math.abs(r.top - top) <= 2;
  // Drawn anew by the page: what says the same in the same place is it, looked for up from what is at its point now.
  const drawnAnew = (el, hit, left, top) => {
    const says = (n) => nameOf(n) || hintsOf(n);
    let n = hit;
    while (n && !(tagOf(n) === tagOf(el) && stays(rectOf(n), left, top) && says(n) === says(el))) n = upOf(n);
    return n;
  };
  const under = ({ ref, x, y, arm }) => {
    countIn(window);
    for (const f of deepQuery('iframe,frame')) {
      const d = frameDoc(f);
      if (d) countIn(realDoc(d).defaultView);
    }
    // Before the pointer sets off: where it was last seen is forgotten, so only its arrival counts.
    if (arm) pointer = null;
    // What the pointer went to: the element, or the label in its place.
    const at = placed && placed.ref === ref ? placed : null;
    let el = at ? at.el : els.get(ref) && els.get(ref).deref();
    const [ox, oy] = el ? frameOffset(el) : [0, 0];
    const [px, py] = [x - ox, y - oy];
    if (at && el && !connectedOf(el)) {
      el = drawnAnew(el, deepAt(realDoc(docOf(el)), px, py), at.left - ox, at.top - oy) || el;
    }
    const there = !!el && connectedOf(el) && rectsOf(el).length > 0;
    const seen = !!pointer && Math.abs(pointer[0] - x) < 1.5 && Math.abs(pointer[1] - y) < 1.5;
    let moved = false;
    let away = false;
    let over = null;
    saw = null;
    if (there && at) {
      const r = rectOf(el);
      moved = !stays(r, at.left - ox, at.top - oy);
      away = px < r.left || px > r.right || py < r.top || py > r.bottom;
      over = away ? null : overAt(el, px, py);
      const hit = over ? els.get(over.ref).deref() : deepAt(hitRoot(rootOf(el)), px, py);
      if (hit) saw = { ref, el, hit, px, py, left: r.left, top: r.top };
      if (over && over.free) over.free = [over.free[0] + ox, over.free[1] + oy];
    }
    return { seen, there, moved, away, over };
  };

  // The click about to come (`mouse_at`, once the rule for sends has had its say on what the look saw): that takes it, or
  // nothing does. A page moves on in the milliseconds between: what a scroll brought into view fills in just as the
  // pointer arrives, and pushes the target on. Watched at the windows, before the page's elements hear of it (a listener
  // the page has at its window, from before the helper came, does). Whether there is such a look to go by.
  let press = null;
  const aim = ({ ref }) => {
    const p = saw && saw.ref === ref ? { ...saw, acts: pressedOf(saw.hit), down: [], up: false, missed: false, off: false } : null;
    [press, saw] = [p, null];
    if (p) setTimeout(() => { if (press === p) press = null; }, 2000);
    return !!p;
  };
  const pressIn = (win) => {
    // What an event goes to, as the look would say (`deepAt`): the field, not the parts the browser made it of; and a
    // frame's element for what is in the frame, where the look saw that.
    const takes = (p, e) => {
      let n = e.composedPath()[0];
      for (let root = rootOf(n); kindOf(root) === 11; root = rootOf(root.host)) if (shadowOf(root.host) !== root) n = root.host;
      while (kindOf(n) === 1 && docOf(n) !== docOf(p.hit)) n = realDoc(docOf(n)).defaultView?.frameElement;
      return kindOf(n) === 1 ? n : null;
    };
    const control = (n) => declaresPress(n) || takesText(n);
    // Whether that is what the look saw: it, what acts as the same control, the element asked for drawn anew, or a part
    // of it that is no control of its own.
    const asked = (p, n) => {
      const acts = pressedOf(n);
      if (n === p.hit || acts === p.acts) return true;
      if (!connectedOf(p.el)) {
        const el = drawnAnew(p.el, n, p.left, p.top);
        if (el) Object.assign(p, { el, hit: n, acts });
        return !!el;
      }
      let up = control(acts) ? null : n;
      while (up && up !== p.el) up = upOf(up);
      return !!up;
    };
    for (const type of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) {
      win.addEventListener(type, (e) => {
        const p = press;
        if (!p || !e.isTrusted) return;
        const down = type.endsWith('down');
        // The next press is another's: a double click's second, or the person's.
        if (type === 'pointerdown' && p.down.length) { press = null; return; }
        if (down) p.down.push(e);
        if (type === 'pointerup') p.up = true;
        const n = takes(p, e);
        const right = !!n && asked(p, n);
        // What the button goes down on otherwise never hears of the press, up to and with the click.
        if (type === 'pointerdown') p.missed = !right;
        let stop = p.missed;
        if (!stop && !down && !right) {
          // It comes up elsewhere. What came over the element where it stands is the press's own doing (its menu), and
          // hears of it. Otherwise the page moved the element away, or took it out: a close button's window does that.
          const r = rectOf(p.el);
          const gone = p.px < r.left || p.px > r.right || p.py < r.top || p.py > r.bottom;
          // Another control that acts on that alone, as a menu's items do, doesn't hear of it. The page around does.
          if (type !== 'click') stop = gone && !!n && control(pressedOf(n));
          // The click would go to a box around both. Not of a field, which has had the focus since the button went down.
          else stop = p.off = gone && r.width > 0 && !takesText(p.acts);
        }
        if (!stop) return;
        e.preventDefault();
        e.stopImmediatePropagation();
      }, true);
    }
  };
  // What became of that click. `done`: the page has had it, or none is watched. `off`: the page moved the element from
  // under the button before it came up. `again`: it can be done again, since nothing came of it: the page never heard of
  // it, or it was for a link, which acts on a click only (unless the page's code took the button's going down for itself).
  const aimed = () => {
    const p = press;
    if (!p) return { done: true, off: false, again: false };
    return { done: p.up, off: p.off, again: p.missed || (p.off && leads(p.acts) && !p.down.some((e) => e.defaultPrevented)) };
  };

  // Keyboard sync: counts `keyup` and `input` the page has dispatched, so the sender can wait for each stroke to be
  // handled before sending the next (WebKit queues key events; a script round trip doesn't wait for them).
  const counts = { keyup: 0, input: 0, keydown: 0 };
  // The mark is on the window itself: when a frame goes to another page, its `defaultView` stays the same object here,
  // with a new window behind it that has none of the listeners.
  const COUNTED = Symbol('counted');
  const countIn = (win) => {
    if (win[COUNTED]) return;
    win[COUNTED] = true;
    win.addEventListener('keyup', () => counts.keyup++, true);
    win.addEventListener('keydown', () => counts.keydown++, true);
    win.addEventListener('input', () => counts.input++, true);
    // Where the pointer last was, in the top window's viewport (`under`).
    win.addEventListener('mousemove', (e) => {
      const [ox, oy] = e.target instanceof win.Element ? frameOffset(e.target) : [0, 0];
      pointer = [e.clientX + ox, e.clientY + oy];
    }, true);
    pressIn(win);
  };
  countIn(window);
  // Same-origin frames too: their key events don't reach the top window.
  // `who`: with what has the keys now, for the journal (keys that are typed without naming a field).
  const keyCounts = (asked) => {
    for (const f of deepQuery('iframe,frame')) {
      const d = frameDoc(f);
      if (d) countIn(realDoc(d).defaultView);
    }
    const at = asked && asked.who ? activeElement() : null;
    return { ...counts, desc: at && matchesOf(at, INTERACTIVE) ? descOf(at) : undefined };
  };

  // ── Markdown reading mode ──────────────────────────────────────────────────────────────────────────────────
  // The page's main content as Markdown: headings, paragraphs, lists, tables, code, quotes, links and image alt
  // text; navigation, page header / footer, sidebars, dialogs (cookie banners), forms and hidden parts are left out.

  const INLINE = new Set(['A', 'SPAN', 'STRONG', 'B', 'EM', 'I', 'CODE', 'KBD', 'SAMP', 'VAR', 'SMALL', 'SUB', 'SUP',
    'MARK', 'ABBR', 'CITE', 'Q', 'TIME', 'LABEL', 'S', 'DEL', 'INS', 'U', 'BR', 'IMG', 'WBR', 'DATA', 'BDI', 'BDO',
    'FONT', 'SLOT', 'MJX-CONTAINER']);
  const DROP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'SVG', 'CANVAS', 'IFRAME', 'BUTTON', 'INPUT',
    'SELECT', 'TEXTAREA', 'NAV', 'ASIDE', 'FOOTER', 'DIALOG', 'OBJECT', 'EMBED', 'VIDEO', 'AUDIO', 'MAP', 'FORM',
    'HEAD']);
  const DROP_ROLES = new Set(['navigation', 'banner', 'contentinfo', 'complementary', 'dialog', 'alertdialog',
    'search', 'menu', 'menubar', 'toolbar', 'tablist', 'tooltip', 'status']);
  const MAX_ELEMENTS = 60000;

  // Hidden until the window is scrolled to it: below the screen, with its place kept for it in the page. Not a line of a
  // form or a notice that shows when it applies, nor what floats over the page (a menu, a tip), nor a mark in a line that
  // shows under the pointer (a heading's `¶`).
  const NOTICES = 'form, [role=alert], [role=status], [role=tooltip], [aria-live], [aria-hidden=true]';
  const comesInto = (el) => {
    const r = rectOf(el);
    if (r.top < innerHeight || r.height < 1 || r.right <= 0 || r.left >= innerWidth || closestOf(el, NOTICES)) return false;
    let outer = el;
    for (let at = el; at && cs(at).visibility === 'hidden'; at = parentOf(at)) {
      if (/^(absolute|fixed)$/.test(cs(at).position)) return false;
      outer = at;
    }
    return cs(outer).display !== 'inline';
  };

  // `kept`: the elements that hold the page's own content whatever they are (`wraps`).
  const leftOut = (el, kept) => {
    const tag = tagOf(el).toUpperCase();
    const whole = kept.has(el);
    if (DROP.has(tag) && !(whole && tag === 'FORM')) return true;
    if (DROP_ROLES.has(attrOf(el, 'role'))) return true;
    if (el.hidden || (attrOf(el, 'aria-hidden') === 'true' && !whole)) return true;
    // The page header: not an article's or a section's own, and not the one in the main content that holds its title
    // (a paper's journal, date and authors stand there).
    if (tag === 'HEADER' && !closestOf(parentOf(el), 'article,section') &&
      !(qsOf(el, 'h1') && closestOf(el, 'main,[role=main]'))) return true;
    if (!rectsOf(el).length) {
      const d = cs(el).display;
      if (d !== 'contents') return true;
    } else {
      const st = cs(el);
      // A picture out of view is often hidden until it has loaded, and its words can be all a link says.
      if ((st.visibility === 'hidden' && tag !== 'IMG' && !comesInto(el)) || ((tag === 'DIV' || tag === 'SECTION') && st.position === 'fixed')) return true;
    }
    return false;
  };

  // An element left out for being a form or `aria-hidden` that may hold the page itself: some sites put a whole page
  // in one `<form>`, and a dialog's page behind it is `aria-hidden` while it is open (sometimes long after). Not what
  // is out of the window's sides (a closed menu), closed up or see-through.
  const wraps = (el) => {
    if (tagOf(el) !== 'FORM' && (attrOf(el, 'aria-hidden') !== 'true' || INLINE.has(tagOf(el).toUpperCase()))) return false;
    const r = rectOf(el);
    return visible(el, r) && r.right > 0 && r.left < innerWidth;
  };
  // The outermost of those in `root`.
  const wrappersIn = (root) => {
    const out = [];
    for (const el of qsaOf(root, 'form, [aria-hidden=true]')) {
      if (!(out.length && containsOf(out[out.length - 1], el)) && wraps(el)) out.push(el);
    }
    return out;
  };

  const squash = (t) => t.replace(/[ \t\r\n\f]+/g, ' ');
  const escapeCell = (t) => t.replace(/\|/g, '\\|');

  // ── Formulas ───────────────────────────────────────────────────────────────────────────────────────────────
  // A formula is read from its MathML and given as TeX: its structure as commands, its symbols as they stand there.
  // What a library draws has no words of its own (glyphs in odd order, a picture), so beside it stands MathML for
  // screen readers: that is read, but only next to a drawing that is on the page. The notes a formula can carry
  // (`annotation`, `alttext`) are never read: no one sees them, and they can say anything.

  const DRAWN_FORMULA = '.katex, mjx-container, .MathJax, .MathJax_CHTML, .MathJax_SVG, .mwe-math-element';
  const FUNCTIONS = new Set(('arccos arcsin arctan arg cos cosh cot coth csc deg det dim exp gcd hom inf ker lg lim ' +
    'liminf limsup ln log max min Pr sec sin sinh sup tan tanh').split(' '));
  // The signs that are an accent over a part, or a line under it, and their commands: over one symbol, over more.
  const OVER = { __proto__: null };
  for (const [signs, one, more] of [['^ˆ\u0302', 'hat', 'widehat'], ['~˜\u0303', 'tilde', 'widetilde'],
    ['¯ˉ‾―\u0304\u0305', 'bar', 'overline'], ['→\u20d7', 'vec', 'overrightarrow'], ['˙\u0307', 'dot', 'dot'],
    ['¨\u0308', 'ddot', 'ddot'], ['ˇ', 'check', 'check'], ['˘', 'breve', 'breve'], ['´', 'acute', 'acute'],
    ['`', 'grave', 'grave'], ['˚', 'mathring', 'mathring'], ['⏞', 'overbrace', 'overbrace']]) {
    for (const s of signs) OVER[s] = [one, more];
  }
  const UNDER = { __proto__: null, '⏟': 'underbrace', '_': 'underline', '‾': 'underline', '¯': 'underline', '\u0332': 'underline' };
  const FACES = {
    __proto__: null, bold: 'mathbf', 'bold-italic': 'boldsymbol', 'double-struck': 'mathbb', script: 'mathcal', 'bold-script': 'mathcal',
    fraktur: 'mathfrak', 'bold-fraktur': 'mathfrak', 'sans-serif': 'mathsf', 'bold-sans-serif': 'mathsf',
    'sans-serif-italic': 'mathsf', 'sans-serif-bold-italic': 'mathsf', monospace: 'mathtt',
  };
  // The alphabets whose letters are a face by themselves (bold 𝐱, script 𝒩), by where each begins.
  const LETTERS = [[0x1D400, 'bold'], [0x1D434, ''], [0x1D468, 'bold-italic'], [0x1D49C, 'script'], [0x1D504, 'fraktur'],
    [0x1D538, 'double-struck'], [0x1D56C, 'fraktur'], [0x1D5A0, 'sans-serif'], [0x1D670, 'monospace'], [0x1D6A4, ''],
    [0x1D6A8, 'bold'], [0x1D6E2, ''], [0x1D71C, 'bold-italic'], [0x1D756, 'sans-serif'], [0x1D7CE, 'bold'],
    [0x1D7D8, 'double-struck'], [0x1D7E2, 'sans-serif'], [0x1D7F6, 'monospace']];
  // The signs TeX keeps for itself: in a formula, and in its words. (Any other gets a backslash.)
  const SIGNS = { '\\': '\\backslash ', '^': '\\text{\\textasciicircum}', '~': '\\sim ' };
  const WORD_SIGNS = { '\\': '\\textbackslash ', '^': '\\textasciicircum ', '~': '\\textasciitilde ' };
  const LARGE = /^(?:[∑∏∐∫-∳⋀-⋃⨀-⨌]|\\(?:lim|max|min|sup|inf|limsup|liminf|det|gcd|Pr|arg)|\\mathrm\{[^{}]*\})$/u;
  const MOST_PARTS = 20000; // of one formula
  const DEEPEST_PART = 200;

  // `inCell`: for a table's cell, where a bar would end it.
  const texOf = (math, inCell) => {
    let left = MOST_PARTS;
    let depth = 0;
    const plain = (t) => t.replace(/[\u2061-\u2064\u200b-\u200d\ufeff]/g, '').replace(/\s+/g, ' ');
    const escaped = (t) => t.replace(/[\\{}$&#%_^~]/g, (c) => SIGNS[c] || '\\' + c);
    const inWords = (t) => t.replace(/[\\{}$&#%_^~]/g, (c) => WORD_SIGNS[c] || '\\' + c);
    // A command's name and a letter after it stay apart.
    const join = (parts) =>
      parts.reduce((a, b) => a + (/\\[A-Za-z]+$/.test(a) && /^[A-Za-z]/.test(b) ? ' ' : '') + b, '');
    const one = (t) => /^(?:[^\\{}^_\s]|\\[A-Za-z]+|\\[^A-Za-z])$/u.test(t);
    const group = (t) => (one(t) ? t : `{${t}}`);
    // What a script is put on needs no braces when it is a symbol, a number, a command with what it takes, something
    // in brackets, or a symbol that has the other script already.
    const base = (t, script) => (one(t) ||
      /^(?:[\d.,]+|\\[A-Za-z]+\{(?:[^{}]|\{[^{}]*\})*\}|\([^()]*\)|\[[^[\]]*\])$/.test(t) ||
      (/^[^\\{}^_\s][_^](?:[^\\{}^_\s]|\{[^{}]*\})$/u.test(t) && t[1] !== script) ? t : `{${t}}`);
    const faced = (t, face) => (FACES[face] && t ? `\\${FACES[face]}{${t}}` : t);
    const unfaced = (t) => {
      let face = '';
      const letters = Array.from(t, (c) => {
        const at = c.codePointAt(0);
        if (at < 0x1D400 || at > 0x1D7FF) return c;
        face = LETTERS.filter(([from]) => at >= from).pop()[1];
        return c.normalize('NFKC');
      });
      return [letters.join(''), face];
    };
    const laid = rectsOf(math).length > 0;
    // Its parts, without the notes, and without what CSS hides (nowhere else is that read either).
    const kids = (el) => Array.from(childrenOf(el)).filter((c) => !/^annotation(-xml)?$/.test(tagOf(c)) &&
      !(laid && !rectsOf(c).length && cs(c).display === 'none'));
    const wordsOf = (el) => plain(textOf(el)).trim();
    const all = (el) => join(kids(el).map(write));
    const letters = (el) => {
      const [t, own] = unfaced(wordsOf(el));
      const face = attrOf(el, 'mathvariant') || own;
      if (!/^\p{L}{2,}/u.test(t)) return faced(escaped(t), face);
      if (FUNCTIONS.has(t)) return '\\' + t;
      return FACES[face] ? faced(inWords(t), face) : `\\mathrm{${inWords(t)}}`;
    };
    const sign = (el) => {
      const t = wordsOf(el);
      if (/^\p{L}{2,}/u.test(t)) return letters(el);
      return escaped(t).replace(/−/g, '-').replace(/′/g, '\\prime').replace(/″/g, '\\prime\\prime')
        .replace(/‴/g, '\\prime\\prime\\prime').replace(/[|∣]/g, inCell ? '\\vert ' : '|');
    };
    const scripts = (of, sub, sup) => {
      const primes = /^(?:\\prime ?|')+$/.test(sup) ? "'".repeat(sup.match(/prime|'/g).length) : '';
      return base(of, sub && !sup ? '_' : '^') + (sub ? '_' + group(sub) : '') + (primes || (sup ? '^' + group(sup) : ''));
    };
    // What stands under and over a part: a sum's limits, a brace's words, or anything else.
    const limits = (of, under, over) => {
      if (LARGE.test(of)) return scripts(of, under, over);
      let t = of;
      if (under) t = /^\\underbrace/.test(t) ? `${t}_${group(under)}` : `\\underset{${under}}{${t}}`;
      if (over) t = /^\\overbrace/.test(t) ? `${t}^${group(over)}` : `\\overset{${over}}{${t}}`;
      return t;
    };
    const table = (el, cases) => {
      const rows = [];
      for (const r of kids(el)) {
        if (!/^(mtr|mlabeledtr)$/.test(tagOf(r))) continue;
        const cells = kids(r);
        const number = tagOf(r) === 'mlabeledtr' && cells.length > 1 ? inWords(wordsOf(cells.shift())) : '';
        const line = cells.map((c) => all(c).trim()).join(' & ').replace(/(?: &)+ *$/, '');
        if (line) rows.push(line + (number ? ` \\quad\\text{${number}}` : ''));
      }
      // One line is no table: a library's way to set an equation.
      if (rows.length < 2 && !cases) return (rows[0] || '').replace(/ & ?/g, ' ');
      const kind = cases ? 'cases' : /^right/.test(attrOf(el, 'columnalign') || '') ? 'aligned' : 'matrix';
      return `\\begin{${kind}} ${rows.join(' \\\\ ')} \\end{${kind}}`;
    };
    // The table an element is, itself or in a wrapper of its own.
    const tableIn = (el) => {
      if (tagOf(el) === 'mtable') return el;
      const own = /^(mrow|mstyle|mpadded)$/.test(tagOf(el)) ? kids(el) : [];
      return own.length === 1 && tagOf(own[0]) === 'mtable' ? own[0] : null;
    };
    const row = (el) => {
      const items = kids(el);
      const out = [];
      for (let i = 0; i < items.length; i++) {
        // A brace that opens before a table and doesn't close: cases.
        const set = items[i + 1] && tagOf(items[i]) === 'mo' && wordsOf(items[i]) === '{' && tableIn(items[i + 1]);
        if (set && !items.slice(i + 2).some((o) => wordsOf(o) === '}')) {
          out.push(table(set, true));
          i++;
        } else {
          out.push(write(items[i]));
        }
      }
      return join(out);
    };
    // Scripts in pairs, a lower and an upper one, before a symbol or after it.
    const multiscripts = (el) => {
      const items = kids(el);
      const cut = items.findIndex((c) => tagOf(c) === 'mprescripts');
      const put = (of, some) => {
        const at = (odd) => join(some.filter((_, i) => i % 2 === odd).map((c) => write(c).trim()));
        return at(0) || at(1) ? scripts(of, at(0), at(1)) : of;
      };
      const before = cut < 0 ? [] : items.slice(cut + 1);
      return put('', before) + put(items.length ? write(items[0]).trim() : '', items.slice(1, cut < 0 ? items.length : cut));
    };
    const parts = (el) => {
      const part = (i) => { const k = kids(el)[i]; return k ? write(k).trim() : ''; };
      switch (tagOf(el).toLowerCase()) {
        case 'mi': return letters(el);
        case 'mn': {
          const [t, own] = unfaced(wordsOf(el));
          return faced(escaped(t), attrOf(el, 'mathvariant') || own);
        }
        case 'mo': return childrenOf(el).length ? all(el) : sign(el);
        case 'mtext': case 'ms': {
          const t = plain(textOf(el));
          if (!t.trim()) return t ? ' ' : '';
          return one(t) ? escaped(t) : `\\text{${inWords(t)}}`;
        }
        case 'mspace': return /^(?:0?\.9|[1-9])[\d.]*em$/.test(attrOf(el, 'width') || '') ? '\\quad ' : '';
        case 'mphantom': case 'maligngroup': case 'malignmark': case 'mglyph': case 'none': case 'mprescripts': return '';
        case 'semantics': case 'maction': return part(0);
        case 'mfrac':
          return parseFloat(attrOf(el, 'linethickness') || '1') === 0
            ? `{${part(0)} \\atop ${part(1)}}` : `\\frac{${part(0)}}{${part(1)}}`;
        case 'msqrt': return `\\sqrt{${row(el).trim()}}`;
        case 'mroot': return `\\sqrt[${part(1)}]{${part(0)}}`;
        case 'msup': return scripts(part(0), '', part(1));
        case 'msub': return scripts(part(0), part(1), '');
        case 'msubsup': return scripts(part(0), part(1), part(2));
        case 'mover': {
          const mark = kids(el)[1] && OVER[wordsOf(kids(el)[1])];
          return mark ? `\\${mark[one(part(0)) ? 0 : 1]}{${part(0)}}` : limits(part(0), '', part(1));
        }
        case 'munder': {
          const mark = kids(el)[1] && UNDER[wordsOf(kids(el)[1])];
          return mark ? `\\${mark}{${part(0)}}` : limits(part(0), part(1), '');
        }
        case 'munderover': return limits(part(0), part(1), part(2));
        case 'mmultiscripts': return multiscripts(el);
        case 'mtable': return table(el);
        case 'mfenced': {
          const between = (attrOf(el, 'separators') ?? ',').replace(/\s/g, '');
          const inside = kids(el).map((c, i) => (i && between ? between[Math.min(i, between.length) - 1] : '') + write(c));
          return escaped(attrOf(el, 'open') ?? '(') + inside.join('') + escaped(attrOf(el, 'close') ?? ')');
        }
        case 'menclose': {
          const how = attrOf(el, 'notation') || '';
          return /strike/.test(how) ? `\\cancel{${row(el)}}` : /box/.test(how) ? `\\boxed{${row(el)}}` : row(el);
        }
        case 'merror': return `\\text{${inWords(wordsOf(el))}}`;
        default: return row(el);
      }
    };
    const write = (el) => {
      if (left-- <= 0 || depth >= DEEPEST_PART) return '';
      depth++;
      const t = parts(el);
      depth--;
      return t;
    };
    return write(math).replace(/ {2,}/g, ' ').trim();
  };

  // The MathML to read when an element is a formula: a `math` itself, or the copy a library keeps next to its drawing
  // (read when the drawing is on the page, also where the copy isn't laid out). An inline element of another kind
  // that holds a formula and nothing else is that formula (a site's own `<d-math>`), so its sentence stays whole.
  const formulaOf = (el) => {
    if (tagOf(el) === 'math') return el;
    if (matchesOf(el, DRAWN_FORMULA)) {
      const math = qsOf(el, 'math');
      const drawn = math && Array.from(childrenOf(el)).some((c) => !containsOf(c, math) && rectsOf(c).length > 0);
      return drawn ? math : null;
    }
    const [only, more] = childrenOf(el);
    return only && !more && !INLINE.has(tagOf(el).toUpperCase()) &&
      (tagOf(only) === 'math' || matchesOf(only, DRAWN_FORMULA)) && /^inline/.test(cs(el).display) &&
      textOf(el).trim() === textOf(only).trim() ? formulaOf(only) : null;
  };

  // How much of the body's text its frame says (footer, menus, header, sidebars).
  const frameText = () => {
    let n = 0;
    for (const r of pageDoc.body.querySelectorAll(FRAME_PARTS)) {
      if (parentOf(r) && closestOf(parentOf(r), FRAME_PARTS)) continue;
      n += (innerTextOf(r) || '').trim().length;
    }
    return n;
  };

  // The content to read. `<main>` when the page has one. Else, among `<article>`s: the one that holds most of what
  // the articles say (an article page, its teaser cards aside); when none does (a list: every item an `<article>`, as
  // product grids, blog indexes and search results are), what holds them all. Else the body.
  const pickRoot = () => {
    const main = pageDoc.querySelector('main, [role=main]');
    if (main) return main;
    const tops = Array.from(pageDoc.querySelectorAll('article')).filter((a) => !closestOf(parentOf(a), 'article'));
    let best = null;
    let all = 0;
    for (const a of tops) {
      const n = (innerTextOf(a) || '').length;
      all += n;
      if (!best || n > (innerTextOf(best) || '').length) best = a;
    }
    if (best && tops.length > 1 && (innerTextOf(best) || '').length * 2 < all) {
      let holder = parentOf(best);
      while (holder && !tops.every((a) => containsOf(holder, a))) holder = parentOf(holder);
      best = holder;
    }
    // Without the page's heading, articles that say a small part of the page are cards on it (news on a front page,
    // notes in a footer), not what it is about.
    if (best && pageDoc.body && !qsOf(best, 'h1')) {
      const said = (innerTextOf(best) || '').trim().length;
      if (said * 3 < (innerTextOf(pageDoc.body) || '').trim().length - frameText()) best = null;
    }
    // A document still being replaced may have no body yet.
    return best || pageDoc.body || pageDoc.documentElement;
  };

  // Where a heading isn't the page's.
  const BESIDE = 'nav, aside, footer, dialog, [role=navigation], [role=complementary], [role=contentinfo], [role=dialog], ' +
    '[role=alertdialog]';

  // `absolute`: every link as its full address (the built-in assistant tells the user where a link goes), not a path
  // on the page's own site as `view` gives it. `xml`: an XML file, to read in place of the page that shows it (`xmlFile`);
  // `shown`: the page as it is, whatever it shows.
  const markdown = (given) => {
    // Called with nothing, `{}` or `null` (a helper's empty argument).
    const opts = given || {};
    if (opts.xml !== undefined) {
      const text = xmlLines(new DOMParser().parseFromString(opts.xml, 'text/xml').documentElement);
      return { text, none: !text, all: text.length };
    }
    if (!opts.shown && xmlFile()) return xmlFile();
    let budget = MAX_ELEMENTS;
    let kept = new Set();
    const dropped = (el) => leftOut(el, kept);
    // In a table's cell or a heading a formula stays in its line.
    let oneLine = false;

    const formula = (math, inLine = oneLine) => {
      const tex = texOf(math, inLine);
      if (!tex) return '';
      // Words set as a formula are words.
      if (/^\\text\{[^{}]*\}$/.test(tex)) {
        return Object.entries(WORD_SIGNS).reduce((t, [sign, name]) => t.replaceAll(name, () => sign), tex.slice(6, -1))
          .replace(/\\([{}$&#%_])/g, '$1');
      }
      return attrOf(math, 'display') === 'block' && !inLine ? `\n$$${tex}$$\n` : `$${tex}$`;
    };
    const inOneLine = (el) => {
      const was = oneLine;
      oneLine = true;
      const t = inline(el);
      oneLine = was;
      return t;
    };

    const inline = (node) => {
      if (kindOf(node) === 3) return squash(node.data);
      if (kindOf(node) !== 1 || budget-- <= 0) return '';
      const el = node;
      if (dropped(el)) return '';
      const math = formulaOf(el);
      if (math) return formula(math);
      const tag = tagOf(el).toUpperCase();
      const inner = () => Array.from(rendered(el), inline).join('');
      switch (tag) {
        case 'BR': return '\n';
        case 'IMG': {
          const alt = clean(attrOf(el, 'alt'));
          return alt && !el.src.startsWith('data:') ? `![${alt}](${el.src})` : '';
        }
        case 'A': {
          // A picture that only repeats a link beside it (a card's thumbnail and its title go to the same page): once.
          if (!textOf(el).trim() && qsOf(el, 'img')) {
            const item = closestOf(el, ITEM);
            const twin = item && Array.from(qsaOf(item, 'a[href]'))
              .some((o) => o !== el && o.href === el.href && textOf(o).trim());
            if (twin) return '';
          }
          let text = inner().replace(/\s+/g, ' ').trim();
          // A title the site cut short ("A Year in Provence ...") whose whole form is the link's title: the whole one,
          // so finding it takes no trip to the linked page.
          const cut = /\s*(\.\.\.|…)$/.exec(text);
          const whole = cut && clean(attrOf(el, 'title'));
          if (whole && whole.length > text.length - cut[0].length
              && whole.toLowerCase().startsWith(text.slice(0, cut.index).toLowerCase())) text = whole;
          const href = attrOf(el, 'href') || '';
          if (!text) return '';
          if (!href || href.startsWith('#') || href.startsWith('javascript:')) return text;
          // As `view` gives it: a path on the page's own site (the page's address says which), else the full URL.
          return `[${text}](${(opts.absolute ? '' : linkUrl(el)) || el.href})`;
        }
        case 'STRONG': case 'B': { const t = inner().trim(); return t ? `**${t}**` : ''; }
        case 'EM': case 'I': { const t = inner().trim(); return t ? `*${t}*` : ''; }
        case 'CODE': case 'KBD': case 'SAMP': { const t = textOf(el); return t ? '`' + t + '`' : ''; }
        // A block element inside inline content (a <div> in a table cell): keep its words apart.
        default: return INLINE.has(tag) ? inner() : ' ' + inner() + ' ';
      }
    };

    // Block conversion: returns a list of Markdown blocks.
    const blocks = (el, depth = 0) => {
      if (budget-- <= 0 || dropped(el)) return [];
      const tag = tagOf(el).toUpperCase();
      const text = (t = inline(el)) => t.replace(/[ \t]+/g, ' ').replace(/ *\n */g, '\n').trim();
      if (/^H[1-6]$/.test(tag)) {
        const t = text(inOneLine(el)).replace(/\n+/g, ' ');
        return t ? ['#'.repeat(+tag[1]) + ' ' + t] : [];
      }
      switch (tag) {
        case 'P': case 'FIGCAPTION': case 'SUMMARY': case 'DT': case 'ADDRESS': {
          const t = text();
          return t ? [tag === 'DT' ? `**${t}**` : t] : [];
        }
        case 'DD': { const t = text(); return t ? [': ' + t] : []; }
        case 'HR': return ['---'];
        case 'PRE': {
          const t = textOf(el).replace(/\n+$/, '');
          return t.trim() ? ['```\n' + t + '\n```'] : [];
        }
        case 'BLOCKQUOTE': {
          const inner = container(el, depth).join('\n\n');
          return inner ? [inner.split('\n').map((l) => '> ' + l).join('\n')] : [];
        }
        case 'UL': case 'OL': {
          const items = [];
          let n = 1;
          for (const li of childrenOf(el)) {
            if (tagOf(li) !== 'LI' || dropped(li)) continue;
            const marker = tag === 'OL' ? `${n++}.` : '-';
            const parts = container(li, depth + 1);
            // (One with nothing to read, a picture or buttons alone, is no line; the others keep their numbers.)
            if (!parts.length) continue;
            const [first = '', ...rest] = parts;
            const pad = '  '.repeat(depth);
            items.push(pad + marker + ' ' + first.replace(/\n/g, '\n' + pad + '  ') +
              rest.map((r) => '\n' + r).join(''));
          }
          return items.length ? [items.join('\n')] : [];
        }
        case 'TABLE': {
          const equations = equationsOf(el);
          if (equations) return equations;
          // Layout tables (old-style page structure, e.g. Hacker News) convert as plain containers.
          const role = attrOf(el, 'role');
          const layout = role === 'presentation' || role === 'none' || qsOf(el, 'table') ||
            Array.from(el.rows || []).every((r) => r.cells.length <= 1);
          if (layout) {
            const out = [];
            for (const row of el.rows || []) for (const cell of row.cells) out.push(...container(cell, depth));
            return out;
          }
          const rows = [];
          for (const tr of qsaOf(el, 'tr')) {
            if (closestOf(tr, 'table') !== el) continue;
            const cells = Array.from(childrenOf(tr))
              .filter((c) => tagOf(c) === 'TD' || tagOf(c) === 'TH')
              .map((c) => escapeCell(inOneLine(c).replace(/\s+/g, ' ').trim()));
            if (cells.some((c) => c)) rows.push(cells);
          }
          if (!rows.length) return [];
          const width = Math.max(...rows.map((r) => r.length));
          const line = (r) => '| ' + Array.from({ length: width }, (_, i) => r[i] || '').join(' | ') + ' |';
          const sep = '|' + ' --- |'.repeat(width);
          return [[line(rows[0]), sep, ...rows.slice(1).map(line)].join('\n')];
        }
        case 'IMG': { const t = inline(el); return t ? [t] : []; }
        default: return container(el, depth);
      }
    };

    // A table that only sets equations on their lines (each row: one equation in one or more cells, empty cells to
    // center it, its number): the equations, a line each. Null for any other table.
    const equationsOf = (el) => {
      if (!qsOf(el, 'math') || qsOf(el, 'th, table')) return null;
      const lines = [];
      let set = /(^| )ltx_eqn_table( |$)/.test(attrOf(el, 'class') || '');
      for (const row of qsaOf(el, 'tr')) {
        const maths = [];
        let words = '';
        for (const cell of childrenOf(row)) {
          const own = Array.from(qsaOf(cell, 'math'));
          if (own.some((m) => attrOf(m, 'display') === 'block')) set = true;
          maths.push(...own);
          if (!own.length) words += ' ' + inline(cell);
          else if (own.length > 1 || inOneLine(cell).trim() !== formula(own[0], true)) return null;
        }
        words = words.replace(/\s+/g, ' ').trim();
        const tex = maths.map((m) => texOf(m)).filter((t) => t).join(' ');
        if (tex && !/^(\(?[\w.*′-]+\)?)?$/.test(words)) return null;
        if (tex) lines.push(`$$${tex}$$${words ? ' ' + words : ''}`);
        else if (words) lines.push(words);
      }
      return set && lines.length ? lines : null;
    };

    // Mixed content: inline runs become paragraphs, block children convert on their own.
    const container = (el, depth) => {
      const out = [];
      let run = '';
      const flush = () => {
        const t = run.replace(/[ \t]+/g, ' ').replace(/ *\n */g, '\n').trim();
        if (t) out.push(t);
        run = '';
      };
      for (const child of rendered(el)) {
        const math = kindOf(child) === 1 ? formulaOf(child) : null;
        if (math && attrOf(math, 'display') === 'block') {
          flush();
          if (!dropped(child)) out.push(formula(math).trim());
        } else if (!math && kindOf(child) === 1 && !INLINE.has(tagOf(child).toUpperCase())) {
          flush();
          out.push(...blocks(child, depth));
        } else {
          run += inline(child);
        }
      }
      flush();
      return out.filter((b) => b);
    };

    const root = pickRoot();
    const title = clean(pageDoc.title);
    const convert = (keep) => {
      kept = keep;
      budget = MAX_ELEMENTS;
      return blocks(root).join('\n\n');
    };
    // How much a reading says: its links' addresses aside.
    const says = (md) => md.replace(/\]\([^)]*\)/g, ']').length;
    let keep = new Set(wraps(root) ? [root] : []);
    let body = convert(keep);
    // A form or an `aria-hidden` element is left out for what it says of itself. When more than half of what there is
    // to read is in those, they hold the page: they are read too, and what is left out inside them is looked at the
    // same way.
    let tried = keep;
    let from = [root];
    for (let level = 0; level < 4; level++) {
      from = from.flatMap(wrappersIn);
      if (from.reduce((n, el) => n + textOf(el).length, 0) <= says(body)) break;
      tried = new Set([...tried, ...from]);
      const more = convert(tried);
      if (says(more) <= 2 * says(body)) continue;
      body = more;
      keep = tried;
    }
    kept = keep;
    // The dialog a site holds its page behind: it isn't part of the content, so it is named.
    const modal = openDialogs().find((d) => attrOf(d, 'aria-modal') === 'true' || matchesOf(d, ':modal'));
    const labelled = modal && (attrOf(modal, 'aria-labelledby') || '').split(/\s+/).map((id) => id && pageDoc.getElementById(id));
    const dialog = modal && (clean(attrOf(modal, 'aria-label')) || clean((labelled || []).map((l) => (l ? textOf(l) : '')).join(' ')) ||
      clean(textOf(qsOf(modal, 'h1, h2, h3, h4, [role=heading]') || {})) || clean(innerTextOf(modal))) || undefined;
    const all = deepText().trim();
    // Nothing is left to read of a page that shows words: those, as they stand.
    if (!/[\p{L}\p{N}]/u.test(body)) {
      return { text: [title && `# ${title}`, all].filter((t) => t).join('\n\n'), whole: !!all, none: !all, dialog, all: all.length };
    }
    // Lead with the page title, unless the content starts with a heading or says the title a few lines further (below
    // a paper's journal and date).
    const top = body.split('\n\n', 8);
    const titled = top[0].startsWith('# ') || top.some((b) => b.startsWith('# ') && title.includes(b.slice(2)));
    // Or with the title and the heading over the content ("Thank you", while the title is still the shop's). (One that
    // links to the front page is the site's name.)
    const logo = (h) => (closestOf(h, 'a[href]') || qsOf(h, 'a[href]') || {}).pathname === '/';
    const over = () => {
      const h = Array.from(pageDoc.querySelectorAll('h1, [role=heading][aria-level="1"]'))
        .filter((el) => el.compareDocumentPosition(root) & Node.DOCUMENT_POSITION_FOLLOWING &&
          shown(el) && !closestOf(el, BESIDE) && !logo(el)).pop();
      return h && !title.includes(clean(textOf(h))) ? inOneLine(h).replace(/\s+/g, ' ').trim() : '';
    };
    const lead = titled ? [] : [title, over()].filter((l) => l).map((l) => `# ${l}`);
    const text = [...lead, body].join('\n\n');
    // Most of what the page shows isn't here (it stands in a form, or in a notice over it): how much there is, its
    // menus aside.
    const more = () => {
      const menus = '[aria-hidden=true], ' + FRAME_PARTS;
      let n = all.length;
      for (const el of qsaOf(pageDoc.body, menus)) {
        if (!closestOf(parentOf(el), menus)) n -= (innerTextOf(el) || '').trim().length;
      }
      return n - says(body) > 500 && n > 3 * says(body) ? n : undefined;
    };
    const shows = all.length > 3 * says(body) ? more() : undefined;
    return { text: text.replace(/\n{3,}/g, '\n\n'), dialog, shows, all: all.length };
  };

  // An XML file (a sitemap, a feed) is no page: WebKit shows it in a document made for it, a line for each tag, the closing
  // ones too, under words of its own; or, with a page's elements in it (a feed's articles), as its values in one line. The
  // browser reads the file itself, in the encoding given here, and comes back with it (`markdown`'s `xml`). Nothing of
  // one that is still coming.
  const xmlFile = () => {
    const root = pageDoc.documentElement;
    if (!/xml/.test(pageDoc.contentType || '') || !root) return null;
    if (/\/(xhtml|svg)$/.test(root.namespaceURI) && !pageDoc.getElementById('xml-viewer-style')) return null;
    return pageDoc.readyState === 'loading' ? { text: '', none: true } : { text: '', file: pageDoc.characterSet };
  };
  // The file in lines, one for each thing in it: its values stand on its line, what is in it below. Entries of one kind are
  // named once, by the line above them: `urlset, 40 × url`, then `- loc https://… · lastmod 2026-01-02`.
  const XML_DEEP = 40;
  const xmlLines = (file) => {
    // The words of a text with elements in it, those of two paragraphs apart.
    const PARTS = /^(p|br|div|li|[uod]l|d[dt]|h[1-6]|t[rdh]|table|blockquote|section|article)$/i;
    const inWords = (el) => Array.from(el.childNodes).map((n) => {
      if (kindOf(n) === 3 || kindOf(n) === 4) return n.data;
      if (kindOf(n) !== 1 || /^(script|style)$/i.test(localOf(n))) return '';
      return PARTS.test(localOf(n)) ? ` ${inWords(n)} ` : inWords(n);
    }).join('');
    // (HTML written into a value, as feeds have it, is its words.)
    const flat = (s) => oneLine(/<[a-z!/][^>]*>/i.test(s) ? inWords(new DOMParser().parseFromString(s, 'text/html').body) : s);
    const own = (el) => Array.from(el.childNodes).filter((n) => kindOf(n) === 3 || kindOf(n) === 4).map((n) => n.data).join('');
    // A value: it has no elements in it, or they are the words of a text (a feed's XHTML).
    const isValue = (el) => {
      const [first] = childrenOf(el);
      return !first || first.namespaceURI === 'http://www.w3.org/1999/xhtml' || !!own(el).trim();
    };
    const said = (el) => Array.from(el.attributes).filter((a) => !/^(xmlns|xsi)(:|$)/.test(a.name)).map((a) => `${a.name}=${flat(a.value)}`);
    const lines = [];
    const say = (el, depth, named) => {
      const values = [];
      const within = [];
      for (const c of childrenOf(el)) (depth < XML_DEEP && !isValue(c) ? within : values).push(c);
      const alike = within.length > 1 && within.every((c) => c.nodeName === within[0].nodeName);
      const head = [...(named ? [el.nodeName] : []), ...said(el)].join(' ');
      const says = values.map((c) => [c.nodeName, ...said(c), flat(inWords(c))].filter((w) => w).join(' ')).join(' · ');
      const line = [head, says].filter((w) => w).join(': ') + (alike ? `, ${within.length} × ${within[0].nodeName}` : '');
      lines.push(depth ? `${'  '.repeat(depth - 1)}- ${line}` : line);
      for (const c of within) say(c, depth + 1, !alike);
    };
    if (isValue(file)) return [file.nodeName, ...said(file), flat(inWords(file))].join(' ').trim();
    say(file, 0, true);
    return lines.join('\n');
  };

  // The page's text as it stands (`shown`: an XML file's too).
  const read = (given) => (!(given && given.shown) && xmlFile()) || { text: pageDoc.body ? deepText() : '' };

  // Every link and button the page shows, wherever it is (its header, its menus, its footer, a form, the content),
  // with where it goes when that can be known without running anything: a link's address, the form a button sends,
  // or an address a control names for its script (`data-href`, `location = '…'`, `window.open('…')`). For the
  // built-in assistant, whose page reading is the main content only. `query`: only those whose words or
  // address hold it.
  const LINK_REGIONS = [
    ['nav, [role=navigation], [role=menu], [role=menubar]', 'menu'],
    ['header, [role=banner]', 'header'],
    ['footer, [role=contentinfo]', 'footer'],
    ['aside, [role=complementary]', 'sidebar'],
    ['dialog, [role=dialog], [role=alertdialog]', 'dialog'],
    ['main, [role=main]', 'content'],
  ];
  const SCRIPTED = /(?:location(?:\.href)?\s*=|location\.(?:assign|replace)\(|window\.open\()\s*['"]([^'"]+)['"]/;
  const links = (given) => {
    const opts = given || {};
    const query = String(opts.query || '').toLowerCase().trim();
    const max = opts.max || 300;
    const abs = (v) => {
      try {
        return new URL(v, location.href).href;
      } catch (_) {
        return undefined;
      }
    };
    // The nearest region it sits in: a menu in the page's header is a menu.
    const regionOf = (el) => {
      for (let up = parentOf(el); up; up = parentOf(up)) {
        for (const [sel, region] of LINK_REGIONS) {
          // An article's or a section's own header or footer is part of the content.
          if (matchesOf(up, sel) && !(/^(HEADER|FOOTER)$/.test(tagOf(up)) && closestOf(parentOf(up), 'article, section'))) return region;
        }
      }
      return 'page';
    };
    const named = (el) =>
      clean(attrOf(el, 'aria-label')) || clean(innerTextOf(el) || textOf(el)) || clean(attrOf(el, 'title')) ||
      clean(qsOf(el, 'img[alt]')?.getAttribute('alt')) || clean(el.value) || '';
    const scripted = (el) => {
      for (const a of ['data-href', 'data-url', 'data-link']) {
        const v = attrOf(el, a);
        if (v && !v.startsWith('#')) return abs(v);
      }
      const m = SCRIPTED.exec(attrOf(el, 'onclick') || '');
      return m ? abs(m[1]) : undefined;
    };
    const items = [];
    const seen = new Set();
    let total = 0;
    // What stands behind an open dialog is `aria-hidden` and still the page's.
    const behind = openDialog();
    const away = (el) => {
      if (closestOf(el, '[hidden]')) return true;
      for (let at = closestOf(el, '[aria-hidden=true]'); at; at = parentOf(at) && closestOf(parentOf(at), '[aria-hidden=true]')) {
        if (!(behind && wraps(at))) return true;
      }
      return false;
    };
    const all = pageDoc.querySelectorAll(
      'a[href], area[href], a[onclick], button, [role=button], [role=link], [role=menuitem], [role=tab], input[type=submit], input[type=button], input[type=image]'
    );
    for (const el of all) {
      if (!rectsOf(el).length || away(el)) continue;
      const text = named(el);
      const link = matchesOf(el, 'a[href], area[href]');
      const raw = link ? (attrOf(el, 'href') || '').trim() : '';
      const item = { text, where: regionOf(el), kind: link || matchesOf(el, '[role=link]') ? 'link' : 'button' };
      if (link && raw && raw !== '#' && !/^javascript:/i.test(raw)) {
        item.url = el.href;
        item.via = 'link';
        if (el.target === '_blank') item.tab = 'new';
      } else if (!link && el.form && (el.type === 'submit' || el.type === 'image') && !matchesOf(el, '[role]')) {
        // A button's own `formaction` if it has one (without it `formAction` is the page's own address), else its form's.
        item.url = hasAttrOf(el, 'formaction') ? el.formAction : FORM_ACTION.call(el.form);
        item.via = 'form';
        item.method = ((hasAttrOf(el, 'formmethod') && el.formMethod) || FORM_METHOD.call(el.form) || 'get').toUpperCase();
      } else {
        const to = scripted(el);
        if (to) {
          item.url = to;
          item.via = 'script';
        } else {
          item.via = 'none';
        }
      }
      if (!item.text && !item.url) continue;
      if (query && !(item.text.toLowerCase().includes(query) || (item.url || '').toLowerCase().includes(query))) continue;
      const key = item.text + '\u0000' + (item.url || '') + '\u0000' + item.where;
      if (seen.has(key)) continue;
      seen.add(key);
      total++;
      if (items.length < max) items.push(item);
    }
    return { items, total };
  };

  const state = () => token();
  // Where the page stands: what a picture of it says beside the pixels.
  const viewportNow = () => [innerWidth, innerHeight, scrollX, scrollY];
  const place = () => ({ state: token(), viewport: viewportNow() });

  // A check standing between the agent and the page: a CAPTCHA widget, a bot-check interstitial, or a one-time code
  // field (2FA). Recognised, never solved: the host hands the page to a handler.
  const CAPTCHA_FRAMES = [
    [/challenges\.cloudflare\.com/, 'cloudflare'],
    [/(google\.com|recaptcha\.net)\/recaptcha\//, 'recaptcha'],
    [/hcaptcha\.com/, 'hcaptcha'],
    [/(arkoselabs\.com|funcaptcha\.com)/, 'arkose'],
    [/captcha-delivery\.com/, 'datadome'],
  ];
  // Not a password field, and not a card's "security code".
  const ONE_TIME = /(one[- ]?time|verification|confirmation|2fa|two[- ]?(factor|step)|authenticat\w*|sms|6[- ]?digit)\W*(code|pin)|one[- ]?time[- ]?password|\botp\b/i;
  const challenge = () => {
    const shown = (el) => visible(el, rectOf(el));
    for (const f of pageDoc.querySelectorAll('iframe[src]')) {
      const src = attrOf(f, 'src') || '';
      const hit = CAPTCHA_FRAMES.find(([re]) => re.test(src));
      // reCAPTCHA v3 / invisible widgets aren't something to answer.
      if (hit && !/size=invisible/.test(src) && shown(f) && rectOf(f).height > 30) {
        return { kind: 'captcha', provider: hit[1], evidence: src.slice(0, 160) };
      }
    }
    // Interstitials, in any language: Cloudflare's carry links to its challenge help and with a `challenge` UTM
    // source (its script alone isn't one: Cloudflare adds that to ordinary pages too).
    const cf = pageDoc.querySelector(
      '#challenge-form, #cf-challenge-running, .cf-turnstile, a[href*="/cdn-cgi/challenge-platform/help"], a[href*="utm_source=challenge"]',
    );
    if (cf || /^just a moment/i.test(pageDoc.title || '')) {
      return { kind: 'captcha', provider: 'cloudflare', evidence: cf ? (cf.id || attrOf(cf, 'href') || '') : pageDoc.title };
    }
    if (pageDoc.querySelector('#px-captcha')) return { kind: 'captcha', provider: 'perimeterx', evidence: '#px-captcha' };
    // AWS WAF's puzzle, which its script draws into a page in the place of the one asked for, or into a form.
    if (Array.from(pageDoc.querySelectorAll('.amzn-captcha-root')).some(shown)) {
      return { kind: 'captcha', provider: 'aws-waf', evidence: '.amzn-captcha-root' };
    }
    for (const input of pageDoc.querySelectorAll('input')) {
      if (!shown(input) || ['hidden', 'checkbox', 'radio', 'submit', 'button'].includes(input.type)) continue;
      const labels = [
        attrOf(input, 'autocomplete'), input.name, input.id, attrOf(input, 'aria-label'),
        attrOf(input, 'placeholder'), ...Array.from(input.labels || []).map((l) => innerTextOf(l)),
      ].map(asText).join(' ');
      if (attrOf(input, 'autocomplete') === 'one-time-code' || ONE_TIME.test(labels) || fieldKind(input).kind === 'code') {
        return { kind: 'two_factor', provider: null, evidence: clean(labels) };
      }
    }
    return null;
  };

  // Recording: what the user does on the page, posted to the host as it happens. Each element is described
  // like an agent's action in the journal (role, name, link, the item it is in), so the same code drafts the test.
  // A password field's value is never sent.
  const record = () => {
    if (Object.hasOwn(globalThis, '__pwRecording')) return;
    globalThis.__pwRecording = true;
    const post = (m) => {
      try {
        window.webkit.messageHandlers.pwRecord.postMessage(JSON.stringify(Object.assign({ url: location.href }, m)));
      } catch (e) {
        // Not recording any more.
      }
    };
    let looks = 0;
    const describeEl = (el) => trial('recording ' + ++looks, 0, () => {
      all();
      const { ref, at, shown, ...desc } = descOf(el);
      return desc;
    })[0];
    const field = (el) => tagOf(el) === 'TEXTAREA' || tagOf(el) === 'SELECT' ||
      (tagOf(el) === 'INPUT' && !['button', 'submit', 'reset', 'image'].includes(el.type));
    pageDoc.addEventListener('click', (e) => {
      const el = e.target && e.target.closest && closestOf(e.target, INTERACTIVE);
      if (!el || field(el)) return;
      post({ kind: 'click', target: describeEl(el) });
    }, true);
    pageDoc.addEventListener('change', (e) => {
      const el = e.target;
      if (!el || !tagOf(el)) return;
      if (tagOf(el) === 'SELECT') {
        post({ kind: 'select', target: describeEl(el), label: el.selectedOptions[0] ? el.selectedOptions[0].text : '' });
      } else if (tagOf(el) === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio')) {
        post({ kind: 'check', target: describeEl(el), checked: el.checked });
      } else if (field(el)) {
        const secret = isSecret(el);
        post({ kind: 'type', target: describeEl(el), secret, text: secret ? null : el.value });
      }
    }, true);
    pageDoc.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && e.target && field(e.target) && tagOf(e.target) !== 'TEXTAREA') {
        post({ kind: 'press', key: 'Enter', target: describeEl(e.target) });
      }
    }, true);
  };

  // Where elements are now, for the browser to draw around them (`marks`, by their numbers): each one's boxes as it is
  // laid out (a link over two lines has two; one that holds a picture is as big as the picture), cut to what shows of
  // it, in the page's own viewport, and its corners' radius. `null`: gone, or nothing of it shows.
  const PICTURES = 'img,svg,video,canvas,picture';
  const markOf = (ref) => {
    const weak = weakOf(ref);
    const asked = weak && weak.deref();
    if (!asked || !connectedOf(asked)) return null;
    const el = labelInstead(asked) || asked;
    const whole = rectOf(el);
    const [ox, oy] = frameOffset(el);
    const st = cs(el);
    let boxes = st.display === 'inline' ? Array.from(rectsOf(el)) : [whole];
    // A link around a picture has a box of its own no higher than a line: the picture is what is pressed.
    if (st.display === 'inline') {
      for (const m of qsaOf(el, PICTURES)) {
        const r = rectOf(m);
        if (r.width > 1 && r.height > 1 && !boxes.some((b) => r.left >= b.left - 1 && r.top >= b.top - 1 && r.right <= b.right + 1 && r.bottom <= b.bottom + 1)) boxes.push(r);
      }
    }
    const clip = shownPart(el, { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 });
    const out = [];
    for (const b of boxes) {
      const l = Math.max(b.left, clip.left), t = Math.max(b.top, clip.top);
      const r = Math.min(b.right, clip.right), m = Math.min(b.bottom, clip.bottom);
      if (r - l > 1 && m - t > 1) out.push([l + ox, t + oy, r - l, m - t].map((v) => Math.round(v * 10) / 10));
    }
    if (!out.length) return null;
    return { at: out.slice(0, 12), radius: Math.min(parseFloat(st.borderTopLeftRadius) || 0, Math.min(whole.width, whole.height) / 2) };
  };
  // With the part of the viewport that shows when a pinch magnified the page: its corner, and how much larger.
  const marks = ({ of }) => {
    const v = visualViewport;
    return { marks: of.map(markOf), seen: [v.offsetLeft, v.offsetTop, v.scale] };
  };
  // `sendsVia` of several elements in one call.
  const sendsOf = ({ of }) => of.map((ref) => sendsVia({ target: { ref } }));

  // Scrolls to an element for the user, who picked it in the browser's own inspector.
  const bring = ({ ref }) => {
    // The number may be one only the inspector's last look told.
    const weak = (tried && tried.els.get(ref)) || els.get(ref);
    const el = weak && weak.deref();
    if (el) (labelInstead(el) || el).scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'smooth' });
    return { found: !!el };
  };

  // What is at a point that isn't in the list, for the user who pressed there in the browser's own inspector: its tag,
  // the words it shows, whether they are a heading's, whether it is a picture nobody described, whether it looks like
  // something to press.
  const whatAt = ({ x, y }) => {
    const el = deepAt(pageDoc, x, y);
    if (!el) return {};
    const picture = /^(IMG|SVG|CANVAS|VIDEO|PICTURE)$/i.test(tagOf(el));
    // Words of its own, not only of what is in it.
    const words = pageDoc.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    let own = false;
    for (let t = words.nextNode(), n = 0; t && !own && n < 200; t = words.nextNode(), n++) own = parentOf(t) === el && !!t.nodeValue.trim();
    return {
      tag: tagOf(el).toLowerCase(),
      picture,
      text: own ? clean(innerTextOf(el) || textOf(el) || '') : '',
      heading: !!closestOf(el, HEADING),
      presses: cs(el).cursor === 'pointer',
    };
  };

  // Word to the browser that the page isn't as it was (its content, a value, where it is scrolled, its size), while the
  // user has the inspector open on it: at most one in `TELL_EVERY` ms, the last always told. `on: false`: no more.
  const TELL_EVERY = 160;
  let telling = null;
  const tell = ({ on }) => {
    if (telling) telling.end();
    telling = null;
    if (!on) return { telling: false };
    let timer = 0;
    let last = 0;
    let scrolling = false;
    const post = (what) => {
      try {
        window.webkit.messageHandlers.pwInspect.postMessage(what);
      } catch (e) {
        // Nobody listens any more.
      }
    };
    const settled = () => {
      timer = 0;
      scrolling = false;
      last = performance.now();
      post('changed');
    };
    const changed = () => {
      if (!timer) timer = setTimeout(settled, Math.max(0, TELL_EVERY - (performance.now() - last)));
    };
    // A scroll moves the page under what is drawn over it: said as it starts, and again once it has stopped.
    const scrolled = () => {
      if (!scrolling) post('scrolling');
      scrolling = true;
      clearTimeout(timer);
      timer = setTimeout(settled, TELL_EVERY);
    };
    const watcher = new MutationObserver(changed);
    for (const root of [document, ...hostsHere().map((el) => shadowOf(el) || frameDoc(el))]) {
      watcher.observe(root, { subtree: true, childList: true, attributes: true, characterData: true });
    }
    const quiet = { capture: true, passive: true };
    const heard = [['scroll', scrolled], ...['input', 'change', 'focusin', 'focusout'].map((type) => [type, changed])];
    for (const [type, f] of heard) R(document).addEventListener(type, f, quiet);
    addEventListener('resize', changed);
    // A pinch magnifies the page, or moves the part of it that shows.
    for (const type of ['scroll', 'resize']) visualViewport.addEventListener(type, scrolled);
    telling = {
      end: () => {
        clearTimeout(timer);
        watcher.disconnect();
        for (const [type, f] of heard) R(document).removeEventListener(type, f, quiet);
        removeEventListener('resize', changed);
        for (const type of ['scroll', 'resize']) visualViewport.removeEventListener(type, scrolled);
      },
    };
    return { telling: true };
  };

  // How many of the elements it gave refs to this document still keeps an entry for.
  const refsKept = () => ({ kept: els.size, roots: roots.length });
  globalThis.__pw = { trial, marks, sendsOf, whatAt, tell, bring, mainHeading, secretsCover, pressWatchEnd, sendGuardArm, sendGuardEnd, refsKept, frameBox, frameHost, frameSelf, pointerSeen, refsFrom, contentSince, uploadPlan, setFiles, heldFiles, extract, noteTarget, noteRefs, drag, hasText, activityMark, activitySince, quietness, describe, sendsVia, stepFacts, exists, selectorRef, frameElements, markdown, links, keyCounts, view, locate, locateMarked, locateToType, focusPopsUp, hover, pointerOver, under, aim, aimed, dragPlan, dragTold, gapless, wheelPlan, wheelLeft, wheelFinish, selectPlan, selectShown, listPick, selectedIs, fill, read, state, focused, standIn, keysMayOverlap, selectContents, place, scroll, scrollMark, focus, checkedOf, select, imageOf, fileOf, pasteFile, readiness, challenge, record };
}
