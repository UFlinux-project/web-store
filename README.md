# UFLinux Software Store

The UFlinux software catalogue in a browser: [store.uflinux.org](https://store.uflinux.org/).
It shows what `uflinux-software` on the desktop shows - the same applications, in the same
order, described in the same words - and it is built from the same Rust crates, so a
sentence cannot differ between the two.

Nothing here is a download. A row names the package and the command that installs it,
because a browser cannot check what is already installed, and a page that offered an
install button it could not honour would be a promise the site does not keep.

## Layout

| Path | What it is |
| --- | --- |
| `shared/` | The rows, the ranking rules and the sentences. Compiled into the generator and into the WebAssembly module, which is why the two cannot disagree. |
| `build/` | `site-build`: reads Alpine's indexes, writes every page and both data files. |
| `site/` | The browser module: the list, redrawn under a keystroke. |
| `assets/`, `static/` | The stylesheets, the artwork, `robots.txt` and `_headers`. |
| `scripts/smoke.mjs` | Boots the built module against the built page in a DOM small enough to read. |

The catalogue itself comes from `ufstore-core`, `ufstore-apk` and `ufstore-catalog` in
[UFlinux-project/store](https://github.com/UFlinux-project/store), pinned to one revision
in `Cargo.toml` and repeated in `build/src/sources.rs`. When the store moves, both change;
the build prints the revision it used.

## Build and check locally

Node.js 22 (see `.node-version`) and Rust via `rustup`: `rust-toolchain.toml` selects the
stable channel and the `wasm32-unknown-unknown` target, so rustup installs the target on
the first cargo command.

```sh
npm ci
npm test          # cargo test, then a build, then the module against the page
npm run build     # wasm-pack, then site-build into dist/
npm run serve     # http://localhost:8080
```

The build needs HTTPS access to Alpine's `main` and `community` indexes for `x86_64`, and
to the applications overlay in this repository. It prints what it did:

```
catalogue: 28663 entries - 248 applications, 4236 system tools, 24179 components
assets: applications 96 KB (27 KB gzipped), all packages 8415 KB (1787 KB gzipped)
index.html: 22 KB
search over 28663 rows: one word 2 ms, two words 1 ms, no match 1 ms
the same search over the 248 applications a page starts with: 18 us
catalogue from 1 December 2026
```

Those numbers are budgets, in `check_budgets`, and a build that exceeds one fails rather
than warns: 40 KB of HTML, 400 KB of gzipped applications, 3 MB of gzipped catalogue. The
timings are not a budget but they are the reason the search lives in the browser: a scan
of every row costs a few milliseconds, so there is no index to build, no index to keep
fresh, and nothing to invalidate when the catalogue changes.

## What the site is made of

- `index.html` - the applications, the first screen of them printed by the build, the rest
  one fetch away. This is the page a person lands on and it is complete without JavaScript.
- `app/<id>.html` - one page per application, with the install command.
- `category/<id>/` and `source/<key>/` - one page per chip, so a chip is a link that works
  before any script runs and can be pasted to somebody.
- `all/` - every package, fetched only when *Show all packages* is clicked.
- `assets/apps-<hash>.bin` and `assets/all-<hash>.bin` - the catalogue in the same binary
  format the desktop reads, named after its own bytes.
- `assets/web_store.js` and `assets/web_store_bg.wasm` - the module, and `assets/store.js`,
  the one line of JavaScript a person wrote that loads it: a file rather than an inline
  script, so the policy in `_headers` can name `'self'`.
- `data/catalog.sha256` - the fingerprint the refresh workflow compares against.

Search is a scan of the rows in memory, with the desktop's rules: a word in a name is
worth more than a word in a description, a prefix counts, a phrase counts for more than
its words, every typed word has to appear somewhere, and accents are not required to find
a name that has them. Alpine publishes no categories, so the chips are repositories; if a
future index does carry categories, they take their place with no change here.

## No indexing, no third party

`robots.txt` disallows everything, every page carries `noindex`, and `_headers` sends
`X-Robots-Tag` so the answer does not depend on the markup arriving. The site is a daily
copy of an index a search engine would rather read live.

Every URL the build emits is relative and there is no canonical link, so one artefact
works on a preview hostname, on `web-store.pages.dev`, and on `store.uflinux.org` without
being rebuilt. A page asks nothing of a third party: no font, no analytics, no CDN. The
only requests are for the site's own files, and `Content-Security-Policy` in
`_headers` says so in the same words: `default-src 'self'`, no `font-src`, `frame-ancestors
'none'`, and a `form-action` that allows exactly one destination - the package browser, which
is where the search box posts when there is no JavaScript to answer it here.

## Deploying

`.github/workflows/site.yml` builds, checks and publishes. Pages' own builder has no Rust,
so the artefact is made in Actions and uploaded with `wrangler pages deploy`.

| Secret | What it is |
| --- | --- |
| `CLOUDFLARE_API_TOKEN` | An API token with *Cloudflare Pages: Edit*. |
| `CLOUDFLARE_ACCOUNT_ID` | The account the `web-store` project lives in. |

In the Pages project, set **Build system** to *Direct upload* (nothing to build there),
add `store.uflinux.org` as a custom domain, and point DNS at Pages - the record must be a
proxied CNAME to `web-store.pages.dev`, which Cloudflare offers once the domain is added.

The workflow runs on a push to `main`, on every pull request (build and checks only), and
every day at 06:00 UTC. The daily run compares the catalogue it just built with the
fingerprint the live site publishes and publishes only when they differ. Run it by hand
with:

```sh
gh workflow run site.yml --repo UFlinux-project/web-store
```

A failed run leaves the last successful deployment serving the site, so a day when Alpine
is unreachable is a day with yesterday's list, and the page says which day it is.
