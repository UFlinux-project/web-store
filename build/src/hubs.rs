//! The flatpak hubs: Flathub and FlatPark.
//!
//! The two are not the same shape of hub, and the build does not pretend otherwise.
//!
//! Flathub publishes its whole AppStream catalogue as one file, `appstream.xml.gz`,
//! eleven megabytes of every application's own words. That is what this reads: one
//! request, and the complete answer. The alternative is a request per application, which
//! is what a desktop does while you look at one page; four thousand of them from one
//! address is what a hub's rate limiter calls an attack, and a build that spends
//! twenty minutes fetching is a build that cannot be deployed at all.
//!
//! FlatPark publishes a `summary` - the list of refs, a checksum and a timestamp apiece,
//! and no words at all - and no AppStream catalogue: `appstream.xml.gz` is a 404, as is
//! `appstream.yml`, and there is no API. Its words are on its web pages, in
//! `<meta>` tags written for a link preview. So FlatPark is two fetches deep: one
//! summary for the ids, then one page per application, three hundred and sixty of them,
//! which is a polite number.
//!
//! Both hub fetches **warn rather than fail**: a day when a hub is down is a day whose
//! site still has its apk rows and its other hub, and a build log that says which one it
//! could not read. `data/` is ours and can be strict about; somebody else's web server
//! cannot be.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;
use std::sync::Mutex;

use ufstore_catalog::FlatpakOffer;
use ufstore_core::Origin;
use ufstore_core::Scope;

use crate::appstream;
use crate::sources::fetch;

/// How many pages to have in flight at once, for the one hub that needs pages. It
/// answers in tens of milliseconds; eight finishes three hundred and sixty in a few
/// seconds and is small enough not to read as an attack.
const WORKERS: usize = 8;

/// The largest document one application's page is allowed to be. A megabyte means an
/// error page, and an error page does not belong in a catalogue.
const MAX_DOCUMENT: u64 = 400_000;

/// One hub, and how to ask it things.
pub struct Hub {
    pub origin: Origin,
    /// `flatpak:flathub`, the source key the desktop's own remote list uses.
    pub key: &'static str,
    pub title: &'static str,
    /// Where the hub's whole catalogue is, when it publishes one.
    catalogue_url: Option<&'static str>,
    /// The most bytes that file is allowed to be, compressed. Flathub's is 11 MB.
    pub(crate) max_catalogue: u64,
    /// The ostree summary: the list of refs. Only used by a hub with no catalogue file,
    /// because a catalogue file already says which applications there are.
    pub(crate) summary_url: &'static str,
    pub(crate) max_summary: u64,
    /// Where one application's own words live when there is no catalogue file. FlatPark's
    /// are a web page; Flathub has no use for this.
    document_base: Option<&'static str>,
    /// The hub's own page for one application, for the one thing this site cannot
    /// offer: a button that installs it on a machine that is not running UFLinux.
    page_base: &'static str,
}

/// One picture a hub published, with the size the hub published beside it.
///
/// The dimensions travel with the URL because the page needs them before the bytes do: an
/// `<img>` that names its own width and height reserves its room, so a slow hub redraws
/// nothing around it. Zero means the hub said nothing, and the page then leaves the
/// attribute out rather than invent a shape.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Preview {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

/// What a hub says about one application.
///
/// Held beside the catalogue rather than inside it: the catalogue's binary format is
/// the desktop's, and it has no field for a screenshot or a developer. Pages are
/// written from this; the browser module never sees it.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Rich {
    pub id: String,
    pub name: String,
    pub summary: String,
    /// Upstream's own markup, untrusted, sanitised on the way out.
    pub description: Option<String>,
    pub categories: Vec<String>,
    pub keywords: Vec<String>,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub developer: Option<String>,
    pub icon: Option<String>,
    pub screenshots: Vec<String>,
    /// The picture the home page's feature card shows, at the size the hub published it.
    pub featured_preview: Option<Preview>,
    pub runtime: Option<String>,
}

/// One hub's contribution to one build.
pub struct Feed {
    pub hub: Hub,
    /// Every application id the hub publishes, in the hub's own spelling.
    pub ids: Vec<String>,
    /// What the hub said about each application, keyed by the hub's spelling.
    pub rich: BTreeMap<String, Rich>,
    /// What went wrong, in the words the build prints. A hub that answered nothing
    /// at all is caught by the row floor in `main`, not here.
    pub warnings: Vec<String>,
    /// Decompressed AppStream or sorted FlatPark refs and parsed listing metadata.
    pub fingerprint_bytes: Vec<u8>,
}

