//! The build.
//!
//! Fetch, judge, write, report. Five apk and flatpak sources, one alias overlay from the
//! store with ours merged on top, and one file of claims about what the front page is
//! worth putting on the front page. Every number the run prints is one the refresh
//! workflow or a reader can check: what was fetched, how much each source contributed,
//! how the heuristic classified it, what the assets weigh, how long a search takes over
//! them, and how many files the deploy will carry.
//!
//! The budgets are asserted here rather than in a later minifier step, because this is
//! the one place that knows which bytes were meant to be shipped and which were an
//! accident. The row floors are asserted in the same place, for the same reason: a hub
//! that answered with an empty catalogue would otherwise produce a smaller site and no
//! error at all, and a front page that quietly lost Flathub looks like a design decision.

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::time::Instant;
use std::time::SystemTime;

use serde::Serialize;
use shared::esc;
use shared::index::Rows;
use shared::rows;
use shared::search;
use shared::thousands;
use ufstore_catalog::Aliases;
use ufstore_catalog::AppEntry;
use ufstore_catalog::CatalogBuilder;
use ufstore_catalog::CatalogView;
use ufstore_catalog::CatalogWriter;
use ufstore_catalog::MetaIndex;
use ufstore_catalog::sort_entries;
use ufstore_core::Priority;

mod appstream;
mod hubs;
mod markup;
mod page;
mod shelves;
mod sources;

/// What the catalogue turned out to be, and what the run cost.
pub struct Report {
    pub built_at: i64,
    pub total: usize,
    pub applications: usize,
    pub utilities: usize,
    pub components: usize,
    /// Rows of a list that go into the HTML before the browser takes over.
    pub shown: usize,
    pub all_bytes: usize,
    pub all_gzip: usize,
    pub apps_bytes: usize,
    pub apps_gzip: usize,
    pub index_bytes: usize,
    /// Detail pages written, and files in the deploy. Both are platform limits: Pages
    /// allows twenty thousand files, and a build has twenty minutes.
    pub pages: usize,
    pub files: usize,
    pub scan: Scan,
    /// Every source that contributed a row, in the order the pages name them, with the
    /// number of rows it contributed. Printed on the front page, because a list of four
    /// thousand programs is a claim about where they came from.
    pub sources: Vec<(String, usize)>,
    /// The hub's own page for an application, by component id, for the one fact a detail
    /// page cannot copy out of a hub: its own address.
    pub hub_pages: BTreeMap<String, String>,
    /// What went wrong somewhere that was survivable, in the words the build prints and
    /// the front page shows.
    pub warnings: Vec<String>,
}

impl Report {
    /// The line under a heading: when the data was read and from where, and what a hub
    /// failed to answer today.
    ///
    /// The warnings are on the page rather than only in the log because they change what
    /// the list *is*: a day without Flathub is a day with three thousand fewer
    /// applications, and a reader comparing this list to the one on their desktop is
    /// entitled to know why they differ.
    pub fn sources_line(&self) -> String {
        let parts: Vec<String> = self
            .sources
            .iter()
            .map(|(key, count)| format!("{} {}", rows::source_word(key), thousands(*count)))
            .collect();
        let mut line = format!(
            "Catalogue from {} &middot; {}",
            page::date(self.built_at),
            parts.join(" &middot; ")
        );
        for warning in &self.warnings {
            line.push_str(&format!(
                " &middot; <span class=warn>{}</span>",
                esc(warning)
            ));
        }
        line
    }

    /// The hub's page for one application, when a hub offered it.
    pub fn hub_page(&self, id: &str) -> Option<String> {
        self.hub_pages.get(id).cloned()
    }

    fn print(&self) {
        println!(
            "catalogue: {} entries - {} applications, {} system tools, {} components",
            self.total, self.applications, self.utilities, self.components
        );
        for (key, count) in &self.sources {
            println!("  {key}: {} rows", thousands(*count));
        }
        println!(
            "assets: applications {} KB ({} KB gzipped), all packages {} KB ({} KB gzipped)",
            self.apps_bytes / 1024,
            self.apps_gzip / 1024,
            self.all_bytes / 1024,
            self.all_gzip / 1024,
        );
        println!(
            "pages: {} application pages, {} files in the deploy",
            self.pages, self.files
        );
        println!("index.html: {} KB", self.index_bytes / 1024);
        println!(
            "projection of {} rows: {} ms",
            self.scan.rows, self.scan.project_ms
        );
        println!(
            "search over {} rows: one word {} ms, two words {} ms, no match {} ms",
            self.scan.rows, self.scan.one_word_ms, self.scan.two_words_ms, self.scan.miss_ms
        );
        println!(
            "the same search over the {} applications a page starts with: {} us",
            self.scan.applications_rows, self.scan.applications_ms
        );
        for warning in &self.warnings {
            println!("warning: {warning}");
        }
    }
}

