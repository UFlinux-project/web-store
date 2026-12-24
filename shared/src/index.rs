//! The rows, projected once, in the order the catalogue was written.
//!
//! The browser module could ask `CatalogView` for an entry every time it needs
//! one, but a search over 28,663 entries would then re-project every entry on
//! every keystroke, and the projection allocates a `Vec<String>` for each of six
//! fields. So the projection happens once, when the data arrives, into rows that
//! hold the words already folded and already separated by the field a match in
//! them is worth.
//!
//! The order is the catalogue's order, which `sort_entries` put there:
//! applications, then system tools, then components, each group casefolded by
//! name. Nothing here sorts, which is why a browse on the web is the same list as
//! a browse on the desktop rather than a near miss.

use ufstore_catalog::CatalogView;
use ufstore_catalog::EntryKind;
use ufstore_core::Priority;

use crate::Tile;
use crate::rows;
use crate::tile;
use crate::words;

/// A word found in the entry's name.
pub const IN_NAME: char = '\u{1}';
/// A word found anywhere the entry can be reached by: its name, its summary, its
/// id, the packages that carry it, the commands it puts on the path, its keywords
/// and its categories. The same set `AppEntry::search_terms` returns, because
/// that is what the desktop's index indexes.
pub const IN_TERMS: char = '\u{2}';
/// A word found in the one-line summary.
pub const IN_SUMMARY: char = '\u{3}';

/// One line of the list, with everything a row and a query need already worked
/// out.
pub struct Row {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub kind: EntryKind,
    /// The install command's argument, from the offering the desktop's own
    /// priority list would choose.
    pub package: String,
    /// The source's label, which is the last part of a row's sentence.
    pub origin: String,
    /// The source's key (`apk:main`), which is what a repository chip filters on.
    pub source: String,
    /// The source keys of the offerings *besides* the preferred one, when an entry is
    /// offered more than one way. Empty for almost every row, which is why it is
    /// a `Vec` rather than two booleans - and why it is here at all rather than derived
    /// in the page: a card's badge and a page's second install command both come from it,
    /// and the browser has only what this projection gives it.
    pub also: Vec<Alternative>,
    pub version: String,
    pub download_size: u64,
    /// Upstream's artwork, when the metadata carried a URL.
    pub icon: Option<String>,
    pub letters: String,
    /// The entry's first category, in AppStream's spelling, or `None`.
    pub category: Option<String>,
    /// Whether the entry has more than its summary to say.
    pub described: bool,
    pub(crate) text: SearchText,
}

pub(crate) struct SearchText {
    /// The folded words, in three runs of `" word "` introduced by [`IN_NAME`],
    /// [`IN_TERMS`] and [`IN_SUMMARY`]. One allocation per row rather than three
    /// vectors of small strings, because at 28,663 rows the difference is tens of
    /// megabytes.
    words: String,
    /// Where each run's body starts and ends, in `words`, in the order
    /// [`IN_NAME`], [`IN_TERMS`], [`IN_SUMMARY`]. Kept because finding them means
    /// scanning the blob, and a search scans every row: with the offsets known,
    /// reading a field is a slice.
    bounds: [u32; 6],
}

impl SearchText {
    /// One of the three word runs.
    fn run(&self, field: char) -> &str {
        let which = match field {
            _ if field == IN_NAME => 0,
            _ if field == IN_TERMS => 1,
            _ if field == IN_SUMMARY => 2,
            _ => return "",
        };
        let len = self.words.len();
        let start = (self.bounds[which * 2] as usize).min(len);
        let end = (self.bounds[which * 2 + 1] as usize).max(start).min(len);
        &self.words[start..end]
    }

    /// Whether `word` appears anywhere in the row's words at all, which is one
    /// scan of one string and therefore the cheapest way to say "this row cannot
    /// match".
    ///
    /// Unpadded on purpose: a typed word can be an answer either as a whole word or
    /// as the start of one, and both need it to be a substring somewhere. The
    /// converse is not exact - a word that appears only in the middle of another is
    /// neither - so this can answer yes wrongly, and the field checks that follow
    /// are what actually decide. It cannot answer no wrongly, which is all a
    /// prefilter is for.
    pub(crate) fn anywhere(&self, word: &str) -> bool {
        self.words.contains(word)
    }

    /// Whether `padded` - a folded word with a space either side - is in a run.
    pub(crate) fn has(&self, field: char, padded: &str) -> bool {
        self.run(field).contains(padded)
    }

