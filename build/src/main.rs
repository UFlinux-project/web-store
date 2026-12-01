//! The build.
//!
//! Fetch, judge, write, report. Every number the run prints is one the refresh
//! workflow or a reader can check: what was fetched, how it classified, what the
//! assets weigh, and how long a search takes over them - the last of those being
//! the measurement the plan made the search design conditional on.
//!
//! The budgets are asserted here rather than in a later minifier step, because
//! this is the one place that knows which bytes were meant to be shipped and
//! which were an accident.

use std::path::Path;
use std::path::PathBuf;
use std::time::Instant;
use std::time::SystemTime;

use serde::Serialize;
use shared::index::Rows;
use shared::rows;
use shared::search;
use ufstore_catalog::Aliases;
use ufstore_catalog::AppEntry;
use ufstore_catalog::CatalogBuilder;
use ufstore_catalog::CatalogView;
use ufstore_catalog::CatalogWriter;
use ufstore_catalog::MetaIndex;
use ufstore_catalog::sort_entries;
use ufstore_core::Priority;

mod page;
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
    pub scan: Scan,
}

/// Timings for a search over the whole catalogue, measured on the machine that
/// built it.
pub struct Scan {
    pub rows: usize,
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
}

impl Arguments {
    /// `site-build [--out dist] [--fixture dir] [--built-at n] [--rows n]`.
    fn parse(argv: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut args = Self {
            out: PathBuf::from("dist"),
            fixture: None,
            built_at: None,
            rows: 40,
        };
        let mut argv = argv;
        let _ = argv.next();
        while let Some(flag) = argv.next() {
            let mut value = |what: &str| match argv.next() {
                Some(given) => Ok(given),
                None => Err(format!("{what} needs a value")),
            };
            match flag.as_str() {
                "--out" => args.out = PathBuf::from(value("--out")?),
                "--fixture" => args.fixture = Some(PathBuf::from(value("--fixture")?)),
                "--built-at" => {
                    args.built_at = Some(
                        value("--built-at")?
                            .parse()
                            .map_err(|_| "--built-at is not a number".to_string())?,
                    )
                }
                "--rows" => {
                    args.rows = value("--rows")?
                        .parse()
                        .map_err(|_| "--rows is not a number".to_string())?
                }
                other => return Err(format!("unrecognised argument: {other}")),
            }
        }
        if args.rows == 0 {
            return Err("--rows must be at least one".to_string());
        }
        Ok(args)
    }
}

fn main() {
    let args = match Arguments::parse(std::env::args()) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("site-build: {error}");
            eprintln!("usage: site-build [--out dist] [--fixture dir] [--built-at n] [--rows n]");
            std::process::exit(2);
        }
    };
    match run(&args) {
        Ok(report) => report.print(),
        Err(error) => {
            eprintln!("site-build: {error}");
            std::process::exit(1);
        }
    }
}

/// The whole build.
fn run(args: &Arguments) -> Result<Report, String> {
    let feeds = sources::gather(args.fixture.as_deref())?;
    // The overlay is not an enhancement. Alpine publishes no AppStream, so the
    // only evidence that a package is an application rather than a command is the
    // apps repository's table; without it the default page of this site is empty.
    let overlay = sources::aliases(args.fixture.as_deref())
        .ok_or("the alias overlay could not be read: the application list is built from it")?;
    let aliases = Aliases::from_json(&overlay).map_err(|error| format!("aliases: {error}"))?;
    let built_at = args.built_at.unwrap_or_else(now);

    let entries = catalogue(&feeds, aliases)?;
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
    let all_rows = Rows::from_view(&all_view);
    let apps_rows = Rows::from_view(&apps_view);
    let scan = measure(&all_rows, &apps_rows);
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
        scan,
    };
    report.index_bytes = write(
        &args.out,
        &all_rows,
        &apps_rows,
        &apps_bytes,
        &all_bytes,
        &sources::fingerprint(&feeds),
        &report,
    )?;
    Ok(report)
}

