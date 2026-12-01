//! The row, in markup and in words.
//!
//! `kind_label` and the sentence under a name are transcribed from
//! `uflinux-software/src/ui/row.rs` rather than invented, so the web row says
//! what the desktop row says. The transcription is a debt, not a design: the
//! right home for those two functions is `ufstore-catalog`, next to
//! `Offering::summary_line`, which already carries the same facts in a different
//! order. When they move, this file imports them and the copy goes away.

use ufstore_catalog::EntryKind;
use ufstore_catalog::entry::human_bytes;

use crate::index::Row;
use ufstore_core::Scope;

use crate::Tile;
use crate::category_label;
use crate::esc;

/// The label for a kind, in the words the store uses.
pub fn kind_label(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Application => "Application",
        EntryKind::Utility => "System tool",
        EntryKind::Component => "Component",
    }
}

/// The words for a flatpak installation, on a row that chooses one.
pub fn scope_label(scope: Scope) -> &'static str {
    match scope {
        Scope::System => "for all users",
        Scope::User => "for this user only",
    }
}

/// Everything a row prints.
pub struct RowText<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub summary: &'a str,
    pub kind: EntryKind,
    pub version: &'a str,
    pub download_size: u64,
    pub origin: &'a str,
    /// The icon area, already markup: see [`crate::Tile::html`].
    pub tile: &'a str,
}

/// The sentence under a name: what version, what it costs to get, from where.
///
/// The same three facts as [`RowText`]'s fields, in the order the desktop's row
/// puts them, with the same separator. A row that said "12.3 MB" where the
/// desktop says "12.3 MB to download" is the sort of difference nobody notices
/// and everybody trusts less.
pub fn version_line(version: &str, download_size: u64, origin: &str) -> String {
    format!(
        "version {version} · {} to download · {origin}",
        human_bytes(download_size)
    )
}

/// One row of the list, as the list shows it.
///
/// The whole row is the link, including the capsule: a row is one thing to
/// click, and a nested link inside a link is invalid markup that browsers
/// rescue and screen readers announce twice.
pub fn row_html(row: RowText<'_>) -> String {
    let detail = version_line(row.version, row.download_size, row.origin);
    let summary = if row.summary.is_empty() {
        String::new()
    } else {
        format!("{} · ", esc(row.summary))
    };
    let page = page_path(row.id);
    format!(
        "<li class=\"row\"><a class=\"row-link\" href=\"{page}\">{tile}\
         <span class=\"row-text\"><span class=\"row-name\">{name}</span>\
         <span class=\"row-line\">{summary}{detail}</span></span>\
         <span class=\"capsule\">{kind}</span></a></li>",
        kind = kind_label(row.kind),
        tile = row.tile,
        name = esc(row.name),
    )
}

/// The file an entry's page is written to, relative to the site root.
///
/// Component ids are already lowercase and dotted or hyphenated, so the only
/// characters that need replacing are the ones a path cannot carry. Nothing else
/// is mangled: `org.gimp.GIMP` becomes `org.gimp.GIMP.html`, which a person
/// reading a URL can recognise.
pub fn page_path(id: &str) -> String {
    let safe: String = id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '-'
            }
        })
        .collect();
    format!("app/{safe}.html")
}

/// One chip: what it filters, what it says, how many it holds, and where its
/// static page lives.
pub struct Chip<'a> {
    /// The filter token, `category:Utility` or `source:apk:main`, or `None` for
    /// "everything". The browser module reads this off the chip and re-filters.
    pub filter: Option<&'a str>,
    /// The page to go to with no JavaScript at all, relative to the site root.
    pub href: &'a str,
    pub label: &'a str,
    pub count: usize,
}

