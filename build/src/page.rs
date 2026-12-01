//! The documents.
//!
//! Generated rather than templated by a library: the whole site is four page
//! shapes, and a template language would buy indentation problems and a
//! dependency. What would be a real cost - sentences drifting from the desktop's -
//! is already paid for by `shared::rows`, which writes the rows here and in the
//! browser from one definition.

use shared::Tile;
use shared::esc;
use shared::index::Row;
use shared::rows;
use shared::thousands;

use crate::Report;

/// The header and footer, the `<head>`, and nothing else.
///
/// `root` is the path back to the site root - `./` on a page at the root, `../` on
/// one in a subdirectory - because every URL on the site is relative and that is
/// what lets one build be served from any hostname, including a preview
/// deployment nobody predicted.
pub fn document(
    root: &str,
    title: &str,
    description: &str,
    body: &str,
    state: Option<&str>,
) -> String {
    format!(
        r##"<!doctype html>
<html lang=en>
<head>
<meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<meta name=theme-color content="#181818"><meta name=color-scheme content="dark">
<title>{title} · UFlinux</title>
<meta name=description content="{description}">
<meta name=robots content="noindex,nofollow">
<link rel=icon href="{root}assets/favicon.svg" type="image/svg+xml" sizes=any>
<style>{critical}</style>
<link rel=stylesheet href="{root}assets/site.css" media=print onload="this.media='all'">
{state}<script type=module>import init from "{root}assets/web_store.js";await init();</script>
</head>
<body>
<a class=skip href="#main">Skip to content</a>
<header class=header>
  <a class=brand href="{root}"><img src="{root}assets/logo.svg" width=35 height=35 alt=""><span class=wordmark translate=no>UFlinux.</span></a>
  <nav aria-label="Main navigation">
    <a href="https://uflinux.org/">Home</a>
    <a href="https://uflinux.org/downloads/">Downloads</a>
    <a href="https://docs.uflinux.org/">Docs</a>
    <a href="https://pkgs.uflinux.org/en/">Packages</a>
    <a href="{root}" aria-current="true">Software</a>
  </nav>
</header>
<main id=main tabindex=-1>
{body}
</main>
<footer>
  <div><a class=brand href="https://uflinux.org/" translate=no>UFlinux.</a><p>A small system. Room for your ideas.</p></div>
  <nav aria-label="Footer links">
    <a href="https://github.com/UFlinux-project/web-store">Source &#8599;</a>
    <a href="https://github.com/UFlinux-project/web-store/issues">Report an issue &#8599;</a>
    <a href="https://uflinux.org/credits/">Artwork &amp; licenses</a>
  </nav>
  <small>&copy; UFlinux contributors &middot; Built in the open.</small>
</footer>
</body>
</html>
"##,
        critical = critical_css(),
        state = match state {
            Some(json) => format!("<script type=application/json id=store-data>{json}</script>"),
            None => String::new(),
        },
    )
}

/// The page a person lands on: chips, the first rows, and the search box.
pub fn index(rows: &[&Row], chips: &str, report: &Report, state: &str) -> String {
    let body = list_page(
        &List {
            rows,
            chips,
            heading: "Applications",
            lede: "What <em>uflinux-software</em> on the desktop shows you, in a browser: \
                   the same list, in the same order, ranked by the same rules. Nothing here \
                   is a download - the page tells you the command to run instead.",
            built: &format!(
                "Catalogue from {} &middot; Alpine 3.24 <code>main</code> and \
                 <code>community</code>",
                date(report.built_at)
            ),
            status: &status_browse(report.applications, rows.len(), "applications"),
            applications: true,
        },
        report,
        Some(report.total),
    );
    document(
        "./",
        "Software",
        &format!(
            "{} applications in Alpine 3.24 main and community: the same list and the \
             same order the UFlinux desktop shows.",
            report.applications
        ),
        &body,
        Some(state),
    )
}

