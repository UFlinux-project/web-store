// Boots the built module against the built page, in a DOM small enough to read.
//
// The Rust side is tested by `cargo test`: rows, ranking, markup. What no Rust test
// can reach is the seam - that the page's `store-data` parses, that the module finds
// the elements it names, that a keystroke redraws the list. Those are the failures
// that leave a page looking fine and doing nothing, and they are the kind a deploy is
// only checked for once a person clicks something.
//
// Run after a build: `npm run build && npm run smoke`.
//
// The DOM here is a handful of objects with the handful of names `web-sys` calls, and
// the three classes it checks with `instanceof`. It is not a browser and does not try
// to be: it answers "does the module start and draw", and nothing else.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, resolve } from "node:path";

const dist = resolve(import.meta.dirname, "..", "dist");
const assets = resolve(dist, "assets");
const pagePath = process.argv[2];
if (!pagePath) {
  const category = readdirSync(resolve(dist, "cs/category")).find((name) => name === "Game")
    ?? readdirSync(resolve(dist, "cs/category"))[0];
  for (const [page, search] of [
    ["index.html", ""],
    ["apps/index.html", "?q=firefox"],
    ["apps/index.html", "?q=anicraft"],
    ["cs/index.html", "?q=firefox"],
    ["cs/all/index.html", ""],
    [`cs/category/${category}/index.html`, "?q=firefox"],
  ]) {
    execFileSync(process.execPath, [import.meta.filename, page, search], { stdio: "inherit" });
  }
  const binaries = readdirSync(assets).filter((name) => name.endsWith(".bin"));
  assert.equal(binaries.length, 1);
  assert.match(binaries[0], /^apps-/);
  assert.ok(existsSync(resolve(assets, "fa-solid-900.woff2")));
  assert.doesNotMatch(readFileSync(resolve(dist, "404.html"), "utf8"), /class=site-switch/);
  const policies = readFileSync(resolve(dist, "_headers"), "utf8");
  assert.match(policies, /font-src 'self' https:\/\/fonts\.gstatic\.com/);
  assert.match(policies, /style-src [^;]*https:\/\/fonts\.googleapis\.com/);
  assert.match(policies, /img-src [^;]*https:\/\/flatpark\.org/);
  // Pages applies every rule a URL matches and joins a header two rules set, so a rule
  // that means a different lifetime than `/*` has to detach that rule's value first, or
  // the response arrives with two `max-age`s and a cache picks one of them.
  for (const block of policies.split("\n\n")) {
    if (/max-age=/.test(block) && !block.startsWith("/*")) {
      assert.match(block, /(^|\n)\/[^\n]*\n {2}! Cache-Control\n {2}Cache-Control: /);
    }
  }
  // The catalogue ships in the two encodings a browser asks for, each smaller than the
  // plain file, because Pages hands `application/octet-stream` out as it is written.
  const catalogue = resolve(assets, binaries[0]);
  for (const suffix of [".br", ".gz"]) {
    const packed = resolve(assets, `${binaries[0]}${suffix}`);
    assert.ok(existsSync(packed), `${binaries[0]}${suffix} is not in the deploy`);
    assert.ok(statSync(packed).size < statSync(catalogue).size, `${suffix} is not smaller`);
  }
  // Artwork says how big it is before its bytes arrive, and the page says what stands in
  // for it when they never do: a picture that fails is taken out of the document, so an
  // empty cell is a fallback the markup never stated.
  const front = readFileSync(resolve(dist, "index.html"), "utf8");
  const pictures = front.match(/<img class=feature-image[^>]*>/g) ?? [];
  assert.ok(pictures.length > 0, "the home page shows no screenshot at all");
  for (const picture of pictures) {
    assert.match(picture, / width=\d+ height=\d+ /, picture);
    assert.match(picture, / loading=lazy /, picture);
  }
  assert.doesNotMatch(front, /_orig\.png/, "a feature card loads a hub's largest copy");
  const tiles = front.match(/<span class="icon" aria-hidden="true">/g) ?? [];
  assert.ok(tiles.length > 0, "the home page shows no remote icon at all");
  assert.equal(
    front.match(/<span class="icon" aria-hidden="true"><span class="icon-fallback">/g).length,
    tiles.length,
    "a tile loads a picture without stating the monogram behind it",
  );
  assert.match(readFileSync(resolve(assets, "store.js"), "utf8"), /\.remove\(\)/);
  assert.match(
    readFileSync(resolve(assets, "site.css"), "utf8"),
    /\.icon:has\(img\) > \.icon-fallback/,
    "nothing uncovers a tile's monogram once its picture is gone",
  );
  assert.match(
    readFileSync(resolve(assets, "site.css"), "utf8"),
    /\.screenshots:not\(:has\(img\)\)/,
    "an empty screenshot strip is left as a gap",
  );
  const anicraft = readFileSync(resolve(dist, "app/ai.storyteller.anicraft.html"), "utf8");
  assert.match(anicraft, /https:\/\/flatpark\.org\/icons\/ai\.storyteller\.anicraft\./);
  assert.match(anicraft, /https:\/\/flatpark\.org\/screenshots\/ai\.storyteller\.anicraft-/);
  assert.match(anicraft, /<div class=description><p>/);
  assert.match(anicraft, /ArtCraft Team/);
  const languageRoutes = new Set(JSON.parse(readFileSync(resolve(assets, "language-routes.json"), "utf8")));
  const shelves = JSON.parse(readFileSync(resolve(import.meta.dirname, "../data/shelves.json"), "utf8"));
  const picks = shelves.shelves.find(({ id }) => id === "hand").ids;
  for (const prefix of ["", "cs/"]) {
    const home = readFileSync(resolve(dist, prefix, "index.html"), "utf8");
    const discover = home.match(/<section id=shelves>.*?<\/section>/s)?.[0] ?? "";
    assert.ok(discover.includes(`class=site-switch href="https://pkgs.uflinux.org/${prefix}"`));
    const featured = home.match(/<section class=featured\b.*?<\/section>/s)?.[0] ?? "";
    // Which picks survived this build is a question for the catalogue this build wrote. A
    // detail page left in dist by an earlier build answers a different question: the build
    // does not clean dist, so a page file can outlive the hub feed that produced it, and a
    // hub whose summary fetch failed publishes one app fewer than the shelf names.
    const manifest = JSON.parse(home.match(/<script type=application\/json id=store-data>([^<]*)</)[1]);
    const catalogue = readFileSync(resolve(dist, prefix, manifest.apps));
    const expected = picks.map((id) => `app/${id.toLowerCase()}`)
      .filter((path) => catalogue.includes(path.slice("app/".length)));
    assert.ok(expected.length >= Math.ceil(picks.length * 0.8),
      `only ${expected.length} of ${picks.length} hand-picked apps are in the catalogue this build wrote`);
    if (expected.length >= 4) {
      const shown = [...featured.matchAll(/href="(?:\.\/)?(app\/[^"]+)"/g)].map((match) => match[1]);
      assert.deepEqual(shown, expected);
    }
    assert.ok(Buffer.byteLength(home) < 60 * 1024);
    const firefox = readFileSync(resolve(dist, prefix, "app/org.mozilla.firefox.html"), "utf8");
    assert.doesNotMatch(firefox, /class=site-switch/);
    for (const html of [home, firefox]) {
      assert.doesNotMatch(html, /(?:href|hx-get)="[^"]*\.html"/);
    }
    const detailRoute = "/app/org.mozilla.firefox";
    assert.ok(languageRoutes.has(`/${prefix}app/org.mozilla.firefox`));
    assert.ok(firefox.includes(`href="/${prefix}languages/?from=${encodeURIComponent(detailRoute)}" data-language-button="${detailRoute}"`));
    const picker = readFileSync(resolve(dist, prefix, "languages/index.html"), "utf8");
    assert.match(picker, /data-language-picker[> ]/);
    assert.match(picker, /href="\/" hreflang="en"/);
    assert.match(picker, /href="\/cs\/" hreflang="cs"/);
    assert.deepEqual([...firefox.matchAll(/href="appstream:\/\/([^"]+)"/g)].map((match) => match[1]), ["org.mozilla.firefox"]);
    const ordered = [...firefox.match(/<dl class=facts>.*?<dd class=source-tags>(.*?)<\/dd>/s)[1].matchAll(/<span class=source-tag><span>(.*?)<\/span><small>(.*?)<\/small>/g)]
      .map((match) => {
        assert.match(match[2], /^x86_64(?: · (?:aarch64|ppc64le|riscv64))*$/);
        return match[1];
      });
    assert.ok(ordered.length > 0 && ordered.length === new Set(ordered).size);
    const priority = [prefix ? "Aplikace UFlinux" : "UFlinux apps",
      prefix ? "Systém UFlinux" : "UFlinux system", "Alpine main", "Alpine community", "Flathub", "FlatPark"];
    assert.deepEqual(ordered, [...ordered].sort((a, b) => priority.indexOf(a) - priority.indexOf(b)));
  }
  process.exit(0);
}

const html = readFileSync(resolve(dist, pagePath), "utf8");
assert.ok(html.includes("https://fonts.googleapis.com/css2?family=Ubuntu:wght@400;500;700&amp;display=swap"));
const manifest = JSON.parse(html.match(/<script type=application\/json id=store-data>([^<]*)</)[1]);
const pathname = "/" + pagePath.replace(/index\.html$/, "");
const initialQuery = process.argv[3] ?? "";
if (pathname !== "/" && pathname !== "/cs/") {
  assert.doesNotMatch(html, /class=site-switch/);
}
assert.ok(existsSync(resolve(dist, dirname(pagePath), manifest.apps)));
assert.doesNotMatch(html, /show-all|class="badge"|<dd class=source-tags>/);
const headers = readFileSync(resolve(dist, "_headers"), "utf8");
for (const path of ["htmx.min.js", "ext/hx-preload.min.js"]) {
  const url = `https://cdnjs.cloudflare.com/ajax/libs/htmx/4.0.1/${path}`;
  assert.ok(headers.includes(url));
  assert.ok(html.includes(`src="${url}" integrity="sha384-`));
}
assert.match(html, /hx-trigger=none hx-preload=mouseover/);
assert.doesNotMatch(html, /<button id=more/);

class Window {}
class Element {}
class HTMLElement extends Element {}
class HTMLInputElement extends HTMLElement {}
globalThis.Window = Window;
globalThis.Element = Element;
globalThis.HTMLElement = HTMLElement;
globalThis.HTMLInputElement = HTMLInputElement;

class ClassList {
  constructor(node) {
    this.node = node;
  }
  toggle(name, force) {
    const names = new Set((this.node.className || "").split(" ").filter(Boolean));
    if (force === undefined ? names.has(name) : !force) {
      names.delete(name);
    } else {
      names.add(name);
    }
    this.node.className = [...names].join(" ");
    return names.has(name);
  }
  contains(name) {
    return (this.node.className || "").split(" ").includes(name);
  }
}

/// The behaviour every element in this DOM has, written once as a mixin so the two
/// classes `web-sys` checks with `instanceof` can both have it.
const dom = (base) =>
  class extends base {
    constructor(id, className = "") {
      super();
      this.id = id;
      this.className = className;
      this.attributes = {};
      this.textContent = "";
      this.innerHTML = "";
      this.listeners = {};
      this.classList = new ClassList(this);
    }
    getAttribute(name) {
      return this.attributes[name] ?? null;
    }
    setAttribute(name, value) {
      this.attributes[name] = value;
    }
    hasAttribute(name) {
      return Object.hasOwn(this.attributes, name);
    }
    removeAttribute(name) {
      delete this.attributes[name];
    }
    addEventListener(type, callback) {
      (this.listeners[type] ??= []).push(callback);
    }
    /** Test hook: fires every listener attached for `type`. */
    dispatch(type, event = { preventDefault() {} }) {
      for (const callback of this.listeners[type] ?? []) callback(event);
    }
    insertAdjacentHTML(_position, markup) {
      this.innerHTML += markup;
    }
  };

class Node extends dom(HTMLElement) {}
class Input extends dom(HTMLInputElement) {
  constructor(id) {
    super(id);
    this.value = "";
  }
}

const byId = new Map(
  ["store-data", "query", "search", "status", "results", "results-heading", "load-sentinel", "retry", "shelves", "catalogue"]
    .map((id) => [id, id === "query" ? new Input(id) : new Node(id)]),
);
const node = (id) => byId.get(id);
const browseTitle = html.match(/data-browse-title="([^"]+)"/)[1];
node("results-heading").setAttribute("data-browse-title", browseTitle);
node("store-data").textContent = JSON.stringify(manifest);
node("results").innerHTML = html.match(/<ul id=results class=cards>(.*?)<\/ul>/s)[1];
if (/<section id=shelves hidden>/.test(html)) node("shelves").setAttribute("hidden", "");
assert.match(html, /data-language-button=/);
const document = { getElementById: (id) => byId.get(id) ?? null };
const fetched = [];
let failNext = pathname === "/cs/all/";
const serve = async (path) => {
  const name = String(path).split("/").pop();
  const wasm = name.endsWith(".wasm");
  if (!wasm) {
    fetched.push(name);
    if (failNext) {
      failNext = false;
      return new Response(null, { status: 503 });
    }
  }
  return new Response(readFileSync(resolve(assets, name)), {
    headers: { "content-type": wasm ? "application/wasm" : "application/octet-stream" },
  });
};
const window = Object.assign(new Window(), {
  document,
  location: { pathname, search: initialQuery, hash: "" },
  history: { replaceState: (_state, _title, url) => { window.current = url; } },
  setTimeout,
  clearTimeout,
  fetch: serve,
});
Object.assign(globalThis, { window, document, fetch: serve });
const { default: init } = await import(resolve(assets, "web_store.js"));
await init();
const settle = () => new Promise((done) => setTimeout(done, 180));
await settle();
if (pathname === "/cs/all/") {
  assert.match(node("status").textContent, /nepodařilo načíst/);
  assert.match(node("results").innerHTML, /card-link/);
  assert.ok(!node("retry").classList.contains("hidden"));
  node("retry").dispatch("click");
  await settle();
  assert.ok(node("retry").classList.contains("hidden"));
}
assert.ok(fetched.every((name) => /^apps-.*\.bin$/.test(name)));
assert.equal(window.current, pathname + initialQuery);
const results = node("results");
for (const match of results.innerHTML.matchAll(/href="([^"]+)"/g)) {
  assert.doesNotMatch(match[1], /\.html$/);
  assert.ok(existsSync(resolve(dist, dirname(pagePath), `${match[1]}.html`)), match[1]);
}
const query = node("query");
const cards = () => (results.innerHTML.match(/<li /g) ?? []).length;
if (initialQuery) {
  const term = new URLSearchParams(initialQuery).get("q");
  assert.equal(query.value, term);
  assert.equal(node("results-heading").textContent, manifest.locale === "cs" ? "Výsledky hledání" : "Search results");
  assert.ok(results.innerHTML.toLowerCase().includes(term));
} else if (!node("load-sentinel").classList.contains("hidden")) {
  const first = cards();
  node("load-sentinel").dispatch("store:load-next");
  assert.ok(cards() > first);
}
if (initialQuery === "?q=anicraft") {
  assert.match(results.innerHTML, /https:\/\/flatpark\.org\/icons\/ai\.storyteller\.anicraft\./);
}
query.value = "libc-utils";
query.dispatch("input");
await settle();
assert.doesNotMatch(results.innerHTML, /href="[^"]*\/libc-utils"/);
query.value = "zzzzzz-not-an-app";
query.dispatch("input");
await settle();
assert.equal(cards(), 0);
assert.match(node("status").textContent, manifest.locale === "cs" ? /žádné aplikace/ : /No apps match/);
query.value = "";
query.dispatch("input");
await settle();
assert.ok(cards() > 0);
assert.equal(window.current, pathname);
assert.equal(node("results-heading").textContent, browseTitle);
if (pathname === "/cs/category/Game/") assert.doesNotMatch(results.innerHTML, /org\.mozilla\.firefox/);
if (pathname === "/" || pathname === "/cs/") {
  assert.ok(!node("shelves").classList.contains("hidden"));
  assert.ok(node("catalogue").classList.contains("hidden"));
}
console.log(`ok   ${pagePath} ${initialQuery}`);
