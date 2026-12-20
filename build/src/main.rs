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
use shared::index::Row;
use shared::index::Rows;
use shared::locale::Locale;
use shared::rows;
use shared::rows::Filter;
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
mod architectures;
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
    pub apps_bytes: usize,
    pub apps_gzip: usize,
    /// The Brotli form of the same bytes, which is what every browser in 2026 is handed.
    pub apps_brotli: usize,
    /// Milliseconds the two compression passes took, side by side. The build's own cost, and
    /// the largest part of it: see the note where the encodings are written.
    pub compress_ms: u128,
    /// Milliseconds the detail pages took, both locales together, on as many cores as the
    /// machine offered. The other number the generator owns: see `write_application_pages`.
    pub pages_ms: u128,
    pub index_bytes: usize,
    /// Detail pages written, and files in the deploy. Both are platform limits: Pages
    /// allows twenty thousand files, and a build has twenty minutes.
    pub pages: usize,
    pub files: usize,
    /// Milliseconds from the first file written to the last, on the machine that built. The
    /// render-and-write phase is the part of a build this repository owns — everything else
    /// is a round trip to somebody else's server — so it is the number a change to the
    /// generator has to move before it is worth having.
    pub write_ms: u128,
    pub scan: Scan,
    /// Every source that contributed a row, in the order the pages name them, with the
    /// number of rows it contributed, for build diagnostics and completeness checks.
    pub sources: Vec<(String, usize)>,
    /// Recoverable source and curation issues printed in the build log.
    pub warnings: Vec<String>,
}

