// The elements a CSS selector finds on the user's page, for the built-in assistant's code (`page.find`): each one's
// tag, words and plain attributes, only of what is drawn (and the head's title and meta). Never a form field's value
// (what the user typed stays theirs), a script's or style's source, or a hidden element; at most `limit` elements and
// about 20 000 characters in all; of the meta, only what describes the page. In Purowser's world.
(selector, limit) => {
  let list;
  try {
    list = [...document.querySelectorAll(selector)];
  } catch (e) {
    return { error: 'not a CSS selector: ' + selector };
  }
  const PLAIN = ['href', 'src', 'alt', 'title', 'content', 'name', 'property', 'rel', 'lang', 'datetime', 'aria-label',
    'role', 'type', 'id', 'class', 'itemprop'];
  const DESCRIBES = /^(description|keywords|author|title|application-name|og:[a-z:_]+|twitter:(title|description|image|card|site|creator)|article:[a-z:_]+)$/;
  const items = [];
  let room = 20000;
  for (const el of list.slice(0, limit)) {
    const tag = el.tagName.toLowerCase();
    const attrs = {};
    for (const a of PLAIN) {
      const v = el.getAttribute(a);
      if (v) attrs[a] = v.slice(0, 500);
    }
    // Addresses as the browser resolves them.
    if (attrs.href && el.href && typeof el.href === 'string') attrs.href = el.href;
    if (attrs.src && el.src && typeof el.src === 'string') attrs.src = el.src;
    // Words only from what a person could read: never a form field's value, never a script's, style's or template's
    // source, never an element of the page's body that isn't drawn (hidden, or not rendered). The head's title and
    // its meta's attributes are the page's own description, read as they are.
    const field = tag === 'input' || tag === 'textarea' || tag === 'select';
    const code = ['script', 'style', 'noscript', 'template', 'iframe', 'object'].includes(tag);
    const inBody = document.body && document.body.contains(el);
    // The page's own description is never drawn, in its head or (microdata) in its body.
    const describes = tag === 'title' || tag === 'meta' || tag === 'link';
    const drawn = describes || !inBody || (el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden');
    if (code || !drawn) continue;
    // Of the head's meta, only what describes the page (what a link preview shows): a site's meta can also carry who
    // is signed in or a request token, which the page's reading never gives.
    if (tag === 'meta') {
      const key = (el.getAttribute('name') || el.getAttribute('property') || el.getAttribute('itemprop') || '').toLowerCase();
      if (!DESCRIBES.test(key)) continue;
    }
    // Words of what is drawn only (a drawn element's innerText leaves out its scripts and styles), and a title's. An
    // element not drawn (the head, an svg's) would give its whole source.
    const rendered = el.getClientRects().length > 0 && typeof el.innerText === 'string';
    const words = tag === 'title' ? el.text : rendered && !field ? el.innerText : '';
    const text = String(words || '').replace(/\s+/g, ' ').trim().slice(0, 2000);
    room -= text.length + JSON.stringify(attrs).length;
    if (room < 0) break;
    items.push({ tag, text, attrs });
  }
  return { total: list.length, items };
}