impl Hub {
    fn flathub() -> Self {
        Self {
            origin: Origin::Flathub,
            key: "flatpak:flathub",
            title: "Flathub",
            catalogue_url: Some("https://dl.flathub.org/repo/appstream/x86_64/appstream.xml.gz"),
            max_catalogue: 40_000_000,
            summary_url: "https://dl.flathub.org/repo/summary",
            max_summary: 60_000_000,
            document_base: None,
            page_base: "https://flathub.org/apps/",
        }
    }

    fn flatpark() -> Self {
        Self {
            origin: Origin::Flatpark,
            key: "flatpak:flatpark",
            title: "FlatPark",
            catalogue_url: None,
            max_catalogue: 0,
            summary_url: "https://dl.flatpark.org/summary",
            max_summary: 20_000_000,
            document_base: Some("https://flatpark.org/apps/"),
            page_base: "https://flatpark.org/apps/",
        }
    }

    /// The hub's page for one application. Flathub 308s the bare path to a
    /// locale-prefixed one, so the printed URL carries the locale and the fetch
    /// does not; `--location` follows, and a person who copies the link gets their
    /// own language.
    pub fn page(&self, id: &str) -> String {
        format!("{}{}/", self.page_base, id)
    }
}

/// How much of the hubs to read in one build.
pub struct Gather {
    /// Ids with no words: skip the per-application pages. Enough for a test, and for a
    /// machine whose network only reaches the apk mirrors.
    pub ids_only: bool,
    /// Ask at most this many applications each hub, for a build checking plumbing
    /// rather than publishing.
    pub limit: Option<usize>,
    pub fixture: Option<std::path::PathBuf>,
    /// `--no-hubs`: ask nothing at all. The site is then the four apk repositories, and
    /// the report says so rather than pretending the hubs were empty by accident.
    pub enabled: bool,
}

/// Asks both hubs. Never fails: a hub that cannot be reached contributes nothing
/// and says so, and the build decides whether that is survivable.
pub fn gather(gather: &Gather) -> Vec<Feed> {
    if !gather.enabled {
        return Vec::new();
    }
    [Hub::flathub(), Hub::flatpark()]
        .into_iter()
        .map(|hub| gather_one(hub, gather))
        .collect()
}

fn gather_one(hub: Hub, gather: &Gather) -> Feed {
    let mut warnings = Vec::new();
    // Two shapes of hub, and the build names them instead of papering over the
    // difference: one publishes a catalogue file, the other only a ref list.
    let (mut ids, mut rich, fingerprint_bytes) = match hub.catalogue_url {
        Some(url) => read_catalogue(&hub, url, gather, &mut warnings),
        None => read_summary(&hub, gather, &mut warnings),
    };
    ids.sort();
    ids.dedup();
    apply_limit(&mut ids, &mut rich, gather.limit);
    Feed {
        hub,
        ids,
        rich,
        warnings,
        fingerprint_bytes,
    }
}

/// Keeps the first `limit` ids, and only the words that belong to them.
///
/// The limit is for a build checking the plumbing; a rich map still holding the four
/// thousand entries it dropped would make the limited build cost the memory of the whole
/// one, which is the thing the flag was for.
fn apply_limit(ids: &mut Vec<String>, rich: &mut BTreeMap<String, Rich>, limit: Option<usize>) {
    let Some(limit) = limit else { return };
    ids.truncate(limit);
    rich.retain(|id, _| ids.contains(id));
}