    /// Whether the typed word is the start of a word of the name, which is the
    /// rule the desktop's prefix field implements by indexing grams. The window is
    /// the store's: two characters to twelve.
    pub(crate) fn starts_with_word(&self, word: &str) -> bool {
        if word.len() < crate::search::MIN_PREFIX || word.len() > crate::search::MAX_PREFIX {
            return false;
        }
        self.run(IN_NAME)
            .split(' ')
            .any(|name_word| !name_word.is_empty() && name_word.starts_with(word))
    }

    /// Whether the whole phrase appears in the name, adjacent and in order.
    pub(crate) fn phrase_in_name(&self, phrase: &str) -> bool {
        self.run(IN_NAME).contains(phrase)
    }
}

impl Row {
    /// The row as a list line. The same function writes the static HTML and the
    /// rows a search draws, so the two cannot look different.
    pub fn html(&self) -> String {
        let icon = match &self.icon {
            Some(url) => Tile::Remote(url),
            None => Tile::Letters(self.letters.clone()),
        };
        rows::row_html(rows::RowText {
            id: &self.id,
            name: &self.name,
            summary: &self.summary,
            kind: self.kind,
            version: &self.version,
            download_size: self.download_size,
            origin: &self.origin,
            tile: &icon.html(),
        })
    }

    /// The same entry as a card: the tile, the name, the one-line summary, and one
    /// badge if provenance is worth a badge.
    ///
    /// Deliberately not the row with more room. Version, size and repository are facts
    /// about *installing*, and on a grid of ninety tiles they are wallpaper - so they
    /// move to the page behind the card, where one of each is a fact again. The tile and
    /// the escaping rules are shared with [`Row::html`] for the same reason the row is
    /// shared: two densities must not disagree about what a name is.
    pub fn card_html_at(&self, root: &str) -> String {
        let icon = match &self.icon {
            Some(url) => Tile::Remote(url),
            None => Tile::Letters(self.letters.clone()),
        };
        rows::card_html_at(
            rows::CardText {
                id: &self.id,
                name: &self.name,
                summary: &self.summary,
                tile: &icon.html_with_fallback(&self.letters),
                badge: None,
            },
            root,
        )
    }

    /// Whether the command that installs this row is `apk add`.
    pub fn is_apk(&self) -> bool {
        self.source.starts_with("apk:")
    }

    /// The hub this row is offered by *as well*, when it is both a package and a
    /// sandboxed flatpak.
    pub fn also_flatpak(&self) -> Option<&Alternative> {
        self.also
            .iter()
            .find(|other| other.source.starts_with("flatpak:"))
    }

    /// Every way this row is installed by `flatpak install`, preferred first: the hub's
    /// source key and the ref that hub publishes.
    pub fn flatpak_offerings(&self) -> Vec<(&str, &str)> {
        let mut found: Vec<(&str, &str)> = Vec::new();
        if !self.is_apk() {
            found.push((self.source.as_str(), branch_id(&self.package)));
        }
        found.extend(
            self.also
                .iter()
                .filter(|other| other.source.starts_with("flatpak:"))
                .map(|other| (other.source.as_str(), other.package.as_str())),
        );
        found
    }
}

/// Another way to install the same program, beside the one the row chooses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Alternative {
    /// `flatpak:flathub`.
    pub source: String,
    /// The name this way takes: the package name for an apk, and for a flatpak the hub's
    /// own spelling of the component id. Not [`Row::id`], which is the catalogue's
    /// case-folded key: `flatpak install` asks a repository for a ref, and the hub's ref
    /// keeps its capitals, so a command built from the key installs nothing.
    pub package: String,
}

/// `org.gimp.GIMP/x86_64/stable` in the form `flatpak install` takes: `org.gimp.GIMP`.
fn branch_id(branch: &str) -> &str {
    branch.split('/').next().unwrap_or(branch)
}

/// Every row of a catalogue, in the catalogue's order.
pub struct Rows {
    pub items: Vec<Row>,
    pub built_at: i64,
}