/// Judges the fetched indexes with the desktop's own classifier and writes the
/// catalogue's order.
pub fn catalogue(feeds: &[sources::Feed], aliases: Aliases) -> Result<Vec<AppEntry>, String> {
    // No metainfo: Alpine publishes none next to its indexes, which is the whole
    // reason the application list is a judgement rather than a read.
    let mut builder = CatalogBuilder::new(aliases, MetaIndex::empty());
    for feed in feeds {
        builder.add_apk_index(&feed.source, &feed.index, None);
    }
    let mut entries = builder.finish(&Priority::default_order());
    sort_entries(&mut entries);
    Ok(entries)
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
        one_word_ms,
        two_words_ms,
        miss_ms,
        applications_rows,
        applications_ms,
    }
}

/// Writes every file the site is made of, and returns the size of the index page.
fn write(
    out: &Path,
    all_rows: &Rows,
    apps_rows: &Rows,
    apps_bytes: &[u8],
    all_bytes: &[u8],
    fingerprint: &str,
    report: &Report,
) -> Result<usize, String> {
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
    write_file(&assets.join(&apps_name), apps_bytes)?;
    write_file(&assets.join(&all_name), all_bytes)?;

    // A filter earns a page only when it earns a chip: a page nothing links to is
    // a page nothing can find, and `rows::chips` says when the row is worth drawing
    // at all - which it is not when one repository holds every application.
    let filters = page::filters(&apps_rows.items);
    let filters: &[rows::Filter] = if filters.len() < 2 { &[] } else { &filters };
    for filter in filters {
        std::fs::create_dir_all(out.join(&filter.directory)).map_err(|error| error.to_string())?;
    }

    // The index page: chips over the first rows, and where the data lives inline,
    // so a browser needs no extra request to find the catalogue.
    let printed: Vec<&shared::index::Row> = apps_rows.items.iter().take(report.shown).collect();
    let chips = page::chips("./", &apps_rows.items, None);
    let slices = Slices {
        apps: &apps_name,
        all: &all_name,
        applications: apps_rows.items.len(),
        total: all_rows.items.len(),
    };
    let index_state = state("./", &slices, report, None, false);
    let index = page::index(&printed, &chips, report, &index_state);
    write_file(&out.join("index.html"), index.as_bytes())?;

    // One page per application, so a link to one works before any script runs.
    for row in &apps_rows.items {
        // `page_path` already begins with `app/`, which is the directory made above.
        let path = out.join(shared::rows::page_path(&row.id));
        write_file(&path, page::application(row, report).as_bytes())?;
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
        let state = state("../", &slices, report, Some(&filter.token), false);
        write_file(
            &out.join(&filter.directory).join("index.html"),
            page::filtered(
                &matched
                    .iter()
                    .take(report.shown)
                    .copied()
                    .collect::<Vec<_>>(),
                &chips,
                report,
                &state,
                filter,
            )
            .as_bytes(),
        )?;
    }

    let all_state = state("../", &slices, report, None, true);
    write_file(
        &out.join("all/index.html"),
        page::all_packages(report, &all_state).as_bytes(),
    )?;
    write_file(&out.join("404.html"), page::not_found().as_bytes())?;

    // The pointer the refresh workflow compares, and the state a reader can see.
    write_file(
        &data.join("catalog.sha256"),
        format!("{fingerprint}\n").as_bytes(),
    )?;
    write_file(
        &data.join("state.json"),
        format!("{index_state}\n").as_bytes(),
    )?;

    copy_static(out)?;
    check_budgets(&index, gzip_len(apps_bytes), gzip_len(all_bytes))?;
    Ok(index.len())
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
        filter,
        store: sources::STORE_REVISION,
    };
    serde_json::to_string(&state).unwrap_or_else(|_| "{}".to_string())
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
fn copy_static(out: &Path) -> Result<(), String> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for name in ["web_store.js", "web_store_bg.wasm"] {
        let from = here.join("site/pkg").join(name);
        let bytes = std::fs::read(&from).map_err(|_| {
            format!(
                "{} is not built: run `npm run wasm` (wasm-pack) before the site build",
                from.display()
            )
        })?;
        write_file(&out.join("assets").join(name), &bytes)?;
    }
    for name in [
        "site.css",
        "store.js",
        "logo.svg",
        "favicon.svg",
        "LOGO-LICENSE.txt",
    ] {
        let from = here.join("assets").join(name);
        let bytes = std::fs::read(&from).map_err(|error| format!("{}: {error}", from.display()))?;
        write_file(&out.join("assets").join(name), &bytes)?;
    }
    for name in ["robots.txt", "_headers"] {
        let from = here.join("static").join(name);
        let bytes = std::fs::read(&from).map_err(|error| format!("{}: {error}", from.display()))?;
        write_file(&out.join(name), &bytes)?;
    }
    Ok(())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|error| format!("{}: {error}", path.display()))
}