/// The one-file answer: every application's words in one request.
fn read_catalogue(
    hub: &Hub,
    url: &str,
    gather: &Gather,
    warnings: &mut Vec<String>,
) -> (Vec<String>, BTreeMap<String, Rich>, Vec<u8>) {
    let plain = match &gather.fixture {
        Some(directory) => {
            // A fixture holds the file either uncompressed, so a person can read it in a
            // diff, or compressed, so it is the bytes the hub actually sends.
            let plain = std::fs::read(fixture_path(directory, hub, "-catalogue.xml")).ok();
            plain.or_else(|| {
                std::fs::read(fixture_path(directory, hub, "-catalogue.xml.gz"))
                    .ok()
                    .and_then(|compressed| gunzip(&compressed).ok())
            })
        }
        None => match fetch(url, hub.max_catalogue).and_then(|compressed| gunzip(&compressed)) {
            Ok(text) => Some(text),
            Err(error) => {
                warnings.push(format!("{}: no catalogue today: {error}", hub.title));
                None
            }
        },
    };
    let Some(plain) = plain else {
        return (Vec::new(), BTreeMap::new(), Vec::new());
    };
    let text = String::from_utf8_lossy(&plain).into_owned();
    let mut rich = BTreeMap::new();
    for found in appstream::applications(&text) {
        rich.insert(found.id.clone(), found);
    }
    if rich.is_empty() {
        warnings.push(format!(
            "{}: the catalogue file held no applications",
            hub.title
        ));
    }
    let ids = rich.keys().cloned().collect();
    (ids, rich, plain)
}

/// The two-fetch answer: the ref list for the ids, then a page each for the words.
fn read_summary(
    hub: &Hub,
    gather: &Gather,
    warnings: &mut Vec<String>,
) -> (Vec<String>, BTreeMap<String, Rich>, Vec<u8>) {
    let summary = match &gather.fixture {
        Some(directory) => {
            std::fs::read(fixture_path(directory, hub, "-summary.bin")).unwrap_or_default()
        }
        None => match fetch(hub.summary_url, hub.max_summary) {
            Ok(bytes) => bytes,
            Err(error) => {
                warnings.push(format!("{}: no catalogue today: {error}", hub.title));
                Vec::new()
            }
        },
    };
    let ids = refs_in(&summary);
    let mut rich = BTreeMap::new();
    if !gather.ids_only {
        rich = match &gather.fixture {
            Some(directory) => read_fixture_pages(hub, directory, &ids, warnings),
            None => fetch_pages(hub, &ids, warnings),
        };
    }
    let mut sorted = ids.clone();
    sorted.sort();
    let fingerprint = flatpark_fingerprint(&sorted, &rich);
    (ids, rich, fingerprint)
}

fn flatpark_fingerprint(ids: &[String], rich: &BTreeMap<String, Rich>) -> Vec<u8> {
    serde_json::to_vec(&(ids, rich)).expect("FlatPark metadata contains only serializable fields")
}

/// A fixture's own file for one hub: `<hub key><suffix>`, with the colon in the key
/// replaced by the one character a filename should not have to fight about.
fn fixture_path(directory: &Path, hub: &Hub, suffix: &str) -> std::path::PathBuf {
    directory.join(format!("{}{suffix}", hub.key.replace(':', "-")))
}

/// The pages a fixture bothers to hold. The rest are absent on purpose: a fixture that
/// answers every question cannot test what happens when a hub does not.
fn read_fixture_pages(
    hub: &Hub,
    directory: &Path,
    ids: &[String],
    warnings: &mut Vec<String>,
) -> BTreeMap<String, Rich> {
    let mut rich = BTreeMap::new();
    for id in ids {
        let path = fixture_path(directory, hub, &format!("-{id}.html"));
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        match flatpark_document(id, &text) {
            Some(found) => {
                rich.insert(id.clone(), found);
            }
            None => warnings.push(format!("{}: {id}: unreadable page", hub.title)),
        }
    }
    rich
}

/// One GET per application page, eight at a time.
fn fetch_pages(hub: &Hub, ids: &[String], warnings: &mut Vec<String>) -> BTreeMap<String, Rich> {
    let Some(base) = hub.document_base else {
        return BTreeMap::new();
    };
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<(String, Rich)>> = Mutex::new(Vec::new());
    let failed: Mutex<usize> = Mutex::new(0);

    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            let next = &next;
            let done = &done;
            let failed = &failed;
            scope.spawn(move || {
                loop {
                    let index = {
                        let mut guard =
                            next.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                        if *guard >= ids.len() {
                            break;
                        }
                        *guard += 1;
                        *guard - 1
                    };
                    let id = &ids[index];
                    let found =
                        fetch(&format!("{base}{id}"), MAX_DOCUMENT)
                            .ok()
                            .and_then(|bytes| {
                                let text = String::from_utf8_lossy(&bytes).into_owned();
                                flatpark_document(id, &text)
                            });
                    match found {
                        Some(rich) => done
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .push((id.clone(), rich)),
                        None => {
                            *failed.lock().unwrap_or_else(|p| p.into_inner()) += 1;
                        }
                    }
                }
            });
        }
    });

    let failed = failed.into_inner().unwrap_or_default();
    if failed > 0 {
        // One count for three outcomes, because the build cannot tell them apart from
        // here and the difference does not change what it does: an application that is
        // gone, one whose page says nothing, and one whose server shrugged all
        // contribute no row. What has to be visible is the number.
        warnings.push(format!(
            "{}: {} of {} pages gave nothing to show",
            hub.title,
            failed,
            ids.len()
        ));
    }
    done.into_inner().unwrap_or_default().into_iter().collect()
}

