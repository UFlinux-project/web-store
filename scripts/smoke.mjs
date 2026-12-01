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
  const category = readdirSync(resolve(dist, "cs/category")).find((name) => name === "Network")
    ?? readdirSync(resolve(dist, "cs/category"))[0];
  for (const [page, search] of [
    ["index.html", ""],
    ["apps/index.html", "?q=firefox"],
    ["cs/index.html", "?q=firefox"],
    ["cs/all/index.html", ""],
    [`cs/category/${category}/index.html`, ""],
  ]) {
    execFileSync(process.execPath, [import.meta.filename, page, search], { stdio: "inherit" });
  }
  const binaries = readdirSync(assets).filter((name) => name.endsWith(".bin"));
  assert.equal(binaries.length, 1);
  assert.match(binaries[0], /^apps-/);
  assert.ok(existsSync(resolve(assets, "fa-solid-900.woff2")));
  assert.match(readFileSync(resolve(dist, "_headers"), "utf8"), /font-src 'self'/);
  for (const prefix of ["", "cs/"]) {
    const home = readFileSync(resolve(dist, prefix, "index.html"), "utf8");
    assert.ok(Buffer.byteLength(home) < 60 * 1024);
    const firefox = readFileSync(resolve(dist, prefix, "app/org.mozilla.firefox.html"), "utf8");
    assert.deepEqual([...firefox.matchAll(/href="appstream:\/\/([^"]+)"/g)].map((match) => match[1]), ["org.mozilla.firefox"]);
    const ordered = [...firefox.match(/<ol class=sources>(.*?)<\/ol>/s)[1].matchAll(/<li>(.*?)<\/li>/g)]
      .map((match) => match[1]);
    assert.ok(ordered.length > 0 && ordered.length === new Set(ordered).size);
    const priority = [prefix ? "Aplikace UFlinux" : "UFlinux apps",
      prefix ? "Systém UFlinux" : "UFlinux system", "Alpine main", "Alpine community", "Flathub", "FlatPark"];
    assert.deepEqual(ordered, [...ordered].sort((a, b) => priority.indexOf(a) - priority.indexOf(b)));
  }
  process.exit(0);
}

const html = readFileSync(resolve(dist, pagePath), "utf8");
const manifest = JSON.parse(html.match(/<script type=application\/json id=store-data>([^<]*)</)[1]);
const pathname = "/" + pagePath.replace(/index\.html$/, "");
const initialQuery = process.argv[3] ?? "";
assert.ok(existsSync(resolve(dist, dirname(pagePath), manifest.apps)));
assert.doesNotMatch(html, /show-all|class="badge"|<ol class=sources>/);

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
  ["store-data", "query", "search", "status", "results", "more", "retry", "shelves", "catalogue"]
    .map((id) => [id, id === "query" ? new Input(id) : new Node(id)]),
);
const node = (id) => byId.get(id);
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
  assert.ok(existsSync(resolve(dist, dirname(pagePath), match[1])), match[1]);
}
const query = node("query");
const cards = () => (results.innerHTML.match(/<li /g) ?? []).length;
if (initialQuery) {
  assert.equal(query.value, "firefox");
  assert.match(results.innerHTML, /firefox/i);
  assert.ok(languageLinks.every((link) => link.getAttribute("href").endsWith("?q=firefox")));
} else if (!node("more").classList.contains("hidden")) {
  const first = cards();
  node("more").dispatch("click");
  assert.ok(cards() > first);
}
query.value = "libc-utils";
query.dispatch("input");
await settle();
assert.doesNotMatch(results.innerHTML, /href="[^"]*\/libc-utils\.html"/);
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
if (pathname === "/" || pathname === "/cs/") {
  assert.ok(!node("shelves").classList.contains("hidden"));
  assert.ok(node("catalogue").classList.contains("hidden"));
}
console.log(`ok   ${pagePath} ${initialQuery}`);