/// The chip row.
///
/// Counts are of the catalogue, not of the current query, which is what Explore
/// does and what makes the row static: a card whose number changed under a
/// keystroke would imply the site had re-read the repositories.
///
/// A chip is a link to a generated page, so it works before the browser module
/// loads and can be pasted to somebody as a URL; the module intercepts the click
/// and re-filters in place.
pub fn chips_html(chips: &[Chip<'_>], selected: Option<&str>) -> String {
    let mut out = String::from("<div class=\"chips\" role=\"group\" aria-label=\"Categories\">");
    for chip in chips {
        let chosen = chip.filter == selected;
        out.push_str(&format!(
            "<a class=\"chip{}\" href=\"{}\"{}{}><span>{}</span><span class=\"count\">{}</span></a>",
            if chosen { " chosen" } else { "" },
            esc(chip.href),
            match chip.filter {
                Some(token) => format!(" data-filter=\"{}\"", esc(token)),
                None => String::new(),
            },
            if chosen { " aria-current=\"true\"" } else { "" },
            esc(chip.label),
            chip.count,
        ));
    }
    out.push_str("</div>");
    out
}

/// One value a chip offers, and the page generated for it.
#[derive(Debug, PartialEq, Eq)]
pub struct Filter {
    /// What the chip carries and what a query filters on.
    pub token: String,
    /// The words on the chip.
    pub label: String,
    /// The directory its page is written to, relative to the site root.
    pub directory: String,
    pub count: usize,
}

/// The filters this catalogue earns, biggest first.
///
/// Categories when the data has any - which Alpine's indexes do not, since they
/// publish no AppStream next to them - and otherwise the repositories, which every
/// row already names as its last words. A chip row that would be empty is worse
/// than no chip row: it is a strip of the page that does nothing.
pub fn filters(rows: &[Row]) -> Vec<Filter> {
    let categories = crate::category_counts(
        rows.iter()
            .filter_map(|row| row.category.clone())
            .collect::<Vec<_>>(),
    );
    if !categories.is_empty() {
        return categories
            .into_iter()
            .map(|(id, label, count)| Filter {
                token: crate::search::in_category(&id),
                directory: format!("category/{id}"),
                label,
                count,
            })
            .collect();
    }
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for row in rows {
        *counts.entry(row.source.clone()).or_default() += 1;
    }
    let mut ordered: Vec<Filter> = counts
        .into_iter()
        .map(|(key, count)| Filter {
            token: crate::search::in_source(&key),
            directory: format!("source/{}", key.replace(':', "-")),
            label: source_label(&key),
            count,
        })
        .collect();
    ordered.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.label.cmp(&right.label))
    });
    ordered
}

/// A source key as a person would write it: `apk:main` is Alpine's `main`.
fn source_label(key: &str) -> String {
    let tail = key.rsplit(':').next().unwrap_or(key);
    match tail {
        "main" | "community" | "testing" => format!("Alpine {tail}"),
        other => crate::title_case(other),
    }
}

/// The whole chip row: `All applications` first, then one chip per filter.
///
/// Empty when there is nothing to offer. One filter is also nothing to offer: a
/// chip that can only say "the list you are looking at" is a button that does
/// nothing, and a row of two chips saying the same number twice is worse.
pub fn chips(prefix: &str, filters: &[Filter], total: usize, selected: Option<&str>) -> String {
    if filters.len() < 2 {
        return String::new();
    }
    let mut entries: Vec<(Option<String>, String, String, usize)> = Vec::new();
    entries.push((
        None,
        prefix.to_string(),
        "All applications".to_string(),
        total,
    ));
    for filter in filters {
        entries.push((
            Some(filter.token.clone()),
            format!("{prefix}{}/", filter.directory),
            filter.label.clone(),
            filter.count,
        ));
    }
    let chips: Vec<Chip<'_>> = entries
        .iter()
        .map(|(token, href, label, count)| Chip {
            filter: token.as_deref(),
            href,
            label,
            count: *count,
        })
        .collect();
    chips_html(&chips, selected)
}

/// The box where the desktop would have an Install button.
pub fn install_html(package: &str) -> String {
    let command = format!("apk add {package}");
    format!(
        "<p class=\"install\"><code>{}</code><button type=\"button\" class=\"copy\" \
         data-copy=\"{}\">Copy</button></p>",
        esc(&command),
        esc(&command),
    )
}

/// Escapes a value that goes in a URL query.
pub fn attr(value: &str) -> String {
    value
        .chars()
        .flat_map(|ch| match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' | '~' => vec![ch],
            ' ' => vec!['+'],
            other => format!("%{:02X}", other as u32)
                .chars()
                .collect::<Vec<char>>(),
        })
        .collect()
}

/// The label for a category, re-exported where the page builder wants it.
pub fn category_word(category: &str) -> String {
    category_label(category)
}

