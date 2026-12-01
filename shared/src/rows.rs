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
    // A hub's own metadata publishes no size - the ostree summary carries a checksum
    // and a timestamp and nothing else - so zero means *nobody knows*, and a row that
    // said `0 B to download` would be a row inventing a number to look complete.
    let size = if download_size == 0 {
        String::new()
    } else {
        format!("{} to download · ", human_bytes(download_size))
    };
    format!("version {version} · {size}{origin}")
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

/// Everything a card prints: less than a row, on purpose.
pub struct CardText<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub summary: &'a str,
    /// The icon area, already markup: see [`crate::Tile::html`].
    pub tile: &'a str,
    /// The one badge, from [`provenance`], or `None` for no badge.
    pub badge: Option<&'a str>,
}

/// One card of the grid.
///
/// The whole card is the link, as in [`row_html`]: a card with a link inside it is
/// markup a browser has to rescue and a screen reader announces twice.
pub fn card_html(card: CardText<'_>) -> String {
    card_html_at(card, "")
}

pub fn card_html_at(card: CardText<'_>, root: &str) -> String {
    let page = format!("{root}{}", page_path(card.id));
    let summary = if card.summary.is_empty() {
        String::new()
    } else {
        format!("<span class=\"card-summary\">{}</span>", esc(card.summary))
    };
    let badge = match card.badge {
        Some(label) => format!("<span class=\"badge\">{}</span>", esc(label)),
        None => String::new(),
    };
    format!(
        "<li class=\"card\"><a class=\"card-link\" href=\"{page}\">{tile}\
         <span class=\"card-name\">{name}</span>{badge}{summary}</a></li>",
        tile = card.tile,
        name = esc(card.name),
    )
}

/// The one badge a card is allowed, and only when provenance is a fact worth spending
/// a badge on.
///
/// Three cases qualify. Our own applications, because a storefront that hides which
/// programs it writes itself is not telling you anything about itself. An entry offered
/// both ways, because the choice is real and the card is where you learn to look for it.
/// And an entry that is only a hub's, because *sandboxed, from somebody else* changes
/// what installing means. Everything else - the twenty thousand Alpine packages - gets
/// nothing: a badge every card wears is a badge nobody reads, and a grid that says
/// *Alpine Linux* ninety times is a storefront saying *Android* on every tile.
pub fn provenance(row: &Row) -> Option<String> {
    if row.source == "apk:uflinux-apps" {
        return Some("From the project".to_string());
    }
    if row.also_flatpak().is_some() {
        return Some("Two ways to install".to_string());
    }
    if row.is_apk() {
        return None;
    }
    // A hub's own row: the hub's name is the interesting fact, and `row.origin`
    // already carries it in the store's own words.
    (!row.origin.is_empty()).then(|| row.origin.clone())
}

/// The file an entry's page is written to, relative to the site root.
///
/// Component ids are already lowercase and dotted or hyphenated, so the only
/// characters that need replacing are the ones a path cannot carry. Nothing else
/// is mangled: Flathub's `org.gimp.GIMP` is filed under `org.gimp.gimp` and so becomes
/// `org.gimp.gimp.html`, which a person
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
            label: source_word(&key),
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

/// A source key as a person would write it: `apk:main` is Alpine's `main`,
/// `flatpak:flathub` is Flathub. Public because a detail page names the hub an entry
/// comes from, and a page that printed `flatpak:flathub` would be printing a key.
pub fn source_word(key: &str) -> String {
    let tail = key.rsplit(':').next().unwrap_or(key);
    match tail {
        "main" | "community" | "testing" => format!("Alpine {tail}"),
        "flathub" => "Flathub".to_string(),
        "flatpark" => "FlatPark".to_string(),
        "uflinux" => "UFlinux system".to_string(),
        "uflinux-apps" => "UFlinux apps".to_string(),
        other => crate::title_case(other),
    }
}

/// How many chips a row is allowed to be.
///
/// Flathub alone brings seventy AppStream categories, and a strip of seventy chips is
/// not navigation, it is the list again with extra steps. The dozen biggest are what a
/// reader would pick; the rest stay reachable by search and by URL, and a category page
/// still prints its own chip whatever its size.
const MAX_CHIPS: usize = 12;