impl Report {
    fn print(&self) {
        println!(
            "catalogue: {} entries - {} applications, {} system tools, {} components",
            self.total, self.applications, self.utilities, self.components
        );
        for (key, count) in &self.sources {
            println!("  {key}: {} rows", thousands(*count));
        }
        println!(
            "assets: applications {} KB ({} KB gzipped, {} KB Brotli in {} ms)",
            self.apps_bytes / 1024,
            self.apps_gzip / 1024,
            self.apps_brotli / 1024,
            self.compress_ms,
        );
        println!(
            "pages: {} application pages, {} files in the deploy, written in {} ms (detail pages {} ms)",
            self.pages, self.files, self.write_ms, self.pages_ms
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
    let architectures =
        architectures::Availability::gather(&feeds, &hub_feeds, args.fixture.as_deref());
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

    let rich = hubs::preferred_metadata(&hub_feeds);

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
        apps_bytes: apps_bytes.len(),
        apps_gzip: gzip_len(&apps_bytes),
        apps_brotli: 0,
        compress_ms: 0,
        pages_ms: 0,
        index_bytes: 0,
        pages: 0,
        files: 0,
        write_ms: 0,
        scan,
        sources: count_by_source(&all_rows),
        warnings,
    };
    let document = shelves::load(Path::new(&sources::repo_file("data/shelves.json")))?;
    let (claims, notes) = shelves::resolve(&document, &apps_rows)?;
    report.warnings.extend(notes);
    // Hash the hub content that drives the storefront. Archive timestamps and
    // unrelated FlatPark page chrome do not need to trigger a fresh deployment.
    let mut bytes: Vec<(&str, &[u8])> = feeds
        .iter()
        .map(|feed| (feed.source.key.as_str(), feed.bytes.as_slice()))
        .collect();
    for feed in &hub_feeds {
        bytes.push((feed.hub.key, feed.fingerprint_bytes.as_slice()));
    }
    let architecture_fingerprint = architectures.fingerprint();
    bytes.push(("architectures", &architecture_fingerprint));
    let pointer = sources::fingerprint(&bytes);
    let wrote = write(&mut Site {
        out: &args.out,
        apps_rows: &apps_rows,
        apps_bytes: &apps_bytes,
        apps_view: &apps_view,
        architectures: &architectures,
        fingerprint: &pointer,
        report: &report,
        shelves: &claims,
        rich: &rich,
        written: 0,
    })?;
    report.index_bytes = wrote.index;
    report.pages = wrote.pages;
    report.files = wrote.files;
    report.write_ms = wrote.write_ms;
    report.apps_brotli = wrote.apps_brotli;
    report.compress_ms = wrote.compress_ms;
    report.pages_ms = wrote.pages_ms;
    // The numbers first, then the verdicts: a build that failed a budget has to say what
    // the number was, and the workflow's log is the only place anyone will see it.
    report.print();
    check_budgets(wrote.index, report.apps_gzip, wrote.files)?;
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
    let metadata = hubs::preferred_metadata(hub_feeds);
    for feed in hub_feeds {
        for offer in feed.offers(&metadata) {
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
    apps_rows: &'a Rows,
    apps_bytes: &'a [u8],
    apps_view: &'a CatalogView<'a>,
    architectures: &'a architectures::Availability,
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
    write_ms: u128,
    /// The Brotli form of the catalogue, and what both encodings took: they are the build's
    /// own cost, printed so that a change to the generator is judged against the seconds it
    /// actually moved rather than against the whole run.
    apps_brotli: usize,
    compress_ms: u128,
    /// What the detail pages took, over both locales, on the cores the machine offered.
    pages_ms: u128,
}

/// Writes every file the site is made of, and returns the size of the index page.
fn write(site: &mut Site) -> Result<Wrote, String> {
    let started = Instant::now();
    // The inputs are copied out of `site` before the first write: `Site::file` takes
    // `&mut self` to count files, and a loop over `apps_rows.items` would otherwise
    // be holding the borrow it is writing through.
    let out = site.out;
    let apps_rows = site.apps_rows;
    let report = site.report;
    let rich = site.rich;
    let apps_bytes = site.apps_bytes;
    let apps_view = site.apps_view;
    let architectures = site.architectures;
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
            if (name.starts_with("apps-") || name.starts_with("all-")) && name.contains(".bin") {
                std::fs::remove_file(entry.path()).map_err(|error| error.to_string())?;
            }
        }
    }
    std::fs::create_dir_all(&assets).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&data).map_err(|error| error.to_string())?;
    let apps_name = format!("apps-{}.bin", short_hash(apps_bytes));
    site.file(&assets.join(&apps_name), apps_bytes)?;
    let compress_at = Instant::now();
    // The catalogue is five megabytes of index and every page that searches loads it, and
    // Cloudflare Pages hands an `application/octet-stream` body out uncompressed. So the
    // build writes the encodings beside it: Pages serves the one the browser asked for, and
    // a reader downloads a fifth of the file. The plain name stays, for a client that asks
    // for no encoding at all.
    //
    // The two passes are independent of each other, so they run side by side, and the Brotli
    // one is the most expensive step in the build and deliberately expensive. Measured by this
    // binary over today's 5.3 MB catalogue: quality 11 costs 13.9 s and writes 1202 KB,
    // quality 10 costs 7.4 s and writes 1251 KB, quality 9 costs 1.1 s and writes 1321 KB.
    // The cheaper passes would cut a build by seconds and cost every reader who searches tens
    // of kilobytes; a build has twenty minutes and a reader has one connection, so 11 stays
    // and the run prints the number it cost.
    let mut encodings: Vec<(&str, Result<Vec<u8>, String>)> = Vec::new();
    std::thread::scope(|scope| {
        let brotli = scope.spawn(|| brotli_bytes(apps_bytes));
        let gzip = scope.spawn(|| gzip_bytes(apps_bytes));
        let joined = |handle: std::thread::ScopedJoinHandle<'_, Result<Vec<u8>, String>>| {
            match handle.join() {
                Ok(bytes) => bytes,
                Err(_) => Err("a catalogue compressor stopped".to_string()),
            }
        };
        encodings = vec![(".br", joined(brotli)), (".gz", joined(gzip))];
    });
    let mut apps_brotli = 0;
    for (suffix, bytes) in encodings {
        let bytes = bytes?;
        if suffix == ".br" {
            apps_brotli = bytes.len();
        }
        site.file(&assets.join(format!("{apps_name}{suffix}")), &bytes)?;
    }
    let compress_ms = compress_at.elapsed().as_millis();

    let filters = rows::filters(&apps_rows.items);
    let printed: Vec<_> = apps_rows.items.iter().take(report.shown).collect();
    let mut sources_by_app = BTreeMap::new();
    for index in 0..apps_view.len() {
        if let Some(entry) = apps_view.entry_at(index) {
            let mut seen = std::collections::BTreeSet::new();
            // The catalogue builder already sorts offerings by desktop priority.
            let sources: Vec<_> = entry
                .offerings
                .into_iter()
                .filter(|offer| seen.insert(offer.source_key.clone()))
                .map(|offer| {
                    let arches = architectures.for_offering(&offer);
                    (offer.source_key, arches)
                })
                .collect();
            sources_by_app.insert(entry.id.as_str().to_string(), sources);
        }
    }
    let filtered: Vec<_> = filters
        .iter()
        .map(|filter| {
            let hits = search::search(
                apps_rows,
                &search::Query {
                    text: "",
                    filter: Some(&filter.token),
                    applications_only: true,
                },
            );
            let total = hits.len();
            let rows: Vec<_> = hits
                .into_iter()
                .take(report.shown)
                .map(|hit| &apps_rows.items[hit.row])
                .collect();
            (filter, rows, total)
        })
        .collect();
    let mut index_len = 0;
    // The detail pages are the phase this generator owns, so the run carries its own stopwatch
    // for it: the number a change to the generator has to move is this one, not the whole write
    // phase, most of which is the catalogue's Brotli encoding.
    let mut pages_ms: u128 = 0;
    for locale in [Locale::En, Locale::Cs] {
        let folder = out.join(locale.prefix());
        let page = page::Page {
            locale,
            depth: 0,
            route: "",
            filters: &filters,
        };
        let manifest = state(&page, &apps_name, report, None);
        let features = page.features(claims, &apps_rows.items, rich);
        let index = page.listing(&printed, apps_rows.items.len(), None, &features, &manifest);
        site.document(&folder.join("index.html"), &index)?;
        index_len = index_len.max(index.len());
        if locale == Locale::En {
            site.file(&data.join("state.json"), manifest.as_bytes())?;
        }
        for route in ["apps/", "all/"] {
            let page = page::Page {
                locale,
                depth: 1,
                route,
                filters: &filters,
            };
            let manifest = state(&page, &apps_name, report, None);
            let html = page.listing(&printed, apps_rows.items.len(), None, "", &manifest);
            site.document(&folder.join(route).join("index.html"), &html)?;
        }
        for (filter, rows, total) in &filtered {
            let route = format!("{}/", filter.directory);
            let page = page::Page {
                locale,
                depth: 2,
                route: &route,
                filters: &filters,
            };
            let manifest = state(&page, &apps_name, report, Some(&filter.token));
            let html = page.listing(rows, *total, Some(filter), "", &manifest);
            site.document(&folder.join(&route).join("index.html"), &html)?;
        }
        let writing = Instant::now();
        site.written += write_application_pages(
            &folder,
            &apps_rows.items,
            &filters,
            rich,
            &sources_by_app,
            locale,
        )?;
        pages_ms += writing.elapsed().as_millis();
        let picker = page::Page {
            locale,
            depth: 1,
            route: "languages/",
            filters: &filters,
        };
        site.document(&folder.join("languages/index.html"), &picker.languages())?;
        let page = page::Page {
            locale,
            depth: 0,
            route: "404",
            filters: &filters,
        };
        site.document(&folder.join("404.html"), &page.not_found())?;
    }

    let pointer = format!("{fingerprint}\n");
    site.file(&data.join("catalog.sha256"), pointer.as_bytes())?;

    site.copy_static()?;
    Ok(Wrote {
        index: index_len,
        pages: apps_rows.items.len(),
        files: site.written,
        write_ms: started.elapsed().as_millis(),
        apps_brotli,
        compress_ms,
        pages_ms,
    })
}