/// The tile for a row, so a caller with an entry and no [`Tile`] can render one.
pub fn tile_html(tile: &Tile<'_>) -> String {
    tile.html()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Row;
    use crate::search::in_category;
    use ufstore_catalog::EntryKind;

    /// A row with no words indexed, which is enough for a filter or a chip.
    fn row(name: &str, summary: &str, category: Option<&str>) -> Row {
        Row::for_test(
            name,
            summary,
            EntryKind::Application,
            category,
            String::new(),
        )
    }

    fn text<'a>(id: &'a str, name: &'a str, summary: &'a str, tile: &'a str) -> RowText<'a> {
        RowText {
            id,
            name,
            summary,
            kind: EntryKind::Application,
            version: "1.2.3",
            download_size: 3_670_016,
            origin: "Alpine",
            tile,
        }
    }

    #[test]
    fn a_row_says_version_size_and_source() {
        let html = row_html(text("org.gimp.GIMP", "GIMP", "Image editor", "<i/>"));
        assert!(html.contains("href=\"app/org.gimp.GIMP.html\""));
        assert!(
            html.contains("Image editor · version 1.2.3 · 3.5 MiB to download · Alpine"),
            "{html}"
        );
        assert!(html.contains("<span class=\"capsule\">Application</span>"));
    }

    #[test]
    fn a_row_with_no_summary_does_not_open_with_a_separator() {
        let html = row_html(text("pkg.firefox", "firefox", "", "<i/>"));
        assert!(html.contains("class=\"row-line\">version 1.2.3"));
    }

    #[test]
    fn a_summary_cannot_break_the_row() {
        let html = row_html(text("pkg.x", "X", "a <b> & c", "<i/>"));
        assert!(html.contains("a &lt;b&gt; &amp; c"));
    }

    #[test]
    fn an_id_with_path_characters_stays_in_one_file() {
        assert_eq!(page_path("org.gimp.GIMP"), "app/org.gimp.GIMP.html");
        assert_eq!(page_path("a/b?c"), "app/a-b-c.html");
    }

    #[test]
    fn chips_are_labelled_with_counts_and_the_chosen_one_is_marked() {
        let rows = vec![
            row("Calculator", "counts", Some("Utility")),
            row("GIMP", "images", Some("Graphics")),
            row("Calculator", "counts", Some("Utility")),
        ];
        let offered = filters(&rows);
        assert_eq!(
            offered
                .iter()
                .map(|f| (f.label.as_str(), f.count))
                .collect::<Vec<_>>(),
            vec![("Utilities", 2), ("Graphics", 1)]
        );
        let html = chips("./", &offered, 3, None);
        assert!(html.contains("All applications</span><span class=\"count\">3"));
        assert!(html.contains("href=\"./category/Utility/\""));
        assert!(html.contains("data-filter=\"category:Utility\""));
        let chosen = chips("./", &offered, 3, Some(&in_category("Utility")));
        assert!(chosen.contains("class=\"chip chosen\""));
        assert!(chosen.contains("aria-current=\"true\""));
    }

    #[test]
    fn a_catalogue_with_no_categories_offers_its_repositories_instead() {
        let rows = vec![row("Firefox", "browser", None), row("GIMP", "images", None)];
        let offered = filters(&rows);
        assert_eq!(offered.len(), 1, "both rows came from apk:main");
        assert_eq!(offered[0].label, "Alpine main");
        assert_eq!(offered[0].token, "source:apk:main");
        assert_eq!(offered[0].directory, "source/apk-main");
        assert_eq!(
            chips("./", &offered, 2, None),
            "",
            "one repository is not a choice a person has"
        );
    }

    #[test]
    fn one_filter_is_no_filter_at_all() {
        let one = vec![Filter {
            token: "source:apk:main".into(),
            label: "Alpine main".into(),
            directory: "source/apk-main".into(),
            count: 40,
        }];
        assert_eq!(chips("./", &[], 0, None), "", "nothing to offer");
        assert_eq!(
            chips("./", &one, 40, None),
            "",
            "one chip that can only name the current list is not a choice"
        );
    }

    #[test]
    fn a_query_value_is_escaped_for_a_url() {
        assert_eq!(attr("Sound and video"), "Sound+and+video");
        assert_eq!(attr("C++"), "C%2B%2B");
    }
}