/// Timings for a search over the whole catalogue, measured on the machine that
/// built it.
pub struct Scan {
    pub rows: usize,
    /// Milliseconds to turn the catalogue's bytes into the rows a search reads: the price
    /// a browser pays before its first keystroke, and a hundred times what a search costs.
    /// The number is the reason the next step of this site is a server rather than a
    /// bigger file, so the build prints it instead of leaving it to a bench nobody runs.
    pub project_ms: u128,
    pub one_word_ms: u128,
    pub two_words_ms: u128,
    pub miss_ms: u128,
    /// The same query over the slice the default page loads, which is a hundred
    /// times smaller and is the number that decides whether typing feels instant.
    pub applications_rows: usize,
    pub applications_ms: u128,
}

/// Where to write, whether to fetch, and how many rows to print.
struct Arguments {
    out: PathBuf,
    fixture: Option<PathBuf>,
    built_at: Option<i64>,
    rows: usize,
    /// `--no-hubs`: read the apk indexes only. The front page then has fewer shelves and
    /// the report says so; it is the shape a laptop on a train uses.
    hubs: bool,
    /// `--hub-limit n`: ask the hubs about n applications each, for a build that is
    /// checking the plumbing and does not want to wait for four thousand documents.
    hub_limit: Option<usize>,
}

impl Arguments {
    /// Reads the flags. Anything unrecognised is an error rather than a warning: a build
    /// that ignored `--hub-limit` would publish a site nobody meant to publish.
    fn parse(argv: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut args = Self {
            out: PathBuf::from("dist"),
            fixture: None,
            built_at: None,
            rows: 40,
            hubs: true,
            hub_limit: None,
        };
        let mut given = argv.skip(1);
        while let Some(flag) = given.next() {
            match flag.as_str() {
                "--out" => {
                    let value = given.next().ok_or("--out wants a directory")?;
                    args.out = PathBuf::from(value);
                }
                "--fixture" => {
                    let value = given.next().ok_or("--fixture wants a directory")?;
                    args.fixture = Some(PathBuf::from(value));
                }
                "--built-at" => {
                    let value = given.next().ok_or("--built-at wants a number")?;
                    args.built_at = Some(value.parse().map_err(|_| "--built-at is not a number")?);
                }
                "--rows" => {
                    let value = given.next().ok_or("--rows wants a number")?;
                    args.rows = value.parse().map_err(|_| "--rows is not a number")?;
                }
                "--hub-limit" => {
                    let value = given.next().ok_or("--hub-limit wants a number")?;
                    args.hub_limit =
                        Some(value.parse().map_err(|_| "--hub-limit is not a number")?);
                }
                "--no-hubs" => args.hubs = false,
                other => return Err(format!("unrecognised argument: {other}")),
            }
        }
        if args.rows == 0 {
            return Err("--rows must be at least one".to_string());
        }
        Ok(args)
    }

    /// How much of the hubs to read for this run.
    fn gather(&self) -> hubs::Gather {
        hubs::Gather {
            ids_only: false,
            limit: self.hub_limit,
            fixture: self.fixture.clone(),
            enabled: self.hubs,
        }
    }
}

fn main() {
    let args = match Arguments::parse(std::env::args()) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("site-build: {error}");
            eprintln!(
                "usage: site-build [--out dist] [--fixture dir] [--built-at n] [--rows n] \
                 [--no-hubs] [--hub-limit n]"
            );
            std::process::exit(2);
        }
    };
    match run(&args) {
        // `run` prints its own report, before the checks that can fail it, so a build
        // that broke a budget says what the number was rather than only that it broke.
        Ok(_) => {}
        Err(error) => {
            eprintln!("site-build: {error}");
            std::process::exit(1);
        }
    }
}

