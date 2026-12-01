// The page's one line of JavaScript, written by a person rather than generated, so
// that every document can load a file instead of carrying an inline script and the
// Content-Security-Policy can name `'self'` for scripts.
//
// `wasm-pack --target web` writes a module that exports its own initialiser rather
// than running itself, and the catalogue path the module reads from the page is
// relative to the document. Both are satisfied by importing this file from the
// document and the wasm from here: the specifier below resolves against `assets/`, so
// a page in `category/org.gnome/` loads the same module as the one at the root.
import init from "./web_store.js";

await init();
