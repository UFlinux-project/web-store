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
import { existsSync, readFileSync, readdirSync } from "node:fs";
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
  const anicraft = readFileSync(resolve(dist, "app/ai.storyteller.anicraft.html"), "utf8");
  assert.match(anicraft, /https:\/\/flatpark\.org\/icons\/ai\.storyteller\.anicraft\./);
  assert.match(anicraft, /https:\/\/flatpark\.org\/screenshots\/ai\.storyteller\.anicraft-/);
  assert.match(anicraft, /<div class=description><p>/);
  assert.match(anicraft, /ArtCraft Team/);
  const shelves = JSON.parse(readFileSync(resolve(import.meta.dirname, "../data/shelves.json"), "utf8"));
  const picks = shelves.shelves.find(({ id }) => id === "hand").ids;
  for (const prefix of ["", "cs/"]) {
    const home = readFileSync(resolve(dist, prefix, "index.html"), "utf8");
    const discover = home.match(/<section id=shelves>.*?<\/section>/s)?.[0] ?? "";
    assert.ok(discover.includes(`class=site-switch href="https://pkgs.uflinux.org/${prefix}"`));
    const featured = home.match(/<section class=featured\b.*?<\/section>/s)?.[0] ?? "";
    const expected = picks.map((id) => `app/${id.toLowerCase()}`)
      .filter((path) => existsSync(resolve(dist, prefix, `${path}.html`)));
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
    const detailRoute = `app/org.mozilla.firefox`;
    assert.ok(firefox.includes(`href="${prefix ? "../.." : ".."}/${detailRoute}" lang="en"`));
    assert.ok(firefox.includes(`href="${prefix ? "../.." : ".."}/cs/${detailRoute}" lang="cs"`));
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
const languageLinks = [...html.matchAll(/<a href="([^"]*)" lang="[^"]+" hreflang="[^"]+" data-language/g)]
  .map((match) => {
    const link = new Node("");
    link.setAttribute("href", match[1]);
    return link;
  });
const document = {
  getElementById: (id) => byId.get(id) ?? null,
  querySelectorAll: (selector) => {
    assert.equal(selector, "[data-language]");
    return { length: languageLinks.length, item: (i) => languageLinks[i] };
  },
};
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
  assert.ok(languageLinks.every((link) => link.getAttribute("href").endsWith(initialQuery)));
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