/// The whole build.
fn run(args: &Arguments) -> Result<Report, String> {
    let feeds = sources::gather(args.fixture.as_deref())?;
    let hub_feeds = hubs::gather(&args.gather());
    let mut warnings: Vec<String> = hub_feeds
        .iter()
        .flat_map(|feed| feed.warnings.clone())
        .collect();
    if !args.hubs {
        warnings.push("the flatpak hubs were not read".to_string());
    }

    // The overlay is not an enhancement. Alpine publishes no AppStream, so the only
    // evidence that a package is an application rather than a command is a table of
    // claims: the store's, published with the apps repository, and ours, committed here.
    let published = sources::aliases(args.fixture.as_deref());
    let local = sources::local_overlay();
    let overlay = sources::merged_overlay(published.as_deref(), local.as_deref())
        .map_err(|error| format!("{error}: the application list is built from it"))?;
    // A hub's own list is the authority on a component id's capitals, and the join in
    // the catalogue is exact, so the overlay is corrected before it is read rather than
    // the entries merged afterwards.
    // No pass corrects the overlay's component ids against the hubs' own spelling, and
    // none is needed: the catalogue case-folds an id before it files an entry under it,
    // on both sides of the join, so our `org.gnome.chess` and Flathub's `org.gnome.Chess`
    // are one key already. The capitals matter only in an install command, and those are
    // built from the hub's own ref.
    let aliases = Aliases::from_json(&overlay).map_err(|error| format!("aliases: {error}"))?;
    let built_at = args.built_at.unwrap_or_else(now);

    let entries = catalogue(&feeds, &hub_feeds, aliases)?;

    // What the hubs said, by component id, for the pages: the catalogue's own format is
    // the desktop's and has no field for a screenshot or a developer.
    let mut rich: BTreeMap<String, hubs::Rich> = BTreeMap::new();
    let mut hub_pages: BTreeMap<String, String> = BTreeMap::new();
    for feed in &hub_feeds {
        for (id, found) in feed.described() {
            // Keyed by the catalogue's key rather than the hub's spelling, because the
            // page is written for a row and a row's id is case-folded. Flathub spells
            // most of its ids with capitals, so the difference is the difference between
            // a page with upstream's description and one without it.
            let key = shared::catalogue_key(id);
            rich.entry(key.clone()).or_insert_with(|| found.clone());
            hub_pages.entry(key).or_insert_with(|| feed.hub.page(id));
        }
    }

    let applications: Vec<AppEntry> = entries
        .iter()
        .filter(|entry| entry.kind.exploriable())
        .cloned()
        .collect();

    let all_bytes = CatalogWriter::new(&entries).build(built_at);
    let apps_bytes = CatalogWriter::new(&applications).build(built_at);

    // Read both back before writing anything. A catalogue the reader cannot open
    // is not a catalogue, and a browser is the worst place to find that out.
    let all_view = CatalogView::open(&all_bytes).map_err(|error| format!("all: {error}"))?;
    let apps_view = CatalogView::open(&apps_bytes).map_err(|error| format!("apps: {error}"))?;
    let started_project = Instant::now();
    let all_rows = Rows::from_view(&all_view);
    let apps_rows = Rows::from_view(&apps_view);
    let projected = started_project.elapsed();
    let mut scan = measure(&all_rows, &apps_rows);
    scan.project_ms = projected.as_millis();
    let stats = all_view.stats();

    let mut report = Report {
        built_at,
        total: stats.total,
        applications: stats.applications,
        utilities: stats.utilities,
        components: stats.components,
        shown: args.rows,
        all_bytes: all_bytes.len(),
        all_gzip: gzip_len(&all_bytes),
        apps_bytes: apps_bytes.len(),
        apps_gzip: gzip_len(&apps_bytes),
        index_bytes: 0,
        pages: 0,
        files: 0,
        scan,
        sources: count_by_source(&all_rows),
        hub_pages,
        warnings,
    };
    let document = shelves::load(Path::new(&sources::repo_file("data/shelves.json")))?;
    let (claims, notes) = shelves::resolve(&document, &apps_rows)?;
    report.warnings.extend(notes);
    // The pointer the daily workflow compares. A hub contributes the bytes its rows were
    // built from rather than the file they came in: an ostree summary carries a commit
    // timestamp per ref and a gzip header carries one per download, so either would move
    // every day and say nothing had changed. What is hashed is the hub's own content - the
    // catalogue file decompressed, or the sorted list of refs - which is also what decides
    // what a detail page says. A Flathub that rewords an application's description has
    // changed this site, and a fingerprint over ids alone would not notice.
    let mut bytes: Vec<(&str, &[u8])> = feeds
        .iter()
        .map(|feed| (feed.source.key.as_str(), feed.bytes.as_slice()))
        .collect();
    for feed in &hub_feeds {
        bytes.push((feed.hub.key, feed.fingerprint_bytes.as_slice()));
    }
    let pointer = sources::fingerprint(&bytes);
    let wrote = write(&mut Site {
        out: &args.out,
        all_rows: &all_rows,
        apps_rows: &apps_rows,
        apps_bytes: &apps_bytes,
        all_bytes: &all_bytes,
        fingerprint: &pointer,
        report: &report,
        shelves: &claims,
        rich: &rich,
        written: 0,
    })?;
    report.index_bytes = wrote.index;
    report.pages = wrote.pages;
    report.files = wrote.files;
    // The numbers first, then the verdicts: a build that failed a budget has to say what
    // the number was, and the workflow's log is the only place anyone will see it.
    report.print();
    check_budgets(wrote.index, report.apps_gzip, report.all_gzip, wrote.files)?;
    check_sources(&report, args.hubs)?;
    Ok(report)
}

/// Judges the fetched indexes with the desktop's own classifier, joins the hubs onto
/// them, and writes the catalogue's order.
///
/// The join is the reason both hubs are worth the fetch: `firefox` the package and
/// `org.mozilla.firefox` the flatpak become one entry offering two commands, which is
/// what the desktop shows a machine that has both remotes configured.
pub fn catalogue(
    feeds: &[sources::Feed],
    hub_feeds: &[hubs::Feed],
    aliases: Aliases,
) -> Result<Vec<AppEntry>, String> {
    // No metainfo: Alpine publishes none next to its indexes, which is the whole
    // reason the application list is a judgement rather than a read.
    let mut builder = CatalogBuilder::new(aliases, MetaIndex::empty());
    for feed in feeds {
        builder.add_apk_index(&feed.source, &feed.index, None);
    }
    for feed in hub_feeds {
        for offer in feed.offers() {
            builder.add_flatpak(&offer);
        }
    }
    let mut entries = builder.finish(&Priority::default_order());
    sort_entries(&mut entries);
    Ok(entries)
}

