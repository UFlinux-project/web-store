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
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

const dist = resolve(import.meta.dirname, "..", "dist");
const html = readFileSync(resolve(dist, "index.html"), "utf8");

// The page tells the module where the data is; the harness reads the same sentence, so
// a build that writes a path it cannot fetch fails here rather than in a browser.
const state = JSON.parse(
  html.match(/<script type=application\/json id=store-data>([^<]*)</)[1],
);
const assets = resolve(dist, "assets");

class Window {}
class Element {}
class HTMLElement extends Element {}
class HTMLInputElement extends HTMLElement {}
globalThis.Window = Window;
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

const byId = new Map();
for (const id of [
  "store-data",
  "query",
  "search",
  "status",
  "results",
  "more",
  "show-all",
  "shelves",
]) {
  byId.set(id, id === "query" ? new Input(id) : new Node(id));
}
byId.get("store-data").textContent = JSON.stringify(state);
byId.get("results").innerHTML = "<li>printed by the build</li>";

const chips = [new Node("", "chip"), new Node("", "chip"), new Node("chip-all", "chip")];
chips[0].setAttribute("data-filter", "category:Network");
chips[1].setAttribute("data-filter", "source:apk:community");
// The real page's first chip, which offers the whole list and so carries no filter:
// clicking it is how a person gets back to the page they started on.

const document = {
  getElementById: (id) => byId.get(id) ?? null,
  querySelectorAll: (selector) => {
    const list = selector === ".chip" ? chips : [];
    return { length: list.length, item: (index) => list[index] ?? null };
  },
};

const fetched = [];
/// Answers both callers: `window.fetch`, which the module uses, and the global, which
/// the glue uses to load the module itself.
const serve = async (path) => {
  // The glue asks for the module as a URL and the catalogue as a string taken from the
  // page; both are answered from `dist/assets`, whatever the page's own path was.
  const name = String(path).split("/").pop().split("?")[0];
  if (!name.endsWith(".wasm")) fetched.push(name);
  const body = readFileSync(resolve(assets, name));
  return new Response(body, {
    status: 200,
    headers: {
      "content-type": name.endsWith(".wasm")
        ? "application/wasm"
        : "application/octet-stream",
    },
  });
};

class FakeWindow extends Window {
  constructor() {
    super();
    this.document = document;
    this.location = { search: "" };
    this.history = {
      replaceState: (_state, _title, url) => this.pushed.push(url),
    };
    this.pushed = [];
    this.navigator = { clipboard: { writeText: () => Promise.resolve() } };
    this.setTimeout = (callback, ms) => setTimeout(callback, ms);
    this.clearTimeout = (handle) => clearTimeout(handle);
    this.fetch = serve;
  }
}
const window = new FakeWindow();

globalThis.window = window;
globalThis.document = document;
globalThis.history = window.history;
globalThis.location = window.location;
// Node already has a `navigator`, and it is a getter, so it has to be redefined
// rather than assigned.
Object.defineProperty(globalThis, "navigator", {
  value: window.navigator,
  configurable: true,
});
globalThis.fetch = serve;

// The document loads a file rather than an inline script, so the policy in `_headers`
// can name `'self'`; that only holds while the loader points at the generated module.
const loader = readFileSync(resolve(assets, "store.js"), "utf8");

const failures = [];
const check = (claim, condition, detail = "") => {
  if (condition) {
    console.log(`ok   ${claim}`);
  } else {
    failures.push(claim);
    console.log(`FAIL ${claim} ${detail}`);
  }
};
const settle = (ms) => new Promise((done) => setTimeout(done, ms));

const { default: init } = await import(resolve(assets, "web_store.js"));
await init();

// The module fetches on start, and the fetch is awaited on the microtask queue.
await settle(250);

const results = byId.get("results");
const status = byId.get("status");
const rows = () => (results.innerHTML.match(/<li /g) || []).length;

