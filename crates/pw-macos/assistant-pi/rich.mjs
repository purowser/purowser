// Builds what Paw's answers are drawn with, from the pinned packages, into `../src/assistant/`: `math.js` (formulas),
// `highlight.js` (code colours) and `diagramworker.js.br` (diagrams, packed), checks each by using it, and writes the
// notices of what they contain (`rich.licenses.txt`). Run through `cargo xtask assistant-pi`.
import { build } from "esbuild";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { brotliCompressSync, constants } from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "../src/assistant");
const from = (path) => readFileSync(join(here, "node_modules", path), "utf8");
const fail = (what, more) => {
  console.error(what, more ?? "");
  process.exit(1);
};
const packages = new Set();
const bundle = async (entry) => {
  const result = await build({
    entryPoints: [join(here, "rich", entry)],
    bundle: true,
    platform: "browser",
    format: "iife",
    minify: true,
    metafile: true,
    legalComments: "none",
    write: false,
    logLevel: "warning",
  });
  for (const input of Object.keys(Object.values(result.metafile.outputs)[0].inputs)) {
    const at = input.lastIndexOf("node_modules/");
    if (at < 0) continue;
    const rest = input.slice(at + "node_modules/".length).split("/");
    packages.add(rest[0].startsWith("@") ? rest[0] + "/" + rest[1] : rest[0]);
  }
  return result.outputFiles[0].text;
};

// Formulas: the library's own build for a page, and its chemistry add-on (a script that expects the library there).
const math = from("temml/dist/temml.min.js").trim() + "\n" + from("temml/contrib/mhchem/mhchem.min.js").trim() + "\n";
packages.add("temml");
{
  const sandbox = { console };
  sandbox.globalThis = sandbox.self = sandbox.window = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(math, sandbox, { filename: "math.js" });
  const { temml } = sandbox;
  const drawn = temml.renderToString("\\ce{2H2 + O2 -> 2H2O} \\frac{a}{b}", { throwOnError: true, trust: false });
  if (!/<mfrac/.test(drawn) || !/<msub/.test(drawn)) fail("formulas went wrong:", drawn);
  for (const bad of ["\\href{javascript:alert(1)}{x}", "\\includegraphics{https://example.com/a.png}", "\\nosuch{x}"]) {
    let refused = false;
    try {
      refused = !/href=|src=|javascript/.test(temml.renderToString(bad, { throwOnError: true, trust: false }));
    } catch {
      refused = true;
    }
    if (!refused) fail("a formula may point somewhere:", bad);
  }
}
writeFileSync(join(out, "math.js"), math);

// Code colours: the token tree `rich.js` reads.
const code = await bundle("highlight.js");
{
  const sandbox = { console };
  sandbox.globalThis = sandbox.self = sandbox.window = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(code, sandbox, { filename: "highlight.js" });
  const root = sandbox.pwCode.highlight("const a = 'b'; // c", { language: "javascript", ignoreIllegals: true })._emitter?.rootNode;
  const scopes = (root?.children ?? []).map((n) => n.scope).filter(Boolean).join();
  if (scopes !== "keyword,string,comment") fail("code colours went wrong:", scopes);
}
writeFileSync(join(out, "highlight.js"), code);

// Diagrams: drawn here as in the worker, in a context without a page.
const diagrams = await bundle("diagramworker.js");
{
  const said = [];
  const sandbox = { console, setTimeout, clearTimeout, queueMicrotask, structuredClone, performance, TextEncoder, TextDecoder, URL,
    postMessage: (m) => said.push(m) };
  sandbox.globalThis = sandbox.self = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(diagrams, sandbox, { filename: "diagramworker.js" });
  const ask = async (source) => {
    said.length = 0;
    await sandbox.onmessage({ data: { source, width: 332, dark: false } });
    return said[0] ?? {};
  };
  const good = await ask('flowchart LR\n  A["<img src=x onerror=alert(1)>"] --> B[Done]\n  click B href "https://example.com/x"');
  if (!good.svg || !(good.width > 0) || /<foreignObject|<script|<img|\son\w+=/i.test(good.svg)) fail("diagrams went wrong:", JSON.stringify(good).slice(0, 2000));
  if (!(await ask("flowchart LR\n  A --> ]]]")).error) fail("a broken diagram isn't told of");
}
const packed = brotliCompressSync(Buffer.from(diagrams), { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: diagrams.length } });
writeFileSync(join(out, "diagramworker.js.br"), packed);

// The notices: each package's version, its license, and what it says of the code it contains itself. Packages with the
// same words share them.
const notices = new Map();
for (const name of [...packages].sort()) {
  const dir = join(here, "node_modules", name);
  const manifest = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  const files = readdirSync(dir);
  const shipped = files.find((f) => /^licen[sc]e/i.test(f));
  const kept = join(here, "licenses", name.replace("/", "__") + ".txt");
  const file = shipped ? join(dir, shipped) : kept;
  if (!existsSync(file)) fail(`no license text for ${name}: add it to licenses/`);
  const texts = [file, ...files.filter((f) => /^(third[-_ ]?party|notice)/i.test(f)).map((f) => join(dir, f))].map((f) => readFileSync(f, "utf8").trim());
  // The formulas' chemistry add-on is another project's work, with its own license: its file says so at its head.
  if (name === "temml") {
    const head = from("temml/contrib/mhchem/mhchem.js").match(/\/\*{20,}[\s\S]*?limitations under the License\./);
    if (!head) fail("the chemistry add-on's notice isn't where it was");
    texts.push(head[0].replace(/^[ /]*\*+ ?/gm, "").trim());
  }
  const words = texts.join(`\n\n${"-".repeat(78)}\n`);
  notices.set(words, [...(notices.get(words) ?? []), `${name} ${manifest.version} (${manifest.license})`]);
}
let text = "What Paw's answers are drawn with (math.js, highlight.js, diagramworker.js) contains code from these packages. Generated by cargo xtask assistant-pi.\n";
for (const [words, names] of notices) text += `\n${"=".repeat(78)}\n${names.join("\n")}\n${"=".repeat(78)}\n${words}\n`;
writeFileSync(join(out, "rich.licenses.txt"), text);
console.log(`math.js ${math.length}, highlight.js ${code.length}, diagramworker.js ${diagrams.length} (${packed.length} packed) bytes; ${packages.size} packages; checks ok`);