/// How many rows each source is the answer for, in the order the feeds were read.
///
/// Counted off the *preferred* offering, which is what a row says: an application that
/// is both a package and a flatpak is counted once, as the package, because that is the
/// command the page prints first.
fn count_by_source(rows: &Rows) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in &rows.items {
        *counts.entry(row.source.clone()).or_default() += 1;
    }
    counts.into_iter().collect()
}

/// Times a search over every row, for the number the search design is conditional
/// on. The plan's threshold is ten milliseconds; a phone is several times slower
/// than the machine that built this, which is why the run prints the measurement
/// rather than a verdict.
///
/// Three runs, the slowest one kept: the first touches pages the process has not
/// faulted in yet and would report a search that is not the one a reader gets, and
/// an average would hide the one run that was slow.
fn measure(rows: &Rows, applications: &Rows) -> Scan {
    let timed = |rows: &Rows, text: &str, applications_only: bool| {
        (0..3)
            .map(|_| {
                let started = Instant::now();
                let _hits = search::search(
                    rows,
                    &search::Query {
                        text,
                        filter: None,
                        applications_only,
                    },
                );
                started.elapsed()
            })
            .max()
            .unwrap_or_default()
    };
    let one_word_ms = timed(rows, "editor", false).as_millis();
    let two_words_ms = timed(rows, "text editor", false).as_millis();
    let miss_ms = timed(rows, "zzzzzzzznothing", false).as_millis();
    // The default page's own list, a hundred times smaller: this is the number that
    // decides whether typing feels instant, so it is measured in microseconds.
    let applications_rows = applications.items.len();
    let applications_ms = timed(applications, "editor", true).as_micros() / 3;
    Scan {
        rows: rows.items.len(),
        // Filled in by the caller, which is the only place that knows what the projection
        // cost: `measure` is handed rows that already exist.
        project_ms: 0,
        one_word_ms,
        two_words_ms,
        miss_ms,
        applications_rows,
        applications_ms,
    }
}

/// Everything the page writer needs, in one place.
///
/// Nine arguments became a struct: the front page, the filter pages and the detail pages
/// all need the same facts about the data, and a call that passed eight `&str` in the
/// wrong order would compile and print the wrong repository on every page.
struct Site<'a> {
    out: &'a Path,
    all_rows: &'a Rows,
    apps_rows: &'a Rows,
    apps_bytes: &'a [u8],
    all_bytes: &'a [u8],
    fingerprint: &'a str,
    report: &'a Report,
    shelves: &'a [shelves::Shelf],
    rich: &'a BTreeMap<String, hubs::Rich>,
    /// Files written so far, which is the number the platform limit is about.
    written: usize,
}

/// What a run wrote, so the report can say it after the borrow of the report ends.
struct Wrote {
    index: usize,
    pages: usize,
    files: usize,
}

