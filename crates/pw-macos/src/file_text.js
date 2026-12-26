// A file of text (JSON, CSV, a log) that doesn't say how it is encoded: WebKit shows it in the Mac's old default
// encoding (Windows-1252, for most), as it shows the web's oldest pages. Nearly every such file is UTF-8, and JSON is by
// its standard: every letter beyond ASCII came out as two or three others ("PeÃ³n" for "Peón"). One letter for each byte
// lost nothing: the letters give the bytes back, and where these are UTF-8 from the first to the last, the text is put
// right where it stands. A file in that old encoding isn't UTF-8 and stays as it is. A web page isn't touched: it has its
// own way to say it.
(() => {
  const d = document;
  const box = d.body && d.body.firstElementChild;
  if (/html/.test(d.contentType) || d.characterSet === 'UTF-8' || !box || box.localName !== 'pre') return;
  // (WebKit keeps a long text in many nodes: each gets its own part back.)
  const nodes = Array.from(box.childNodes);
  if (!nodes.some((n) => /[^\x00-\x7f]/.test(n.data))) return;
  const old = new TextDecoder(d.characterSet);
  const byteOf = new Map();
  for (let byte = 128; byte < 256; byte++) byteOf.set(old.decode(Uint8Array.of(byte)), byte);
  byteOf.delete('\ufffd'); // (bytes that are no letter there)
  const utf8 = new TextDecoder('utf-8', { fatal: true });
  const right = [];
  try {
    for (const [i, node] of nodes.entries()) {
      const text = node.data;
      const bytes = new Uint8Array(text.length);
      for (let at = 0; at < bytes.length; at++) {
        const code = text.charCodeAt(at);
        bytes[at] = code < 128 ? code : byteOf.get(text[at]) ?? 0xff; // (0xff: in no UTF-8)
      }
      right.push(utf8.decode(bytes, { stream: i + 1 < nodes.length }));
    }
  } catch {
    return; // not UTF-8
  }
  nodes.forEach((node, i) => { node.data = right[i]; });
})();