/// A page for one filter, which is what a chip links to.
///
/// Generated rather than filtered in the browser so that a chip works before any
/// script runs and so that a category can be pasted to somebody as a URL.
pub fn filtered(
    rows: &[&Row],
    chips: &str,
    report: &Report,
    state: &str,
    filter: &rows::Filter,
) -> String {
    let body = list_page(
        &List {
            rows,
            chips,
            heading: &filter.label,
            lede: &format!(
                "The applications the catalogue files under {}.",
                esc(&filter.label)
            ),
            built: &format!(
                "Catalogue from {} &middot; filtered by <code>{}</code>",
                date(report.built_at),
                esc(&filter.token)
            ),
            status: &status_browse(rows.len(), rows.len().min(report.shown), "applications"),
            applications: true,
        },
        report,
        None,
    );
    document(
        "../",
        &format!("{} · Software", filter.label),
        &format!("{} applications in the UFlinux catalogue.", filter.label),
        &body,
        Some(state),
    )
}

/// The page behind *Show all packages*: the same list without the applications
/// filter, with no rows in it, because the rows are 28,000 and none of them is
/// knowable until the data arrives.
pub fn all_packages(report: &Report, state: &str) -> String {
    let body = list_page(
        &List {
            rows: &[],
            chips: "",
            heading: "All packages",
            lede: "Everything in Alpine's <code>main</code> and <code>community</code> that \
                   the store lists, applications first. This is what the desktop shows when \
                   the <em>Show all packages</em> preference is on, and it is a hundred times \
                   the list you came from.",
            built: &format!(
                "Catalogue from {} &middot; {} packages",
                date(report.built_at),
                thousands(report.total)
            ),
            status: &format!("Loading {} packages.", thousands(report.total)),
            applications: false,
        },
        report,
        None,
    );
    document(
        "../",
        "All packages",
        "Every package the UFlinux store lists, applications first.",
        &body,
        Some(state),
    )
}

/// What a list page is made of.
///
/// A struct rather than nine positional arguments: there are three list pages, they
/// differ only in these fields, and a call that passed six `&str` in the wrong order
/// would compile and quietly print a lede where a heading belongs.
pub struct List<'a> {
    /// The rows to print into the HTML, in the order to print them.
    pub rows: &'a [&'a Row],
    /// The chip row, or empty for none.
    pub chips: &'a str,
    pub heading: &'a str,
    pub lede: &'a str,
    /// The line saying how old the data is. It differs per page: the default page
    /// names the repositories, because that is the fact a person needs before they
    /// trust a list of 248 programs.
    pub built: &'a str,
    /// What the status line says before any script runs.
    pub status: &'a str,
    /// Whether this page's list is applications rather than every package, which is
    /// what the search box promises.
    pub applications: bool,
}

/// The shape every list page is made of, so the three of them cannot drift.
fn list_page(list: &List, report: &Report, show_all: Option<usize>) -> String {
    let printed = list
        .rows
        .iter()
        .map(|row| row.html())
        .collect::<Vec<_>>()
        .join("\n");
    let more = if list.rows.is_empty() {
        String::new()
    } else {
        "<p class=more><button type=button id=more>Show more</button></p>".to_string()
    };
    format!(
        r##"<section class=intro>
<h1>{heading}</h1>
<p>{lede}</p>
<p class=built>{built} &middot; {applications} applications, {total} packages</p>
</section>
<form class=search id=search method=get action="https://pkgs.uflinux.org/en/">
  <label for=query>{search}</label>
  <input id=query name=q type=search autocomplete=off placeholder="{placeholder}">
  <button type=submit>Search</button>
</form>
{chips}
<p class=status id=status role=status aria-live=polite>{status}</p>
<ul class=rows id=results>
{printed}
</ul>
{more}
{all}
<noscript><p class=note>Searching and the rest of this list need JavaScript. Every
package here is also in <a href="https://pkgs.uflinux.org/en/">the package browser</a>,
which does not.</p></noscript>"##,
        heading = list.heading,
        lede = list.lede,
        built = list.built,
        applications = thousands(report.applications),
        total = thousands(report.total),
        search = if list.applications {
            "Search applications"
        } else {
            "Search packages"
        },
        placeholder = "Name, category, or the command it puts on the path",
        printed = printed,
        more = more,
        chips = list.chips,
        status = list.status,
        all = match show_all {
            Some(total) if total > report.applications => format!(
                "<p class=more><button type=button id=show-all>Show all {} packages</button></p>",
                thousands(total)
            ),
            _ => String::new(),
        },
    )
}