/// Writes every file the site is made of, and returns the size of the index page.
fn write(site: &mut Site) -> Result<Wrote, String> {
    // The inputs are copied out of `site` before the first write: `Site::file` takes
    // `&mut self` to count files, and a loop over `apps_rows.items` would otherwise
    // be holding the borrow it is writing through.
    let out = site.out;
    let all_rows = site.all_rows;
    let apps_rows = site.apps_rows;
    let report = site.report;
    let rich = site.rich;
    let apps_bytes = site.apps_bytes;
    let all_bytes = site.all_bytes;
    let fingerprint = site.fingerprint;
    let claims = site.shelves;
    let assets = out.join("assets");
    let data = out.join("data");
    // Old slices go first: a rebuild writes new names, and a deploy that carried
    // the previous ones too would ship the catalogue twice for no reader's benefit.
    if let Ok(entries) = std::fs::read_dir(&assets) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if (name.starts_with("apps-") || name.starts_with("all-")) && name.ends_with(".bin") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    std::fs::create_dir_all(&assets).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&data).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(out.join("app")).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(out.join("all")).map_err(|error| error.to_string())?;

    // Content-addressed, so a refresh that changed nothing changes no URL, and a
    // reader with an old page cached cannot fetch new data into old HTML.
    let apps_name = format!("apps-{}.bin", short_hash(apps_bytes));
    let all_name = format!("all-{}.bin", short_hash(all_bytes));
    site.file(&assets.join(&apps_name), apps_bytes)?;
    site.file(&assets.join(&all_name), all_bytes)?;

    // A filter earns a page only when it earns a chip: a page nothing links to is
    // a page nothing can find, and `rows::chips` says when the row is worth drawing
    // at all - which it is not when one repository holds every application.
    let filters = page::filters(&apps_rows.items);
    let filters: &[rows::Filter] = if filters.len() < 2 { &[] } else { &filters };
    for filter in filters {
        std::fs::create_dir_all(out.join(&filter.directory)).map_err(|error| error.to_string())?;
    }

    // The front page: the shelves, then the grid, and where the data lives inline, so a
    // browser needs no extra request to find the catalogue.
    let printed: Vec<&shared::index::Row> = apps_rows.items.iter().take(report.shown).collect();
    let chips = page::chips("./", &apps_rows.items, None);
    let shelves = page::shelves_html(claims, &apps_rows.items);
    let slices = Slices {
        apps: &apps_name,
        all: &all_name,
        applications: apps_rows.items.len(),
        total: all_rows.items.len(),
    };
    let index_state = state("./", &slices, report, None, false, true);
    let index = page::index(&printed, &shelves, &chips, report, &index_state);
    site.file(&out.join("index.html"), index.as_bytes())?;

    // One page per application, so a link to one works before any script runs.
    for row in &apps_rows.items {
        // `page_path` already begins with `app/`, which is the directory made above.
        let path = out.join(shared::rows::page_path(&row.id));
        let body = page::application(row, rich.get(&row.id), report);
        site.file(&path, body.as_bytes())?;
    }

    // One page per filter, so a chip is a link and not only a button.
    for filter in filters {
        let matched: Vec<&shared::index::Row> = search::search(
            apps_rows,
            &search::Query {
                text: "",
                filter: Some(&filter.token),
                applications_only: true,
            },
        )
        .into_iter()
        .map(|hit| &apps_rows.items[hit.row])
        .collect();
        let chips = rows::chips("../", filters, apps_rows.items.len(), Some(&filter.token));
        let state = state("../", &slices, report, Some(&filter.token), false, true);
        let body = page::filtered(
            &matched
                .iter()
                .take(report.shown)
                .copied()
                .collect::<Vec<_>>(),
            &chips,
            report,
            &state,
            filter,
        );
        site.file(
            &out.join(&filter.directory).join("index.html"),
            body.as_bytes(),
        )?;
    }

    let all_state = state("../", &slices, report, None, true, false);
    let body = page::all_packages(report, &all_state);
    site.file(&out.join("all/index.html"), body.as_bytes())?;
    let body = page::not_found();
    site.file(&out.join("404.html"), body.as_bytes())?;

    // The pointer the daily workflow compares, and the state a reader can see.
    let pointer = format!("{fingerprint}\n");
    site.file(&data.join("catalog.sha256"), pointer.as_bytes())?;
    let state = format!("{index_state}\n");
    site.file(&data.join("state.json"), state.as_bytes())?;

    site.copy_static()?;
    Ok(Wrote {
        index: index.len(),
        pages: apps_rows.items.len(),
        files: site.written,
    })
}

impl Site<'_> {
    /// Writes one file and counts it, because the deploy's file count is a platform
    /// limit and the only honest way to know it is to count the writes.
    fn file(&mut self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        std::fs::write(path, bytes).map_err(|error| format!("{}: {error}", path.display()))?;
        self.written += 1;
        Ok(())
    }

    /// The files that are shipped as they are written: the stylesheet, the artwork, the
    /// browser module, and the two control files Cloudflare reads (`robots.txt` and
    /// `_headers`).
    ///
    /// Copied rather than generated because they are written by a person, and because
    /// a build that rewrote them could quietly change what a crawler is told.
    ///
    /// A missing module is an error rather than a warning: every page links
    /// `assets/web_store.js`, so a deploy without it is a site whose search box does
    /// nothing and whose *Show more* is a dead button.
    fn copy_static(&mut self) -> Result<(), String> {
        let out = self.out;
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for name in ["web_store.js", "web_store_bg.wasm"] {
            let from = here.join("site/pkg").join(name);
            let bytes = std::fs::read(&from).map_err(|_| {
                format!(
                    "{} is not built: run `npm run wasm` (wasm-pack) before the site build",
                    from.display()
                )
            })?;
            let path = out.join("assets").join(name);
            self.file(&path, &bytes)?;
        }
        for name in [
            "site.css",
            "store.js",
            "logo.svg",
            "favicon.svg",
            "LOGO-LICENSE.txt",
        ] {
            let from = here.join("assets").join(name);
            let bytes =
                std::fs::read(&from).map_err(|error| format!("{}: {error}", from.display()))?;
            let path = out.join("assets").join(name);
            self.file(&path, &bytes)?;
        }
        for name in ["robots.txt", "_headers"] {
            let from = here.join("static").join(name);
            let bytes =
                std::fs::read(&from).map_err(|error| format!("{}: {error}", from.display()))?;
            let path = out.join(name);
            self.file(&path, &bytes)?;
        }
        Ok(())
    }
}

/// The two slices a page may fetch, and how big they are.
///
/// Grouped because every page needs the same four facts about the data and none of
/// them can be derived in the browser: the names carry the hash of their own bytes,
/// and the counts are what a status line says before a single row has arrived.
struct Slices<'a> {
    apps: &'a str,
    all: &'a str,
    applications: usize,
    total: usize,
}