impl Rows {
    /// Projects a catalogue. `view` may be the whole thing or the application
    /// slice; the code cannot tell, and does not need to.
    pub fn from_view(view: &CatalogView<'_>) -> Self {
        let priority = Priority::default_order();
        let mut items = Vec::with_capacity(view.len());
        for index in 0..view.len() {
            // A row that will not project is skipped, as the desktop's indexer
            // skips it: one unreadable entry is a smaller failure than no list.
            let Some(entry) = view.entry_at(index) else {
                continue;
            };
            let Some(offer) = entry.preferred(&priority, None) else {
                continue;
            };
            let text = search_text(&entry, &offer.package);
            let icon = match tile(&entry.name, &entry.icons) {
                Tile::Remote(url) => Some(url.to_string()),
                Tile::Letters(_) => None,
            };
            // Every way but the chosen one. Deduplicated because an entry offered as
            // flatpaks by both hubs would otherwise print the badge twice.
            let mut also: Vec<Alternative> = entry
                .offerings
                .iter()
                .filter(|other| other.source_key != offer.source_key)
                .map(|other| Alternative {
                    source: other.source_key.clone(),
                    package: branch_id(&other.package).to_string(),
                })
                .collect();
            also.sort();
            also.dedup();
            items.push(Row {
                id: entry.id.as_str().to_string(),
                letters: crate::monogram(&entry.name),
                name: entry.name.clone(),
                summary: entry.summary.clone(),
                kind: entry.kind,
                package: offer.package.clone(),
                origin: offer.origin_label().to_string(),
                source: offer.source_key.clone(),
                also,
                version: offer.version.clone(),
                download_size: offer.download_size,
                icon,
                category: entry.categories.first().cloned(),
                described: entry.description.is_some(),
                text,
            });
        }
        Self {
            items,
            built_at: view.built_at(),
        }
    }

    /// The rows of one kind, in file order: what the browse list is.
    pub fn browse(&self, applications_only: bool) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, row)| !applications_only || row.kind.exploriable())
            .map(|(index, _)| index)
            .collect()
    }
}

/// Writes `" word "` for every word, under a marker character, and returns where
/// the body began and ended so the caller can record it.
pub fn push_run(out: &mut String, field: char, list: &[String]) -> (u32, u32) {
    out.push(field);
    let start = u32::try_from(out.len()).unwrap_or(u32::MAX);
    for word in list {
        out.push(' ');
        out.push_str(word);
    }
    out.push(' ');
    (start, u32::try_from(out.len()).unwrap_or(u32::MAX))
}

impl Row {
    /// A row with its words already assembled, for the tests in this workspace *and* in
    /// the build crate: a test that wants to ask what a shelf resolves to or what a badge
    /// a row earns needs a row, and building one from a catalogue means fetching one.
    ///
    /// Hidden from the documentation rather than behind `cfg(test)`, because the build
    /// crate is a different crate and `cfg(test)` does not reach it. It costs the browser
    /// module a few hundred bytes it never calls.
    #[doc(hidden)]
    pub fn stub(
        name: &str,
        summary: &str,
        kind: EntryKind,
        category: Option<&str>,
        words: String,
    ) -> Self {
        Self {
            id: "pkg.example".into(),
            name: name.into(),
            summary: summary.into(),
            kind,
            package: "example".into(),
            origin: "Alpine".into(),
            source: "apk:main".into(),
            also: Vec::new(),
            version: "1.0".into(),
            download_size: 1024,
            icon: None,
            letters: crate::monogram(name),
            category: category.map(str::to_string),
            described: false,
            text: SearchText {
                bounds: bounds_of(&words),
                words,
            },
        }
    }
}

/// Where the three runs of an assembled blob begin and end.
///
/// Only the test constructors need this: a real row learns its bounds as it is
/// written, and finding them again means re-reading the blob.
#[doc(hidden)]
fn bounds_of(words: &str) -> [u32; 6] {
    let end = u32::try_from(words.len()).unwrap_or(u32::MAX);
    let mut marks = [end; 3];
    for (position, ch) in words.char_indices() {
        let at = u32::try_from(position).unwrap_or(u32::MAX);
        match ch {
            c if c == IN_NAME => marks[0] = at,
            c if c == IN_TERMS => marks[1] = at,
            c if c == IN_SUMMARY => marks[2] = at,
            _ => {}
        }
    }
    [
        marks[0] + 1,
        marks[1],
        marks[1] + 1,
        marks[2],
        marks[2] + 1,
        end,
    ]
}

fn search_text(entry: &ufstore_catalog::AppEntry, package: &str) -> SearchText {
    let name_words = words(&entry.name);
    let summary_words = words(&entry.summary);
    let mut terms: Vec<String> = name_words.clone();
    terms.extend(summary_words.iter().cloned());
    terms.extend(words(entry.id.as_str()));
    terms.extend(words(package));
    terms.extend(entry.commands.iter().flat_map(|command| words(command)));
    terms.extend(entry.keywords.iter().flat_map(|keyword| words(keyword)));
    terms.extend(entry.categories.iter().flat_map(|c| words(c)));
    terms.sort();
    terms.dedup();

    let mut run = String::new();
    let (name_start, name_end) = push_run(&mut run, IN_NAME, &name_words);
    let (terms_start, terms_end) = push_run(&mut run, IN_TERMS, &terms);
    let (summary_start, summary_end) = push_run(&mut run, IN_SUMMARY, &summary_words);

    SearchText {
        bounds: [
            name_start,
            name_end,
            terms_start,
            terms_end,
            summary_start,
            summary_end,
        ],
        words: run,
    }
}