/// The page for one application.
pub fn application(row: &Row, report: &Report) -> String {
    let icon = match &row.icon {
        Some(url) => Tile::Remote(url),
        None => Tile::Letters(row.letters.clone()),
    };
    let categories = match &row.category {
        Some(category) => format!(
            "<tr><th>Category</th><td><a href=\"../category/{}/\">{}</a></td></tr>",
            shared::rows::attr(category),
            esc(&shared::category_label(category)),
        ),
        None => String::new(),
    };
    let body = format!(
        r##"<p class=back><a href="../">&larr; All applications</a></p>
<article class=app>
  <header>{tile}
    <h1>{name}</h1>
    <p class=summary>{summary}</p>
    <p class=line>{line}</p>
  </header>
  {install}
  <table class=facts>
    <tr><th>Package</th><td><code>{package}</code></td></tr>
    {categories}
    <tr><th>Install it</th><td>on the desktop, open Software and choose Install; in a
      terminal, the command above.</td></tr>
    <tr><th>Every version</th><td><a href="https://pkgs.uflinux.org/en/?q={package}">{package}</a>
      in the package browser, read from the live index.</td></tr>
    <tr><th>Catalogue</th><td>{built}</td></tr>
  </table>
  <p class=note>Alpine publishes no long description for any package, so no page here
  has one, and the desktop shows the same sentence this page does.</p>
</article>"##,
        tile = icon.html(),
        name = esc(&row.name),
        summary = esc(&row.summary),
        line = rows::version_line(&row.version, row.download_size, &row.origin),
        install = rows::install_html(&row.package),
        package = esc(&row.package),
        built = date(report.built_at),
    );
    document(
        "../",
        &format!("{} · Software", row.name),
        &row.summary,
        &body,
        None,
    )
}

/// The page Cloudflare serves for an unknown path.
pub fn not_found() -> String {
    document(
        "./",
        "Not found",
        "That page is not here.",
        "<h1>Nothing at this address</h1>\
         <p>The store's pages are one per application, at <code>app/&lt;id&gt;.html</code>. \
          <a href=\"./\">Back to the list.</a></p>",
        None,
    )
}

/// The chips for a set of rows, `All applications` first, `selected` marked.
pub fn chips(prefix: &str, rows: &[Row], selected: Option<&str>) -> String {
    let total = rows.iter().filter(|row| row.kind.exploriable()).count();
    rows::chips(prefix, &rows::filters(rows), total, selected)
}

/// The filters a set of rows earns, which is also the set of pages to generate.
pub fn filters(rows: &[Row]) -> Vec<rows::Filter> {
    rows::filters(rows)
}

/// The status line the static page opens with, worded exactly as the browser
/// module words it after it loads, so the sentence does not change under a reader.
pub fn status_browse(total: usize, shown: usize, subject: &str) -> String {
    if shown >= total {
        format!("All {total} {subject}.")
    } else {
        format!("Showing {shown} of {total} {subject}.")
    }
}

/// The critical stylesheet: the tokens the main site uses, so the two look like
/// one thing.
fn critical_css() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/critical.css");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .trim()
        .to_string()
}

/// A date in words, from a Unix timestamp, without a calendar library.
///
/// The site says a date rather than an age, because a snapshot that says when it
/// was taken is a claim it can keep and "3 hours ago" on a page cached for a week
/// is not.
pub fn date(seconds: i64) -> String {
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month = months
        .get(usize::try_from(month - 1).unwrap_or(0))
        .copied()
        .unwrap_or("?");
    format!("{day} {month} {year}")
}

/// Howard Hinnant's `civil_from_days`: days since 1970-01-01 to a date.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timestamp_becomes_the_date_it_is() {
        assert_eq!(date(0), "1 January 1970");
        assert_eq!(date(1_735_689_600), "1 January 2025");
        assert_eq!(date(1_796_083_200), "1 December 2026");
    }

    #[test]
    fn a_leap_day_comes_out_as_a_day() {
        assert_eq!(date(1_709_164_800), "29 February 2024");
    }

    #[test]
    fn an_unfiltered_page_says_how_much_of_the_list_it_shows() {
        assert_eq!(
            status_browse(248, 40, "applications"),
            "Showing 40 of 248 applications."
        );
        assert_eq!(status_browse(9, 9, "applications"), "All 9 applications.");
    }
}
