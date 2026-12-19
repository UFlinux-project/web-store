# UFLinux Software Store

Browse and discover UFlinux apps at [store.uflinux.org](https://store.uflinux.org/).
The English and Czech storefronts share the same application catalogue and search
ranking. Install opens the selected app in UFlinux Software, where installation
uses the system’s configured preferences.

## Layout

| Path | What it is |
| --- | --- |
| `shared/` | The rows, the ranking rules and the sentences. Compiled into the generator and into the WebAssembly module, which is why the two cannot disagree. |
| `build/` | `site-build`: reads Alpine's indexes, writes every page and the application catalogue. |
| `site/` | The browser module: the list, redrawn under a keystroke. |
| `data/` | The front page's shelves and our own claims about which package is which application. Committed, because both are claims a diff can argue with. |
| `assets/`, `static/` | The stylesheets, the artwork, `robots.txt` and `_headers`. |
| `scripts/build.sh` | The build, as Cloudflare's builder runs it: wasm-pack, then the generator. |
| `scripts/rust.sh` | Installs rustup under `target/` when the machine has no Rust. Pages' build image is such a machine. |
| `scripts/smoke.mjs` | Boots the built module against the built page in a DOM small enough to read. |

The catalogue itself comes from `ufstore-core`, `ufstore-apk` and `ufstore-catalog` in
[UFlinux-project/store](https://github.com/UFlinux-project/store), pinned to one revision
in `Cargo.toml` and repeated in `build/src/sources.rs`. When the store moves, both change;
the build prints the revision it used.

## Build and check locally

Node.js 22 (see `.node-version`). Rust is not required to be installed: `scripts/build.sh`
uses the cargo it finds, and installs rustup under `target/rust-bootstrap/` when there is
none, which is what lets Cloudflare's Rust-free build image publish this site.
`rust-toolchain.toml` selects the stable channel and the `wasm32-unknown-unknown` target,
so rustup installs the target on the first cargo command either way.

```sh
npm ci
npm test          # cargo test, then a build, then the module against the page
npm run build     # wasm-pack, then site-build into dist/
npm run serve     # http://localhost:8080
npm run clean     # dist/ and the wasm-pack output
```

The build needs HTTPS access to Alpine's `main`, `community` and `uflinux` indexes for
`x86_64`, to the applications overlay in this repository, and to the two flatpak hubs:
Flathub's catalogue file and FlatPark's ref list and pages. A hub that cannot be reached
warns rather than fails, and the page says which one. The build prints what it did:

```
catalogue: 32359 entries - 3885 applications, 4238 system tools, 24236 components
  apk:community: 22,694 rows
  apk:main: 5,964 rows
  apk:uflinux: 35 rows
  apk:uflinux-apps: 47 rows
  flatpak:flathub: 3,262 rows
  flatpak:flatpark: 357 rows
assets: applications 5151 KB (1651 KB gzipped, 1205 KB Brotli in 14159 ms)
pages: 3939 application pages, 8054 files in the deploy, written in 14436 ms (detail pages 156 ms)
index.html: 32 KB
projection of 32359 rows: 320 ms
search over 32359 rows: one word 4 ms, two words 1 ms, no match 1 ms
the same search over the 3885 applications a page starts with: 158 us
```

Those numbers are budgets, in `check_budgets`, and a build that exceeds one fails rather
than warns: 60 KB per home page, 1.6 MB of gzipped applications,
and 19,000 files. Each figure has today's measurement next to it in the source, because a
budget nobody measured is a number somebody typed. The timings are not a budget but they
are the reason the search lives in the browser: a scan of every row costs a few
milliseconds, so there is no index to build, no index to keep fresh, and nothing to
invalidate when the catalogue changes.

The two timings in the `assets:` and `pages:` lines are what this generator itself costs; everything
else in a run is a round trip to somebody else's server. The detail pages are written by one worker
per core (`write_application_pages`): both locales' ~7,900 pages cost 156 ms on thirty-two cores and
1,093 ms pinned to one, and the directory they all land in is made once instead of once per page.
What is left of the write phase is the catalogue's own encodings, and 14.2 s of that is Brotli at
quality 11 — measured by this binary over today's catalogue, quality 10 would cost 7.4 s and write
49 KB more, quality 9 1.1 s and 119 KB more. The build has twenty minutes and the reader has one
connection, so the seconds stay where they are cheap and the run prints what they were.

## What the site is made of

- `index.html` opens Discover. `apps/` browses the application catalogue, including
  through old bookmarks to `all/`.
- `category/<id>/` opens the category’s app list. Search from this page covers the full app catalogue.
- `app/<id>` shows app details, sources with confirmed architectures, and an Install link
  that opens the desktop store.
- `cs/` mirrors the storefront in Czech. The pages in both languages share
  `assets/apps-<hash>.bin`, one content-addressed application catalogue.
- The store shares its navbar with the website, docs, and package browser. Discover
  offers a *Show Packages instead* button beside its heading.
- `languages/` and `cs/languages/` list the two storefront languages. Switching
  languages keeps the current catalogue page and search query.
- `assets/store.js` loads the WebAssembly search module on listing pages. The htmx 4.0.1
  preload extension loads from cdnjs and fetches internal pages on mouseover.
- `data/catalog.sha256` - the fingerprint the refresh workflow compares against. It covers
  the apk indexes as fetched and each hub's own content - the catalogue file decompressed,
  or the sorted list of refs - so a hub that rewords an application counts as a change and a
  hub that merely re-compresses a file does not.

Search is a scan of the rows in memory, with the desktop's rules: a word in a name is
worth more than a word in a description, a prefix counts, a phrase counts for more than
its words, every typed word has to appear somewhere, and accents are not required to find
a name that has them. The sidebar categories come from upstream AppStream metadata.

## Where the hubs' words come from

Flathub publishes its whole AppStream catalogue as one 11 MB file, so the build reads that
one file rather than asking about four thousand applications one at a time - which is both
polite and the difference between a twenty-second build and one that runs out of the time
a deployment is allowed. FlatPark publishes a ref list and no metadata file, so the build reads app metadata and artwork URLs from its listing pages, eight at a time.

Both hub fetches warn rather than fail, and both are checked: a source that answers with
far fewer rows than it did yesterday is an error, because the difference between *Flathub
is having a day* and *we changed the URL* is the difference between a warning and a site
that lost three thousand applications in silence.

Pictures are hot-linked from the hubs' own image hosts rather than copied, with `loading=lazy` and
`referrerpolicy=no-referrer`, and a URL from any other host is dropped at build time: the
picture is worth less than the promise that these pages talk only to us and to those hosts.

## Indexing and external assets

`robots.txt` disallows everything, every page carries `noindex`, and `_headers` sends
`X-Robots-Tag` so the answer does not depend on the markup arriving. The site is a daily
copy of an index a search engine would rather read live.

The same build serves preview and production hostnames. The storefront hosts
Font Awesome Free locally and includes the font’s license in `assets/`. Ubuntu
loads from Google Fonts in weights 400, 500, and 700. The content policy also
allows the pinned htmx scripts from cdnjs and app artwork from `dl.flathub.org`
and `flatpark.org`.

## Deploying

Cloudflare's builder makes the published site, from this repository, the same way it makes
[pkgs.uflinux.org](https://pkgs.uflinux.org/). Its image has Node and no Rust, which is
what `scripts/rust.sh` is for: it installs rustup under `target/` on the first build and
nothing on every build after that. The build command is `npm run build` and the output
directory is `dist`, named in `wrangler.jsonc` so the setting is in the repository rather
than only in the dashboard.

| Setting | Value |
| --- | --- |
| Build command | `npm run build` |
| Build output directory | `dist` - from `wrangler.jsonc`, not from the form |
| Node | 22, from `.node-version` |
| Secret | `CLOUDFLARE_PAGES_DEPLOY_HOOK`, a deploy hook for the project |

Then add `store.uflinux.org` as a custom domain and point DNS at Pages: the record must be
a proxied CNAME to `web-store.pages.dev`, which Cloudflare offers once the domain is added.
The existing `store` A record has to go first, or the domain keeps resolving to an origin
that has never heard of this site.

`.github/workflows/site.yml` runs the checks - formatting, clippy on the host and on
`wasm32-unknown-unknown`, the tests, a full build, the smoke test - on a push to `main`, on
every pull request, and every day at 06:00 UTC. It does not upload anything: a push is a
change to code, and Pages builds that commit itself. Only the daily run has to ask for a
build, and only when it is worth one. It compares the catalogue it just built with the
fingerprint the live site publishes at `/data/catalog.sha256` and POSTs the deploy hook if
they differ, so an ordinary day with an ordinary Alpine is a workflow run that reads one
hash and finishes. Run it by hand with:

```sh
gh workflow run site.yml --repo UFlinux-project/web-store
```

A failed build leaves the last successful deployment serving the site, so a day when Alpine
is unreachable is a day with yesterday's list, and the page says which day it is.