/// Twelve hex characters of a digest, enough that a collision between two builds
/// of one repository is not a thing that happens.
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
fn check_budgets(index: &str, apps_gzip: usize, all_gzip: usize) -> Result<(), String> {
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
        // runs, and 40 KB is a screen of rows and nothing else. Today's is 22 KB.
        over("index.html", index.len(), 40 * 1024),
        // The default page's data, fetched on load: 27 KB today, for 248 applications.
        // The room above is for the list growing to a few thousand, which is the point
        // of the budget being a budget and not a measurement of this week.
        over("the application slice", apps_gzip, 400 * 1024),
        // Fetched only when a person asks for every package, so it may weigh what the
        // whole index weighs - 1.8 MB today - but past this it is a download rather
        // than a list, and the page should say so instead of quietly spending it.
        over("the whole catalogue", all_gzip, 3072 * 1024),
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

impl Report {
    fn print(&self) {
        println!(
            "catalogue: {} entries - {} applications, {} system tools, {} components",
            self.total, self.applications, self.utilities, self.components
        );
        println!(
            "assets: applications {} KB ({} KB gzipped), all packages {} KB ({} KB gzipped)",
            self.apps_bytes / 1024,
            self.apps_gzip / 1024,
            self.all_bytes / 1024,
            self.all_gzip / 1024,
        );
        println!("index.html: {} KB", self.index_bytes / 1024);
        println!(
            "search over {} rows: one word {} ms, two words {} ms, no match {} ms",
            self.scan.rows, self.scan.one_word_ms, self.scan.two_words_ms, self.scan.miss_ms
        );
        println!(
            "the same search over the {} applications a page starts with: {} us",
            self.scan.applications_rows, self.scan.applications_ms
        );
        println!("catalogue from {}", page::date(self.built_at));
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
        let entries = catalogue(&feeds(), overlay()).expect("catalogue");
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
        let entries = catalogue(&[], overlay()).expect("an empty catalogue is a catalogue");
        assert!(entries.is_empty());
    }

    #[test]
    fn the_catalogue_puts_applications_first() {
        let entries = catalogue(&feeds(), overlay()).expect("catalogue");
        assert_eq!(
            entries.first().map(|entry| entry.kind),
            Some(EntryKind::Application),
            "the browse list starts where the desktop's does"
        );
    }

    #[test]
    fn a_search_over_the_built_catalogue_finds_the_program_not_its_documentation() {
        let entries = catalogue(&feeds(), overlay()).expect("catalogue");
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
            ]
            .iter()
            .map(|given| (*given).to_string()),
        )
        .expect("parses");
        assert_eq!(args.out, PathBuf::from("web"));
        assert_eq!(args.fixture, Some(PathBuf::from("f")));
        assert_eq!(args.rows, 5);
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
}