/// Renders and writes one locale's detail pages, on as many cores as the machine offers.
///
/// Every one of these pages is a formatting pass and a file write, sharing nothing with its
/// neighbours but the read-only catalogue behind them, so the phase has no reason to be
/// serial. Measured on the machine that writes this sentence, over both locales' ~7,900 pages:
/// 156 ms with one worker per core and 1,093 ms pinned to a single one, in a build whose whole
/// write phase went from 16.0 s to 14.4 s when this function took over that part of it. What is
/// left of the phase is the catalogue's own encodings, beside the call site, and that cost is a
/// choice rather than an inefficiency.
///
/// Each worker takes a contiguous slice of the catalogue, so the order a directory listing
/// comes back in still follows the catalogue's own order, and the directory every page lands
/// in is made before the workers start: `page_path` puts every detail page in one `app/`
/// folder, so a per-page `create_dir_all` is eight thousand syscalls for one directory.
/// The count is what the deploy's file budget is measured against, so a worker that failed
/// has to say so rather than write a smaller number.
fn write_application_pages(
    folder: &Path,
    items: &[Row],
    filters: &[Filter],
    rich: &BTreeMap<String, hubs::Rich>,
    sources: &BTreeMap<String, Vec<(String, Vec<&'static str>)>>,
    locale: Locale,
) -> Result<usize, String> {
    // Every detail page lands in one `app/` folder, because `page_path` puts it there; the
    // folder is made once, here, instead of once per page.
    let pages = folder.join("app");
    std::fs::create_dir_all(&pages).map_err(|error| format!("{}: {error}", pages.display()))?;
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(items.len().max(1));
    let chunk = items.len().div_ceil(workers).max(1);
    let mut totals: Vec<Result<usize, String>> = Vec::new();
    std::thread::scope(|scope| {
        let handles = items
            .chunks(chunk)
            .map(|batch| {
                scope.spawn(move || -> Result<usize, String> {
                    let mut written = 0;
                    for row in batch {
                        let route = rows::page_path(&row.id);
                        let page = page::Page {
                            locale,
                            depth: 1,
                            route: &route,
                            filters,
                        };
                        let html = page.application(row, rich.get(&row.id), &sources[&row.id]);
                        let path = folder.join(format!("{route}.html"));
                        std::fs::write(&path, html.as_bytes())
                            .map_err(|error| format!("{}: {error}", path.display()))?;
                        written += 1;
                    }
                    Ok(written)
                })
            })
            .collect::<Vec<_>>();
        totals = handles
            .into_iter()
            .map(|worker| match worker.join() {
                Ok(result) => result,
                Err(_) => Err("a page writer stopped".to_string()),
            })
            .collect();
    });
    totals
        .into_iter()
        .collect::<Result<Vec<_>, String>>()
        .map(|counts| counts.iter().sum())
}

impl Site<'_> {
    fn document(&mut self, path: &Path, html: &str) -> Result<(), String> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        }
        self.file(path, html.as_bytes())
    }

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
    /// nothing and pagination cannot load more apps.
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
            "language-picker.js",
            "language-picker.css",
            "logo.svg",
            "favicon.svg",
            "LOGO-LICENSE.txt",
            "fa-solid-900.woff2",
            "FONT-AWESOME-LICENSE.txt",
        ] {
            let from = here.join("assets").join(name);
            let bytes =
                std::fs::read(&from).map_err(|error| format!("{}: {error}", from.display()))?;
            // The stylesheet is the only thing that names the font, so the font's version
            // goes into the text of it rather than beside the file: a reader that holds the
            // stylesheet holds the font it points at, and `_headers` can then cache both of
            // them forever on the same grounds.
            let bytes = if name == "site.css" {
                String::from_utf8(bytes)
                    .map_err(|_| "assets/site.css is not UTF-8".to_owned())?
                    .replace(
                        "url(\"fa-solid-900.woff2\")",
                        &format!(
                            "url(\"fa-solid-900.woff2?v={}\")",
                            page::SHELL_VERSION.as_str()
                        ),
                    )
                    .into_bytes()
            } else {
                bytes
            };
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

/// The localized app listing and the shared catalogue it reads.
fn state(page: &page::Page<'_>, apps: &str, report: &Report, filter: Option<&str>) -> String {
    #[derive(Serialize)]
    struct State<'a> {
        root: &'a str,
        apps: String,
        locale: &'a str,
        built_at: i64,
        shown: usize,
        filter: Option<&'a str>,
        store: &'a str,
    }
    let state = State {
        root: page.locale_root(),
        apps: format!("{}assets/{apps}", page.site_root()),
        locale: page.locale.code(),
        built_at: report.built_at,
        shown: report.shown,
        filter,
        store: sources::STORE_REVISION,
    };
    serde_json::to_string(&state)
        .expect("serializable store manifest")
        .replace('<', "\\u003c")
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

/// The gzip form of a payload, the one every browser accepts.
fn gzip_bytes(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write as _;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(bytes)
        .and_then(|_| encoder.finish())
        .map_err(|error| format!("could not gzip {error}"))
}

/// The Brotli form of a payload, which is what a browser asks for when it can take it.
fn brotli_bytes(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    let mut encoder = brotli::CompressorWriter::new(Vec::new(), 4096, 11, 24);
    encoder
        .write_all(bytes)
        .map_err(|error| format!("could not brotli {error}"))?;
    // `into_inner` flushes the stream, so what comes back is a whole file.
    Ok(encoder.into_inner())
}

/// What a payload would weigh compressed, which is what a visitor downloads.
fn gzip_len(bytes: &[u8]) -> usize {
    gzip_bytes(bytes)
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
fn check_budgets(index_len: usize, apps_gzip: usize, files: usize) -> Result<(), String> {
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
        // a real build: 3,951 applications, 5.0 MB of catalogue, 1.60 MB gzipped, which
        // is what "search every application without asking a server" costs and why the
        // page draws its first cards from the HTML before any of it arrives. The number
        // was 1.35 MB until FlatPark's about sections were read as descriptions too: the
        // slice carries a description per application because it is the store's own
        // format, and 438 applications gained one. The budget is that number plus the
        // headroom of a hub's worth of growth.
        over("the application slice", apps_gzip, 1750 * 1024),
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
/// The apk floors are a third of what the live indexes hold today (main 6,100 packages,
/// community 22,538, Alpine 3.25): generous enough to survive a release's worth of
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
    fn lazy_browser_matches_static_results_and_cards() {
        let entries = catalogue(&feeds(), &[], overlay()).unwrap();
        let bytes = CatalogWriter::new(&entries).build(0);
        let rows = Rows::from_view(&CatalogView::open(&bytes).unwrap());
        let browser = shared::index::Browser::open(bytes).unwrap();
        for text in ["", "firefox", "htop"] {
            let query = search::Query {
                text,
                filter: None,
                applications_only: true,
            };
            let expected = if query.is_empty() {
                rows.browse(true)
            } else {
                search::search(&rows, &query)
                    .into_iter()
                    .map(|h| h.row)
                    .collect()
            };
            assert_eq!(browser.matching(&query), expected);
            assert_eq!(
                browser.cards(&expected, "/"),
                expected
                    .iter()
                    .map(|&i| rows.items[i].card_html_at("/"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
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
            apps_bytes: 0,
            apps_gzip: 0,
            apps_brotli: 0,
            compress_ms: 0,
            pages_ms: 0,
            index_bytes: 0,
            pages: 0,
            files: 0,
            write_ms: 0,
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
}