/// Inflates a gzip file, which is what both hubs compress with.
///
/// `flate2` is here for the budget measurement already, so this costs the build no
/// dependency; the decompressed file is fifty-odd megabytes, which is why the caller
/// parses it once and throws it away.
pub(crate) fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = flate2::read::GzDecoder::new(bytes);
    let mut plain = Vec::new();
    decoder
        .read_to_end(&mut plain)
        .map_err(|error| format!("not a gzip file: {error}"))?;
    Ok(plain)
}

/// The application ids in an ostree summary: every `app/<id>/x86_64/stable` ref.
///
/// Read as bytes, not as text, because the file is a binary index and the ids are
/// the only part of it that is ASCII. A ref that is not an application - a runtime,
/// an extension - is deliberately not returned: the store does not offer runtimes as
/// entries and neither does the site.
pub fn refs_in(bytes: &[u8]) -> Vec<String> {
    refs_for_arch(bytes, "x86_64")
}

pub(crate) fn refs_for_arch(bytes: &[u8], arch: &str) -> Vec<String> {
    let suffix = format!("/{arch}/stable");
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(offset) = find(&bytes[at..], b"app/") {
        let start = at + offset + 4;
        let mut end = start;
        while end < bytes.len() && is_id_byte(bytes[end]) {
            end += 1;
        }
        if bytes.get(end) == Some(&b'/')
            && bytes[end..].starts_with(suffix.as_bytes())
            && !bytes
                .get(end + suffix.len())
                .is_some_and(|byte| is_id_byte(*byte) || *byte == b'/')
        {
            let id = String::from_utf8_lossy(&bytes[start..end]).into_owned();
            if !found.contains(&id) {
                found.push(id);
            }
        }
        at = start;
    }
    found
}

fn is_id_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')
}

/// The index of `needle` in `haystack`, the way a slice method would do it for bytes.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Flathub's own content delivery host, which is also the only image host the page's
/// Content-Security-Policy allows.
const MEDIA_HOST: &str = "https://dl.flathub.org/";

/// Whether a picture's URL is one this site is willing to ask a server for.
///
/// An `<icon>` is a string somebody else wrote, and an `<img src>` is a request. A URL
/// from any other host is dropped rather than loaded: the picture is worth less than the
/// promise that this site's pages only ever talk to us and to the hubs' own CDN.
pub fn on_the_hub(url: &str) -> bool {
    url.starts_with(MEDIA_HOST)
}

impl Feed {
    /// The offers to hand the catalogue builder, one per application the hub
    /// described. An id the hub gave no words for contributes nothing: a row that can
    /// only say a component id is not a row worth having.
    pub fn offers(&self, metadata: &BTreeMap<String, Rich>) -> Vec<FlatpakOffer> {
        self.rich
            .values()
            .map(|rich| {
                let mut offer = metadata[&shared::catalogue_key(&rich.id)].offer(&self.hub);
                offer.id.clone_from(&rich.id);
                offer.branch = format!("{}/x86_64/stable", rich.id);
                offer.runtime.clone_from(&rich.runtime);
                offer
            })
            .collect()
    }

    /// The same, keyed by the hub's spelling, for the pages.
    pub fn described(&self) -> impl Iterator<Item = (&String, &Rich)> {
        self.rich.iter()
    }
}

