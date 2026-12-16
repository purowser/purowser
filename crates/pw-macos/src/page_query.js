// The elements a CSS selector finds on the user's page, for the built-in assistant's code (`page.find`): each one's
// tag, words and plain attributes. Never a form field's value (what the user typed stays theirs), and at most
// `limit` elements and about 20 000 characters in all. In Purowser's world.
(selector, limit) => {
  let list;
  try {
    list = [...document.querySelectorAll(selector)];
  } catch (e) {
    return { error: 'not a CSS selector: ' + selector };
  }
  const PLAIN = ['href', 'src', 'alt', 'title', 'content', 'name', 'property', 'rel', 'lang', 'datetime', 'aria-label',
    'role', 'type', 'id', 'class', 'itemprop'];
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
    const field = tag === 'input' || tag === 'textarea' || tag === 'select';
    const text = field ? '' : String(el.innerText ?? el.textContent ?? '').replace(/\s+/g, ' ').trim().slice(0, 2000);
    room -= text.length + JSON.stringify(attrs).length;
    if (room < 0) break;
    items.push({ tag, text, attrs });
  }
  return { total: list.length, items };
}