struct Key {
    index: usize,
    category: Option<String>,
    source: String,
    text: SearchText,
}

/// The browser keeps the wire catalogue and builds the folded search fields
/// only on the first query. Card data lives only for one visible row.
pub struct Browser {
    bytes: Vec<u8>,
    keys: std::cell::OnceCell<Vec<Key>>,
    browse: Vec<usize>,
}

impl Browser {
    pub fn open(bytes: Vec<u8>) -> Result<Self, String> {
        let view = CatalogView::open(&bytes)?;
        let browse = (0..view.len())
            .filter(|&i| view.row_at(i).is_some_and(|row| row.kind.exploriable()))
            .collect();
        Ok(Self {
            bytes,
            browse,
            keys: Default::default(),
        })
    }

    pub fn matching(&self, query: &crate::search::Query) -> Vec<usize> {
        if query.is_empty() {
            return self.browse.clone();
        }
        let keys = self.keys.get_or_init(|| {
            let view = CatalogView::open(&self.bytes).expect("validated immutable catalogue");
            let priority = Priority::default_order();
            self.browse
                .iter()
                .filter_map(|&index| {
                    let entry = view.entry_at(index)?;
                    let offer = entry.preferred(&priority, None)?;
                    Some(Key {
                        index,
                        source: offer.source_key.clone(),
                        category: entry.categories.first().cloned(),
                        text: search_text(&entry, &offer.package),
                    })
                })
                .collect()
        });
        crate::search::rank(
            keys.iter().map(|key| {
                (
                    key.index,
                    key.category.as_deref(),
                    key.source.as_str(),
                    &key.text,
                )
            }),
            query,
        )
        .into_iter()
        .map(|h| h.row)
        .collect()
    }

    pub fn cards(&self, indices: &[usize], root: &str) -> String {
        let view = CatalogView::open(&self.bytes).expect("validated immutable catalogue");
        let mut html = String::new();
        for &index in indices {
            let Some(entry) = view.entry_at(index) else {
                continue;
            };
            let icon = tile(&entry.name, &entry.icons);
            let image = icon.html_with_fallback(&crate::monogram(&entry.name));
            if !html.is_empty() {
                html.push('\n');
            }
            html.push_str(&rows::card_html_at(
                rows::CardText {
                    id: entry.id.as_str(),
                    name: &entry.name,
                    summary: &entry.summary,
                    tile: &image,
                    badge: None,
                },
                root,
            ));
        }
        html
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, summary: &str, extra: &[&str]) -> Row {
        let name_words = words(name);
        let summary_words = words(summary);
        let mut terms: Vec<String> = name_words.clone();
        terms.extend(summary_words.iter().cloned());
        terms.extend(extra.iter().flat_map(|text| words(text)));
        terms.sort();
        terms.dedup();
        let mut run = String::new();
        let a = push_run(&mut run, IN_NAME, &name_words);
        let b = push_run(&mut run, IN_TERMS, &terms);
        let c = push_run(&mut run, IN_SUMMARY, &summary_words);
        Row {
            id: "pkg.example".into(),
            name: name.into(),
            summary: summary.into(),
            kind: EntryKind::Application,
            package: "example".into(),
            origin: "Alpine".into(),
            source: "apk:main".into(),
            also: Vec::new(),
            version: "1.0".into(),
            download_size: 1024,
            icon: None,
            letters: crate::monogram(name),
            category: None,
            described: false,
            text: SearchText {
                bounds: [a.0, a.1, b.0, b.1, c.0, c.1],
                words: run,
            },
        }
    }

    #[test]
    fn each_field_is_read_on_its_own() {
        let row = row("Text Editor", "edits text files", &["vi"]);
        assert!(row.text.has(IN_NAME, " text "));
        assert!(!row.text.has(IN_SUMMARY, " editor "));
        assert!(row.text.has(IN_SUMMARY, " files "));
        assert!(row.text.has(IN_TERMS, " vi "));
        assert!(!row.text.has(IN_TERMS, " nothing "));
    }

    #[test]
    fn a_prefix_finds_a_name_word_but_not_a_summary_word() {
        let row = row("Text Editor", "edits text files", &[]);
        assert!(row.text.starts_with_word("edi"));
        assert!(!row.text.starts_with_word("file"));
        assert!(!row.text.starts_with_word("t"));
    }

    #[test]
    fn a_phrase_is_only_a_phrase_when_the_words_are_adjacent() {
        let row = row("Text Editor", "edits text files", &[]);
        assert!(row.text.phrase_in_name(" text editor "));
        assert!(!row.text.phrase_in_name(" editor text "));
    }
}