pub fn preferred_metadata(feeds: &[Feed]) -> BTreeMap<String, Rich> {
    let mut metadata = BTreeMap::<String, Rich>::new();
    for feed in feeds {
        for (id, rich) in feed.described() {
            metadata
                .entry(shared::catalogue_key(id))
                .and_modify(|preferred| preferred.fill_missing(rich))
                .or_insert_with(|| rich.clone());
        }
    }
    metadata
}

impl Rich {
    fn fill_missing(&mut self, fallback: &Self) {
        fn fallback_empty<T: Default>(_: &T) -> T {
            T::default()
        }
        macro_rules! fill {
            ($($field:ident),+) => {
                $(if self.$field == fallback_empty(&self.$field) {
                    self.$field = fallback.$field.clone();
                })+
            };
        }
        fill!(
            name,
            summary,
            description,
            categories,
            keywords,
            license,
            homepage,
            developer,
            icon,
            screenshots,
            featured_preview
        );
    }

    /// The offer the catalogue builder takes, in the desktop's own words.
    ///
    /// A flatpak's size is not in a hub's metadata at all - the download and the
    /// installed size are both things `flatpak` works out from the repository - so both
    /// are zero, which the row's own line reads as *unknown* rather than as nothing.
    pub fn offer(&self, hub: &Hub) -> FlatpakOffer {
        FlatpakOffer {
            remote_key: hub.key.to_string(),
            origin: hub.origin,
            // The ref `flatpak` installs, in the form the desktop's own rows carry it.
            branch: format!("{}/x86_64/stable", self.id),
            id: self.id.clone(),
            installed_branch: None,
            name: Some(self.name.clone()),
            summary: Some(self.summary.clone()),
            description: self.description.clone(),
            keywords: self.keywords.clone(),
            categories: self.categories.clone(),
            icons: self.icon.clone().into_iter().collect(),
            license: self.license.clone(),
            homepage: self.homepage.clone(),
            download_size: 0,
            installed_size: 0,
            runtime: self.runtime.clone(),
            scope: Scope::System,
            is_application: true,
            commands: Vec::new(),
        }
    }
}

const FLATPARK_ORIGIN: &str = "https://flatpark.org";