/// The whole chip row: `All applications` first, then one chip per filter.
///
/// Empty when there is nothing to offer. One filter is also nothing to offer: a
/// chip that can only say "the list you are looking at" is a button that does
/// nothing, and a row of two chips saying the same number twice is worse. At most
/// [`MAX_CHIPS`] filters are printed, plus the page's own.
pub fn chips(prefix: &str, filters: &[Filter], total: usize, selected: Option<&str>) -> String {
    if filters.len() < 2 {
        return String::new();
    }
    let mut shown: Vec<&Filter> = filters.iter().take(MAX_CHIPS).collect();
    if let Some(token) = selected.filter(|token| !shown.iter().any(|filter| &filter.token == token))
    {
        // A page's own chip, however small its category. A category page that does not
        // show which category it is would be a page that does not know what it is.
        shown.extend(filters.iter().find(|filter| filter.token == token));
    }
    let mut entries: Vec<(Option<String>, String, String, usize)> = Vec::new();
    entries.push((
        None,
        prefix.to_string(),
        "All applications".to_string(),
        total,
    ));
    for filter in shown {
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
///
/// One command for a package, one for a flatpak, two for an application the catalogue
/// knows both ways - and the two-commands case is the reason the box is a list rather
/// than a sentence: the choice is real, and a page that picked for you would be the site
/// guessing what you wanted.
///
/// Under them, the deep link. It is the difference between a mirror and a storefront -
/// a link that raises `uflinux-software` on this application - and it goes *under* the
/// command and not in its place, because on a machine without the handler it does
/// nothing at all, and a page that dressed it as the primary action would be the first
/// thing on this site to lie about what it offers.
pub fn install_html(row: &Row) -> String {
    let mut commands: Vec<String> = Vec::new();
    if row.is_apk() {
        commands.push(format!("apk add {}", row.package));
    }
    for (key, package) in row.flatpak_offerings() {
        commands.push(format!("flatpak install {} {}", remote_name(key), package));
    }
    let lines = commands
        .iter()
        .map(|command| {
            format!(
                "<span class=\"command\"><code>{}</code><button type=\"button\" class=\"copy\" \
                 data-copy=\"{}\">Copy</button></span>",
                esc(command),
                esc(command),
            )
        })
        .collect::<Vec<_>>()
        .join("");
    format!(
        "<div class=\"install\">{lines}<p class=\"raise\">\
         <a href=\"uflinux://install/{id}\">Open in Software</a> on a machine running UFlinux.</p>\
         </div>",
        lines = lines,
        id = attr(&row.id),
    )
}

/// `flatpak:flathub` as the word `flatpak install` wants: `flathub`.
fn remote_name(key: &str) -> &str {
    key.rsplit(':').next().unwrap_or(key)
}

/// The command a page prints for one row, in words the terminal accepts.
pub fn install_commands(row: &Row) -> Vec<String> {
    let mut commands = Vec::new();
    if row.is_apk() {
        commands.push(format!("apk add {}", row.package));
    }
    for (key, package) in row.flatpak_offerings() {
        commands.push(format!("flatpak install {} {}", remote_name(key), package));
    }
    commands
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
    use crate::index::{Alternative, Row};
    use crate::search::in_category;
    use ufstore_catalog::EntryKind;

    /// A row with no words indexed, which is enough for a filter or a chip.
    fn row(name: &str, summary: &str, category: Option<&str>) -> Row {
        Row::stub(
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
    fn a_hundred_categories_are_a_wall_of_chips_so_the_row_prints_a_dozen() {
        let offered: Vec<Filter> = (0..70)
            .map(|index| Filter {
                token: format!("category:Cat{index}"),
                label: format!("Category {index}"),
                directory: format!("category/Cat{index}"),
                count: 1000 - index,
            })
            .collect();
        let html = chips("./", &offered, 4000, None);
        assert_eq!(
            html.matches("<a class=\"chip").count(),
            MAX_CHIPS + 1,
            "the row, plus All applications: {html}"
        );
        assert!(html.contains("Category 0"), "the biggest are printed");
        assert!(
            !html.contains("Category 20"),
            "and a category nobody reaches from the row is a page, not a chip"
        );
        // A small category's own page still knows which page it is.
        let small = chips("./", &offered, 4000, Some("category:Cat69"));
        assert!(small.contains("category/Cat69"), "{small}");
        assert!(small.contains("class=\"chip chosen\""), "marked as chosen");
        assert_eq!(
            small.matches("<a class=\"chip").count(),
            MAX_CHIPS + 2,
            "the dozen, the page's own, and All applications"
        );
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

    /// A row built for the card tests, because a badge depends on fields the search
    /// tests never set.
    fn card_row(source: &str, also: &[&str], origin: &str) -> Row {
        let mut row = row("GIMP", "Image editor", None);
        row.source = source.to_string();
        // The chosen offering's own name: a package name for an apk row, the hub's ref
        // for a hub row, because that is what the install command prints.
        if !source.starts_with("apk:") {
            row.package = format!("{}/x86_64/stable", row.id);
        }
        row.also = also
            .iter()
            .map(|key| Alternative {
                source: (*key).to_string(),
                // A test row's hub spells the id the way the test wrote it, capitals and
                // all: that spelling is the whole reason this field exists.
                package: row.id.clone(),
            })
            .collect();
        row.origin = origin.to_string();
        row
    }

    #[test]
    fn an_install_command_names_the_ref_the_hub_publishes_not_the_catalogue_s_key() {
        let mut row = card_row("apk:main", &["flatpak:flathub"], "Alpine Linux");
        // The catalogue files the entry under a case-folded key; the hub's ref keeps the
        // capitals, and `flatpak install` asks the repository for the ref.
        row.id = "org.gimp.gimp".to_string();
        row.also[0].package = "org.gimp.GIMP".to_string();
        let html = install_html(&row);
        assert!(
            html.contains("flatpak install flathub org.gimp.GIMP"),
            "a command built from the key installs nothing: {html}"
        );
        assert!(
            html.contains("uflinux://install/org.gimp.gimp"),
            "and the deep link uses the key, which is what the desktop looks up: {html}"
        );
    }

    #[test]
    fn a_card_carries_the_name_the_summary_and_nothing_else_but_the_badge() {
        let html = card_html(CardText {
            id: "org.gimp.GIMP",
            name: "GIMP",
            summary: "Image editor",
            tile: "<i/>",
            badge: Some("Two ways to install"),
        });
        assert!(html.contains("href=\"app/org.gimp.GIMP.html\""), "{html}");
        assert!(html.contains("class=\"card-name\">GIMP</span>"));
        assert!(html.contains("class=\"card-summary\">Image editor</span>"));
        assert!(html.contains("class=\"badge\">Two ways to install</span>"));
        assert!(
            !html.contains("version"),
            "a card that states a version is a row with more room: {html}"
        );
        assert!(!html.contains("MiB"), "and no size either");
    }

    #[test]
    fn a_card_with_no_badge_prints_no_empty_badge() {
        let html = card_html(CardText {
            id: "pkg.htop",
            name: "htop",
            summary: "",
            tile: "<i/>",
            badge: None,
        });
        assert!(!html.contains("badge"), "{html}");
        assert!(!html.contains("card-summary"), "and no empty summary line");
    }

    #[test]
    fn a_badge_is_only_worn_when_provenance_is_a_fact() {
        assert_eq!(
            provenance(&card_row("apk:uflinux-apps", &[], "UFLinux apps")).as_deref(),
            Some("From the project"),
            "a storefront says which programs it writes itself"
        );
        assert_eq!(
            provenance(&card_row("apk:main", &["flatpak:flathub"], "Alpine Linux")).as_deref(),
            Some("Two ways to install")
        );
        assert_eq!(
            provenance(&card_row("flatpak:flathub", &[], "Flathub")).as_deref(),
            Some("Flathub"),
            "sandboxed, from somebody else, is worth saying"
        );
        assert_eq!(
            provenance(&card_row("apk:main", &[], "Alpine Linux")),
            None,
            "and a badge every card wears is a badge nobody reads"
        );
    }

    #[test]
    fn an_entry_offered_two_ways_prints_both_commands_and_one_deep_link() {
        let html = install_html(&card_row("apk:main", &["flatpak:flathub"], "Alpine Linux"));
        assert!(html.contains("apk add example"));
        assert!(html.contains("flatpak install flathub pkg.example"));
        assert_eq!(
            html.matches("uflinux://install/").count(),
            1,
            "one link, whatever the number of commands: {html}"
        );
        assert!(html.contains("Open in Software"));
    }

    #[test]
    fn a_hub_only_row_prints_the_hub_s_own_install_command() {
        let html = install_html(&card_row("flatpak:flatpark", &[], "FlatPark"));
        assert!(
            html.contains("flatpak install flatpark pkg.example"),
            "the remote's short name, not its source key: {html}"
        );
        assert!(!html.contains("apk add"), "there is no package to add");
    }

    #[test]
    fn a_size_nobody_knows_is_left_out_rather_than_invented() {
        assert_eq!(
            version_line("3.5", 0, "Flathub"),
            "version 3.5 · Flathub",
            "the hubs publish no size"
        );
        assert!(version_line("3.5", 1024, "Alpine").contains("to download"));
    }
}