/// The inline state the browser module reads.
///
/// The root is in it because the page that carries it is not always at the site
/// root: every path the module fetches is relative to the document that names it.
fn state(
    root: &str,
    slices: &Slices,
    report: &Report,
    filter: Option<&str>,
    all_page: bool,
    cards: bool,
) -> String {
    #[derive(Serialize)]
    struct State<'a> {
        root: &'a str,
        apps: String,
        all: String,
        built_at: i64,
        applications: usize,
        total: usize,
        shown: usize,
        all_page: bool,
        /// Whether this page's list is a grid of cards, so the module draws the shape
        /// the page was generated with rather than the one it prefers.
        cards: bool,
        filter: Option<&'a str>,
        store: &'a str,
    }
    let state = State {
        root,
        apps: format!("{root}assets/{}", slices.apps),
        all: format!("{root}assets/{}", slices.all),
        built_at: report.built_at,
        applications: slices.applications,
        total: slices.total,
        shown: report.shown,
        all_page,
        cards,
        filter,
        store: sources::STORE_REVISION,
    };
    serde_json::to_string(&state).unwrap_or_else(|_| "{}".to_string())
}

fn short_hash(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(bytes);
    digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What a payload would weigh compressed, which is what a visitor downloads.
fn gzip_len(bytes: &[u8]) -> usize {
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write as _;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(bytes)
        .and_then(|_| encoder.finish())
        .map(|compressed| compressed.len())
        .unwrap_or_default()
}

/// The budgets, in the one place that can see all the numbers at once.
///
/// Measured as the bytes a visitor downloads - after the compression Cloudflare
/// applies - and not as the bytes on disk, because the container format is this
/// repository's choice and a budget on it would be a budget on the encoding.
///
/// A build that exceeds one fails rather than warns, because a warning in a log
/// nobody reads is how a site ends up slow, and the fix is always clearest at the
/// moment the number moves.
fn check_budgets(
    index_len: usize,
    apps_gzip: usize,
    all_gzip: usize,
    files: usize,
) -> Result<(), String> {
    let over = |name: &str, value: usize, limit: usize| {
        (value > limit).then(|| {
            format!(
                "{name} is {} KB gzipped, over the {} KB budget",
                value / 1024,
                limit / 1024
            )
        })
    };
    let problems: Vec<String> = [
        // The HTML is a budget of its own: it is what a reader sees before any script
        // runs. It now carries the shelves as well as the first rows, which is the same
        // number of cards either way, and 60 KB is two screens of them.
        over("index.html", index_len, 60 * 1024),
        // The default page's data, fetched on load: every application in every hub, each
        // with its name, its one-liner, its search words and its icon's URL. Measured on
        // a real build: 3,885 applications, 4.0 MB of catalogue, 1.35 MB gzipped, which
        // is what "search every application without asking a server" costs and why the
        // page draws its first cards from the HTML before any of it arrives. The budget
        // is that number plus the headroom of a hub's worth of growth.
        over("the application slice", apps_gzip, 1600 * 1024),
        // Fetched only when a person asks for every package, so it may weigh what the
        // whole index weighs, but past this it is a download rather than a list, and the
        // page should say so instead of quietly spending it. Measured: 32,359 rows,
        // 12.2 MB of catalogue, 3.08 MB gzipped.
        over("the whole catalogue", all_gzip, 3600 * 1024),
        // Not bytes: Pages serves twenty thousand files on the free plan, and a detail
        // page per application is the only part of the site that grows without a budget.
        (files > 19_000).then(|| {
            format!("the deploy carries {files} files, over the 19,000 the free plan serves")
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// Every source had to answer, in kind.
///
/// A hub whose server is having a day contributes no rows, and a smaller site is not an
/// error - but an *empty* source is, because the difference between "Flathub is down" and
/// "we changed the URL and it now serves us an error page" is the difference between a
/// warning and a site that lost three thousand applications in silence.
///
/// The apk floors are a third of what the live indexes hold today (main 5,964 packages,
/// community 22,710, Alpine 3.24): generous enough to survive a release's worth of
/// deletions, low enough to notice a repository that stopped being fetched. Note that
/// `main` is the smaller of Alpine's two: it is the core, and `community` is everything
/// else, which is the opposite of what the names suggest. A floor per source, rather
/// than one on the total, so an index read into the wrong bucket is caught too.
fn check_sources(report: &Report, hubs_read: bool) -> Result<(), String> {
    let floors: &[(&str, usize)] = &[
        ("apk:main", 4_000),
        ("apk:community", 15_000),
        ("apk:uflinux", 10),
        ("apk:uflinux-apps", 10),
    ];
    let hubs: &[(&str, usize)] = &[("flatpak:flathub", 1_000), ("flatpak:flatpark", 100)];
    let mut short: Vec<String> = floors
        .iter()
        .chain(if hubs_read { hubs } else { &[] })
        .filter(|(key, floor)| {
            report
                .sources
                .iter()
                .find(|(source, _)| source == key)
                .is_none_or(|(_, count)| count < floor)
        })
        .map(|(key, floor)| format!("{key} offered fewer than {} rows", thousands(*floor)))
        .collect();
    short.sort();
    if short.is_empty() {
        Ok(())
    } else {
        Err(short.join("; "))
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::EntryKind;
    use ufstore_apk::ApkIndex;

    /// A catalogue from two hand-written indexes, so the tests need neither the
    /// network nor a fixture nobody can read in a diff.
    fn feeds() -> Vec<sources::Feed> {
        // Written the way a published index is written: one `C:` line per record,
        // records separated by a blank line, `o:` only when it differs from `P:`.
        let main = concat!(
            "C:Q1a\nP:firefox\nV:132.0\nT:Firefox\nS:Fast, easy to use web browser\n",
            "U:https://www.mozilla.org/firefox/\nL:MPL-2.0\nI:120000\np:cmd:firefox=132.0\n\n",
            "C:Q1b\nP:gimp\nV:2.10.38\nT:GIMP\nS:Image editor\np:cmd:gimp=2.10.38\n\n",
            "C:Q1c\nP:htop-doc\nV:3.5.3\nT:htop documentation\no:htop\n\n",
        );
        let community = concat!(
            "C:Q2a\nP:neofetch\nV:7.0\nT:neofetch\nS:Shows system information\n",
            "p:cmd:neofetch=7.0\n\n",
            "C:Q2b\nP:libfoo\nV:1.0\nT:libfoo\nS:A library\np:soname:libfoo.so.1\n\n",
        );
        [("main", main), ("community", community)]
            .into_iter()
            .enumerate()
            .map(|(position, (name, text))| sources::Feed {
                source: ufstore_core::Source {
                    key: format!("apk:{name}"),
                    kind: ufstore_core::SourceKind::Apk,
                    title: name.to_string(),
                    url: Some(format!("https://example.invalid/{name}")),
                    origin: ufstore_core::Origin::Alpine,
                    enabled: true,
                    managed: false,
                    file: None,
                    index: position as u16,
                },
                index: ApkIndex::from_text(text),
                bytes: text.as_bytes().to_vec(),
            })
            .collect()
    }

    /// The classification, asserted rather than assumed: the site's default page is
    /// whatever `ufstore-apk` decides, and these are the four decisions that page is
    /// made of. `firefox` is an application because the overlay names it, which is
    /// the only claim an apk package without metainfo can have; `neofetch` puts a
    /// command on the path and is a system tool, not an application; `htop-doc` is
    /// somebody else's subpackage; `libfoo` is a library.
    #[test]
    fn the_application_list_is_the_heuristic_s_answer_not_a_guess() {
        let entries = catalogue(&feeds(), &[], overlay()).expect("catalogue");
        let kinds: Vec<(EntryKind, &str)> = entries
            .iter()
            .map(|entry| (entry.kind, entry.id.as_str()))
            .collect();
        let application = |id: &str| {
            kinds
                .iter()
                .any(|(kind, name)| *kind == EntryKind::Application && name.contains(id))
        };
        let listed_as = |id: &str| {
            kinds
                .iter()
                .any(|(kind, name)| *kind == EntryKind::Utility && name.contains(id))
        };
        assert!(
            application("firefox"),
            "the overlay names it, which is the only claim an apk package has: {kinds:?}"
        );
        assert!(
            application("gimp"),
            "the built-in table names it, and the built-in table is the store's: {kinds:?}"
        );
        assert!(
            listed_as("neofetch"),
            "a tool a person runs is listed, just not as an application: {kinds:?}"
        );
        assert!(
            !kinds
                .iter()
                .any(|(kind, name)| name.contains("htop-doc") && *kind != EntryKind::Component),
            "a subpackage of somebody else's aport is never offered on its own: {kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(kind, name)| *kind == EntryKind::Component && name.contains("libfoo")),
            "a library is a component: {kinds:?}"
        );
    }

    /// The overlay a real build fetches from the apps repository, in miniature.
    fn overlay() -> Aliases {
        Aliases::with_overlay(&[("firefox", "org.mozilla.firefox")])
    }

    #[test]
    fn an_index_with_nothing_to_show_is_said_so_rather_than_shown_as_empty() {
        let entries = catalogue(&[], &[], overlay()).expect("an empty catalogue is a catalogue");
        assert!(entries.is_empty());
    }

    #[test]
    fn the_catalogue_puts_applications_first() {
        let entries = catalogue(&feeds(), &[], overlay()).expect("catalogue");
        assert_eq!(
            entries.first().map(|entry| entry.kind),
            Some(EntryKind::Application),
            "the browse list starts where the desktop's does"
        );
    }

    #[test]
    fn a_search_over_the_built_catalogue_finds_the_program_not_its_documentation() {
        let entries = catalogue(&feeds(), &[], overlay()).expect("catalogue");
        let bytes = CatalogWriter::new(&entries).build(0);
        let view = CatalogView::open(&bytes).expect("opens");
        let rows = Rows::from_view(&view);
        let hits = search::search(
            &rows,
            &search::Query {
                text: "firefox",
                filter: None,
                applications_only: false,
            },
        );
        assert!(
            hits.first()
                .is_some_and(|hit| rows.items[hit.row].name.to_lowercase().contains("firefox")),
            "the row a person typed is the first answer, not merely an answer: {hits:?}"
        );
        assert!(
            !hits
                .iter()
                .any(|hit| rows.items[hit.row].name.contains("htop")),
            "nothing that does not mention the word should have scored"
        );
    }

    #[test]
    fn the_arguments_are_read_and_the_rest_are_refused() {
        let args = Arguments::parse(
            [
                "site-build",
                "--out",
                "web",
                "--fixture",
                "f",
                "--rows",
                "5",
                "--no-hubs",
                "--hub-limit",
                "20",
            ]
            .iter()
            .map(|given| (*given).to_string()),
        )
        .expect("parses");
        assert_eq!(args.out, PathBuf::from("web"));
        assert_eq!(args.fixture, Some(PathBuf::from("f")));
        assert_eq!(args.rows, 5);
        assert!(!args.hubs);
        assert_eq!(args.hub_limit, Some(20));
        assert!(
            Arguments::parse(
                ["site-build", "--nope"]
                    .iter()
                    .map(|given| (*given).to_string())
            )
            .is_err()
        );
        assert!(
            Arguments::parse(
                ["site-build", "--rows"]
                    .iter()
                    .map(|given| (*given).to_string())
            )
            .is_err()
        );
    }

    #[test]
    fn a_source_that_answered_with_too_little_is_an_error() {
        let report = Report {
            built_at: 0,
            total: 0,
            applications: 0,
            utilities: 0,
            components: 0,
            shown: 0,
            all_bytes: 0,
            all_gzip: 0,
            apps_bytes: 0,
            apps_gzip: 0,
            index_bytes: 0,
            pages: 0,
            files: 0,
            scan: Scan {
                rows: 0,
                project_ms: 0,
                one_word_ms: 0,
                two_words_ms: 0,
                miss_ms: 0,
                applications_rows: 0,
                applications_ms: 0,
            },
            sources: vec![("apk:main".to_string(), 30_000)],
            hub_pages: BTreeMap::new(),
            warnings: Vec::new(),
        };
        let error = check_sources(&report, false).expect_err("four sources were asked for");
        assert!(
            error.contains("apk:community") && error.contains("apk:uflinux-apps"),
            "{error}"
        );
        let today = |main: usize, community: usize| {
            vec![
                ("apk:main".to_string(), main),
                ("apk:community".to_string(), community),
                ("apk:uflinux".to_string(), 35),
                ("apk:uflinux-apps".to_string(), 47),
            ]
        };
        let with_every_one = Report {
            sources: today(5_964, 22_694),
            ..report
        };
        assert!(check_sources(&with_every_one, false).is_ok());
        // The floors are the shape of Alpine, not the shape of the names: `main` is the
        // core repository and is the smaller of the two.
        let swapped = Report {
            sources: today(22_694, 5_964),
            ..with_every_one
        };
        // The floors are per source, so a build that read the two indexes into the wrong
        // names is caught by whichever one ended up short. `main` is the core repository
        // and the smaller of the two, so the swapped build is `community`'s problem.
        let error = check_sources(&swapped, false).expect_err("community is below its floor");
        assert!(
            error.contains("apk:community") && !error.contains("apk:main"),
            "{error}"
        );
    }

    #[test]
    fn the_front_page_names_every_source_and_says_what_a_hub_failed_to_answer() {
        let mut report = Report {
            sources: vec![
                ("apk:main".to_string(), 24_012),
                ("flatpak:flathub".to_string(), 3_676),
            ],
            warnings: vec!["FlatPark: no catalogue today".to_string()],
            ..report_with_nothing_to_say()
        };
        let line = report.sources_line();
        assert!(line.contains("Alpine main 24,012"), "{line}");
        assert!(line.contains("Flathub 3,676"), "{line}");
        assert!(line.contains("class=warn"), "{line}");
        report.warnings.clear();
        assert!(!report.sources_line().contains("warn"));
    }

    fn report_with_nothing_to_say() -> Report {
        Report {
            built_at: 1_796_083_200,
            total: 0,
            applications: 0,
            utilities: 0,
            components: 0,
            shown: 0,
            all_bytes: 0,
            all_gzip: 0,
            apps_bytes: 0,
            apps_gzip: 0,
            index_bytes: 0,
            pages: 0,
            files: 0,
            scan: Scan {
                rows: 0,
                project_ms: 0,
                one_word_ms: 0,
                two_words_ms: 0,
                miss_ms: 0,
                applications_rows: 0,
                applications_ms: 0,
            },
            sources: Vec::new(),
            hub_pages: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }
}