fn flatpark_document(id: &str, text: &str) -> Option<Rich> {
    use scraper::{Element, Html, Selector};

    let document = Html::parse_document(text);
    let select = |query| Selector::parse(query).expect("static FlatPark selector");
    let listing = document
        .select(&select("script[type='application/ld+json']"))
        .filter_map(|script| {
            serde_json::from_str::<serde_json::Value>(&script.text().collect::<String>()).ok()
        })
        .find(|listing| listing["@type"].as_str() == Some("SoftwareApplication"))
        .unwrap_or_default();
    let field = |pointer| {
        listing
            .pointer(pointer)?
            .as_str()
            .filter(|value| !value.trim().is_empty())
    };
    let meta = |query| document.select(&select(query)).next()?.attr("content");
    let name = field("/name")
        .map(str::to_owned)
        .or_else(|| meta("meta[property='og:title']").and_then(application_name))
        .or_else(|| {
            id.rsplit('.')
                .next()
                .filter(|part| !part.is_empty())
                .map(shared::title_case)
        })?;
    let summary = field("/description").map(str::to_owned).unwrap_or_else(|| {
        marketing_stripped(meta("meta[name='description']").unwrap_or_default())
    });
    // FlatPark's own prose, from the "About" section. The site has carried that text in
    // two layouts: as the element after an `<h2>About</h2>`, and, since its redesign, in a
    // scrollable block marked `data-about-scroll`, whose heading reads "About this app".
    // The block is preferred because it holds the whole description rather than the lead
    // sentence, and the heading is matched by prefix so a reworded title does not empty
    // every page's about box. What the filter rejects - a section of nothing but a
    // screenshot, say - is no description at all, and the page then says so itself.
    let description = document
        .select(&select("[data-about-scroll]"))
        .map(|body| body.inner_html())
        .chain(
            document
                .select(&select("h2"))
                .find(|heading| {
                    heading
                        .text()
                        .collect::<String>()
                        .trim()
                        .starts_with("About")
                })
                .and_then(|heading| heading.next_sibling_element())
                .map(|body| body.inner_html()),
        )
        .find(|html| crate::markup::description(html).is_some())
        // The same cap as AppStream's: these are somebody else's words too, and a hub
        // that put its whole changelog behind that heading would otherwise be writing
        // our payload for us.
        .map(|html| crate::appstream::capped(&html, crate::appstream::MAX_DESCRIPTION));
    let detail = |label| {
        document
            .select(&select("dt"))
            .find(|term| term.text().collect::<String>().trim() == label)
            .and_then(|term| term.next_sibling_element())
            .filter(|value| value.value().name() == "dd")
    };
    let detail_text = |label| {
        detail(label)
            .map(|value| value.text().collect::<String>().trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let icon = field("/image")
        .and_then(|url| flatpark_media(url, "/icons/"))
        .or_else(|| {
            document
                .select(&select("main img[src]"))
                .filter_map(|img| img.attr("src"))
                .find_map(|url| flatpark_media(url, "/icons/"))
        });
    let mut screenshots = Vec::new();
    for url in document
        .select(&select("main figure img[src]"))
        .filter_map(|img| img.attr("src"))
        .filter_map(|url| flatpark_media(url, "/screenshots/"))
    {
        if !screenshots.contains(&url) {
            screenshots.push(url);
        }
    }

    Some(Rich {
        id: id.to_string(),
        name,
        summary,
        description,
        categories: field("/applicationCategory")
            .and_then(flatpark_category)
            .map(str::to_owned)
            .into_iter()
            .collect(),
        license: detail_text("License"),
        homepage: detail("Website")
            .and_then(|value| value.select(&select("a[href]")).next())
            .and_then(|link| link.attr("href"))
            .and_then(|href| url::Url::parse(href).ok())
            .filter(|url| url.scheme() == "https")
            .map(|url| url.to_string()),
        developer: field("/author/name")
            .map(str::to_owned)
            .or_else(|| detail_text("Developer")),
        icon,
        screenshots: screenshots.clone(),
        // FlatPark's page carries the picture and says nothing about its size, so the card
        // that shows it leaves the room unreserved rather than inventing a shape.
        featured_preview: screenshots.first().cloned().map(|url| Preview {
            url,
            width: 0,
            height: 0,
        }),
        runtime: detail("Runtime")
            .and_then(|value| value.attr("title").map(str::to_owned))
            .or_else(|| detail_text("Runtime")),
        ..Rich::default()
    })
}

fn flatpark_media(value: &str, directory: &str) -> Option<String> {
    let origin = url::Url::parse(FLATPARK_ORIGIN).expect("valid FlatPark origin");
    let url = origin.join(value).ok()?;
    (url.origin() == origin.origin()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().starts_with(directory))
    .then(|| url.to_string())
}

fn flatpark_category(label: &str) -> Option<&'static str> {
    match label {
        "Graphics & Design" => Some("Graphics"),
        "Audio & Video" | "Multimedia" => Some("AudioVideo"),
        "Communication" => Some("Communication"),
        "Development" => Some("Development"),
        "Education" => Some("Education"),
        "Games" => Some("Game"),
        "Internet" | "Network" => Some("Network"),
        "Office" | "Productivity" => Some("Office"),
        "Science" => Some("Science"),
        "System" => Some("System"),
        "Utilities" => Some("Utility"),
        _ => None,
    }
}

/// The part of `Install AniCraft on Linux — Flatpak | FlatPark` that is the name.
fn application_name(title: &str) -> Option<String> {
    let body = title.strip_prefix("Install ")?.split(" on Linux").next()?;
    let name = body.trim();
    (!name.is_empty() && name.len() < 80).then(|| name.to_string())
}

/// FlatPark's own sentence about the application, minus FlatPark's own clause.
fn marketing_stripped(description: &str) -> String {
    for marker in ["Flatpak. ", "FlatPark. ", "Flatpak — ", "FlatPark — "] {
        if let Some(at) = description.find(marker) {
            let tail = description[at + marker.len()..].trim();
            if !tail.is_empty() {
                return tail.to_string();
            }
        }
    }
    description.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A summary in the shape ostree writes: a header, then one entry per ref whose
    /// bytes contain the ref itself. Written by hand rather than captured, because the
    /// thing under test is which refs are applications, not what Flathub's bytes are.
    fn summary() -> Vec<u8> {
        let mut bytes = b"ostree flatpak summary v1".to_vec();
        for (id, kind) in [
            ("org.videolan.VLC", "app"),
            ("app.drey.Dialect", "app"),
            ("org.gimp.GIMP", "app"),
            ("org.freedesktop.Platform", "runtime"),
        ] {
            bytes.extend_from_slice(format!("{kind}/{id}/x86_64/stable 0123abcd").as_bytes());
        }
        bytes
    }

    #[test]
    fn the_refs_that_are_applications_are_the_ones_returned() {
        let ids = refs_in(&summary());
        assert_eq!(
            ids,
            vec!["org.videolan.VLC", "app.drey.Dialect", "org.gimp.GIMP"],
            "in the file's order, with the hub's own capitals kept"
        );
    }

    #[test]
    fn a_picture_from_anywhere_but_the_hub_s_own_cdn_is_not_loaded() {
        assert!(on_the_hub("https://dl.flathub.org/media/x/y.png"));
        assert!(!on_the_hub("http://dl.flathub.org/media/x/y.png"));
        assert!(!on_the_hub("https://example.com/x.png"));
    }

    #[test]
    fn flatpark_s_page_gives_a_name_and_a_one_liner() {
        let html = r#"<html><head>
            <meta property="og:title" content="Install AniCraft on Linux — Flatpak | FlatPark">
            <meta name="description" content="FlatPark. Draw and animate 2D vector art on a timeline.">
            </head><body></body></html>"#;
        let rich = flatpark_document("ai.storyteller.anicraft", html).expect("parses");
        assert_eq!(rich.name, "AniCraft");
        assert_eq!(
            rich.summary, "Draw and animate 2D vector art on a timeline.",
            "upstream's own sentence, minus FlatPark's own clause, full stop and all"
        );
        assert_eq!(rich.developer, None);
    }

    #[test]
    fn flatpark_listing_enriches_the_offer_and_changes_the_refresh_fingerprint() {
        let id = "ai.storyteller.anicraft";
        let html = r#"<script type='application/ld+json'>{bad json}</script>
            <script type='application/ld+json'>{
                "@type":"SoftwareApplication","name":"AniCraft","description":"Animate vector art",
                "image":"/icons/anicraft.png","applicationCategory":"Graphics & Design",
                "author":{"name":"ArtCraft Team"}
            }</script>
            <main><figure><img alt='Stage' src='/screenshots/anicraft.webp'></figure>
            <figure><img src='https://flatpark.org.evil.example/screenshots/anicraft.webp'></figure>
            <h2>About</h2><div><p>Edit keyframes.</p><script>hidden()</script></div>
            <dl><div><dt>License</dt><dd>MIT</dd></div>
            <div><dt>Runtime</dt><dd title='org.freedesktop.Platform//26.08'>Freedesktop</dd></div>
            <div><dt>Website</dt><dd><a href='https://example.com/'>Home</a></dd></div></dl></main>"#;
        let rich = flatpark_document(id, html).expect("listing");
        let offer = rich.offer(&Hub::flatpark());
        assert_eq!(offer.icons, ["https://flatpark.org/icons/anicraft.png"]);
        assert_eq!(offer.categories, ["Graphics"]);
        assert_eq!(offer.license.as_deref(), Some("MIT"));
        assert_eq!(offer.homepage.as_deref(), Some("https://example.com/"));
        assert_eq!(
            offer.runtime.as_deref(),
            Some("org.freedesktop.Platform//26.08")
        );
        assert_eq!(rich.developer.as_deref(), Some("ArtCraft Team"));
        assert_eq!(
            rich.screenshots,
            ["https://flatpark.org/screenshots/anicraft.webp"]
        );
        assert_eq!(
            rich.description
                .as_deref()
                .and_then(crate::markup::description)
                .as_deref(),
            Some("<p>Edit keyframes.</p>")
        );

        let ids = [id.to_owned()];
        let first = BTreeMap::from([(id.to_owned(), rich.clone())]);
        let updated = flatpark_document(id, &html.replace("Edit keyframes.", "Add keyframes."))
            .expect("updated listing");
        let second = BTreeMap::from([(id.to_owned(), updated)]);
        assert_ne!(
            flatpark_fingerprint(&ids, &first),
            flatpark_fingerprint(&ids, &second)
        );

        let mut flathub = Rich {
            icon: Some("https://dl.flathub.org/media/anicraft.png".to_owned()),
            ..Rich::default()
        };
        flathub.fill_missing(&rich);
        assert_eq!(
            flathub.icon.as_deref(),
            Some("https://dl.flathub.org/media/anicraft.png")
        );
        assert_eq!(flathub.description, rich.description);
        assert!(flatpark_media("//other.example/icons/test.png", "/icons/").is_none());
    }

    #[test]
    fn flatpark_s_redesigned_page_still_gives_up_its_description() {
        // The shape the site serves since its redesign: the heading reads "About this
        // app" and the prose sits in a dialog rather than beside the heading.
        let html = r#"<html><body><main>
            <div data-about-section><h2 class="text-xl">About this app</h2>
            <p class="lead">Maintained independently of the AniCraft project.</p></div>
            <div data-about-scroll class="overflow-y-auto"><p>An open-source studio.</p><ul class="list-disc"><li>Vector tools</li></ul></div>
            <h2>Details</h2></main></body></html>"#;
        let rich = flatpark_document("ai.storyteller.anicraft", html).expect("listing");
        assert_eq!(
            rich.description
                .as_deref()
                .and_then(crate::markup::description)
                .as_deref(),
            Some("<p>An open-source studio.</p><ul><li>Vector tools</li></ul>"),
            "the whole description, not the lead sentence, and no layout classes"
        );
    }

    #[test]
    fn a_page_that_stopped_matching_the_shape_still_gives_a_name_from_the_id() {
        let rich = flatpark_document(
            "io.missioncenter.MissionCenter",
            r#"<meta property="og:title" content="Mission Center — FlatPark">"#,
        )
        .expect("a title we cannot read is not a reason to lose the application");
        assert_eq!(
            rich.name, "Mission Center",
            "the id's own last part, titled the way the store titles everything"
        );
    }

    #[test]
    fn a_hub_with_no_summary_contributes_nothing_and_says_so() {
        let feed = gather_one(
            Hub::flatpark(),
            &Gather {
                ids_only: true,
                limit: None,
                fixture: Some(std::path::PathBuf::from("/nonexistent-fixture-directory")),
                enabled: true,
            },
        );
        assert!(feed.ids.is_empty());
        assert!(
            feed.warnings.is_empty(),
            "a missing fixture is not a warning; the caller decides"
        );
    }

    #[test]
    fn a_limit_keeps_the_words_with_the_ids_it_kept() {
        let mut ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let mut rich: BTreeMap<String, Rich> = ["a", "b", "c"]
            .into_iter()
            .map(|id| (id.to_string(), Rich::default()))
            .collect();
        apply_limit(&mut ids, &mut rich, Some(2));
        assert_eq!(ids, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(
            rich.keys().collect::<Vec<_>>(),
            vec!["a", "b"],
            "no words for a dropped id"
        );
        apply_limit(&mut ids, &mut rich, None);
        assert_eq!(ids.len(), 2, "and no limit means no change at all");
    }

    #[test]
    fn a_flatpak_offer_carries_the_hub_s_words_and_no_size() {
        let offer = Rich {
            id: "org.gimp.GIMP".to_string(),
            name: "GIMP".to_string(),
            summary: "Image editor".to_string(),
            description: Some("<p>Everywhere</p>".to_string()),
            license: Some("GPL-3.0+".to_string()),
            icon: Some("https://dl.flathub.org/media/i.png".to_string()),
            ..Default::default()
        }
        .offer(&Hub::flathub());
        assert_eq!(offer.id, "org.gimp.GIMP");
        assert_eq!(offer.remote_key, "flatpak:flathub");
        assert_eq!(offer.branch, "org.gimp.GIMP/x86_64/stable");
        assert_eq!(
            offer.download_size, 0,
            "a hub publishes no size, and zero is unknown"
        );
        assert_eq!(offer.icons, vec!["https://dl.flathub.org/media/i.png"]);
        assert_eq!(offer.scope, Scope::System);
    }

    #[test]
    fn a_gzip_file_that_is_not_one_is_said_so() {
        assert!(gunzip(b"not gzip at all").is_err());
        let compressed = {
            use flate2::Compression;
            use flate2::write::GzEncoder;
            use std::io::Write as _;
            let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(b"<components/>").expect("writes");
            encoder.finish().expect("finishes")
        };
        assert_eq!(gunzip(&compressed).expect("inflates"), b"<components/>");
    }
}