check(
  "the page loads a file, not an inline script",
  html.includes('<script type=module src="./assets/store.js">') &&
    !/<script>/.test(html) &&
    loader.includes('"./web_store.js"'),
  loader.slice(0, 200),
);
check(
  "the module fetched the slice the page named",
  fetched.includes(state.apps.split("/").pop()),
  `fetched ${fetched}`,
);
check(
  "the front page's list is a grid of cards",
  results.innerHTML.includes('class="card-link"') && results.classList.contains("cards"),
  `${results.className}: ${results.innerHTML.slice(0, 160)}`,
);
check(
  "every card links to a page the build wrote",
  (() => {
    const ids = [...results.innerHTML.matchAll(/href="app\/([^"]+)\.html"/g)].map((m) => m[1]);
    return ids.length > 0 && ids.every((id) => existsSync(resolve(dist, "app", `${id}.html`)));
  })(),
  "a card that leads to a 404 is worse than no card",
);
check(
  "the shelves are on screen while nobody has searched",
  !byId.get("shelves").classList.contains("hidden"),
  byId.get("shelves").className,
);
check(
  "a card says where the program comes from, when that is a fact",
  results.innerHTML.includes('class="badge"'),
  results.innerHTML.slice(0, 200),
);
check(
  "the status line counts the list",
  /\d/.test(status.textContent) && status.textContent !== "",
  status.textContent,
);
const printed = rows();
check(
  "only a screen of cards is drawn",
  printed > 1 && printed <= state.shown,
  `drew ${printed} of ${state.shown}`,
);

// A keystroke: the module debounces, so wait past it.
byId.get("query").value = "firefox";
byId.get("query").dispatch("input");
await settle(400);

check("the search found the program", /firefox/i.test(results.innerHTML), status.textContent);
check("the search narrowed the list", rows() < printed, `drew ${rows()} after ${printed}`);
check(
  "the status line answers",
  /result|Nothing/i.test(status.textContent),
  status.textContent,
);
check(
  "the address bar carries the query",
  window.pushed.some((url) => url.includes("q=firefox")),
  JSON.stringify(window.pushed),
);
check(
  "the shelves step aside for a search",
  byId.get("shelves").classList.contains("hidden"),
  byId.get("shelves").className,
);

// A chip click filters without a reload, and the page says which chip is in force.
chips[1].dispatch("click");
await settle(400);
check("a chip is marked as chosen", chips[1].classList.contains("chosen"), chips[1].className);
check("the other chip is not", !chips[0].classList.contains("chosen"), chips[0].className);

// Clearing the query and then taking the `All applications` chip puts the shelves back:
// they answer "what should I look at", and a person who has asked to see everything
// again is asking that question.
byId.get("query").value = "";
byId.get("query").dispatch("input");
await settle(400);
chips[2].dispatch("click");
await settle(400);
check(
  "an erased search brings the shelves back",
  !byId.get("shelves").classList.contains("hidden"),
  byId.get("shelves").className,
);
check(
  "the filter chips are off and the whole list is the one in force",
  !chips[0].classList.contains("chosen") &&
    !chips[1].classList.contains("chosen") &&
    chips[2].classList.contains("chosen"),
  chips.map((chip) => chip.className).join(" | "),
);

// Show all packages: the whole catalogue arrives, so the list becomes a list - a shared
// library is not a program a person chooses, and a card would promise one.
byId.get("show-all").dispatch("click");
await settle(2000);
check(
  "every package was fetched",
  fetched.includes(state.all.split("/").pop()),
  `fetched ${fetched}`,
);
check(
  "the same list is drawn as rows once it is everything",
  results.innerHTML.includes('class="row-link"') && results.classList.contains("rows"),
  `${results.className}: ${results.innerHTML.slice(0, 160)}`,
);
check(
  "a row says what it costs and where it is from",
  /to download/.test(results.innerHTML) || /version /.test(results.innerHTML),
  results.innerHTML.slice(0, 200),
);

for (const failure of failures) console.error(`failed: ${failure}`);
process.exit(failures.length === 0 ? 0 : 1);
