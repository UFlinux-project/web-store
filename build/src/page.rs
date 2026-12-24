//! Static storefront documents and the shared site shell.

use std::sync::LazyLock;

use shared::index::Row;
use shared::locale::Locale;
use shared::rows::{Filter, page_path};
use shared::{Tile, esc};

use crate::hubs::Rich;
use crate::shelves::Shelf;

/// The picture a shared link to any page of this store shows: the same one uflinux.org and
/// the documentation point at. `noindex` keeps a page out of a search index; it does nothing
/// about a person sending the link to a friend, and a shared link with no picture is a shared
/// link that renders as a bare line of text.
const SOCIAL_IMAGE: &str = "https://uflinux.org/assets/og-image.jpg";

/// The version every content-versioned asset in the shell is asked for by.
///
/// A hash of the bytes of each of them, read from the tree the same way the copy step reads
/// them: the stylesheet and the loader, the font the stylesheet points at, and the module and
/// the WebAssembly the loader loads. Reading the two build outputs rather than the Rust that
/// compiles to them is deliberate — a `wasm-pack` or `wasm-bindgen` bump changes the module
/// without changing a line of this repository's Rust, and a cached copy of the old one under
/// an `immutable` rule would then be a copy nobody ever asks to leave.
pub(crate) static SHELL_VERSION: LazyLock<String> = LazyLock::new(|| {
    let tree = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut bytes = Vec::new();
    for path in [
        "assets/site.css",
        "assets/store.js",
        "assets/fa-solid-900.woff2",
        "site/pkg/web_store.js",
        "site/pkg/web_store_bg.wasm",
    ] {
        bytes.extend_from_slice(&std::fs::read(tree.join(path)).unwrap_or_default());
    }
    crate::short_hash(&bytes)
});

pub struct Page<'a> {
    pub locale: Locale,
    /// Depth from the locale's home, independent of the shared assets.
    pub depth: usize,
    /// Path within this locale, for the language switcher.
    pub route: &'a str,
    pub filters: &'a [Filter],
}

impl Page<'_> {
    pub fn site_root(&self) -> &'static str {
        match self.depth + usize::from(self.locale == Locale::Cs) {
            0 => "./",
            1 => "../",
            2 => "../../",
            _ => "../../../",
        }
    }

    pub fn locale_root(&self) -> &'static str {
        match self.depth {
            0 => "./",
            1 => "../",
            _ => "../../",
        }
    }

    fn home(&self) -> String {
        if self.route == "404" {
            format!("/{}", self.locale.prefix())
        } else {
            self.locale_root().into()
        }
    }

    fn asset_root(&self) -> &str {
        if self.route == "404" {
            "/"
        } else {
            self.site_root()
        }
    }

    /// The store's own sentence about itself, on every page that has no better one to say.
    fn tagline(&self) -> &'static str {
        self.locale.text(
            "Find your next app for UFlinux.",
            "Najděte další aplikaci pro UFlinux.",
        )
    }

    fn document(&self, title: &str, description: &str, body: &str, state: Option<&str>) -> String {
        let tr = |en, cs| self.locale.text(en, cs);
        let prefix = self.locale.prefix();
        let home = self.home();
        let assets = self.asset_root();
        let shell_version = SHELL_VERSION.as_str();
        let picker = self.route == "languages/";
        let no_return = picker || self.route == "404";
        let return_path = if no_return {
            "/".to_owned()
        } else {
            format!("/{}", self.route)
        };
        let return_query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("from", &return_path)
            .finish();
        let picker_styles = if picker {
            r#"<link rel=stylesheet href="/assets/language-picker.css">"#
        } else {
            ""
        };
        let nav_link = |target: &str, label: &str, icon_name, active| {
            let current = if active { " aria-current=page" } else { "" };
            format!(
                r#"<a href="{home}{target}" hx-get="{home}{target}" hx-trigger=none hx-preload=mouseover{current}>{} {label}</a>"#,
                icon(icon_name)
            )
        };
        let discover = nav_link(
            "",
            tr("Discover", "Objevujte"),
            "compass",
            self.route.is_empty(),
        );
        let all_apps = nav_link(
            "apps/",
            tr("All apps", "Všechny aplikace"),
            "grid",
            matches!(self.route, "apps/" | "all/"),
        );
        let mut categories = String::new();
        let mut more = String::new();
        for (index, filter) in self
            .filters
            .iter()
            .filter(|filter| filter.token.starts_with("category:"))
            .enumerate()
        {
            let id = filter.token.trim_start_matches("category:");
            let target = format!("{}/", filter.directory);
            let link = nav_link(
                &esc(&target),
                &esc(&self.locale.category(id)),
                category_icon(id),
                self.route == target,
            );
            if index < 6 {
                categories.push_str(&link);
            } else {
                more.push_str(&link);
            }
        }
        let categories = if categories.is_empty() {
            String::new()
        } else {
            let tail = if more.is_empty() {
                String::new()
            } else {
                let open = if self
                    .filters
                    .iter()
                    .filter(|f| f.token.starts_with("category:"))
                    .skip(6)
                    .any(|f| self.route.trim_end_matches('/') == f.directory)
                {
                    " open"
                } else {
                    ""
                };
                format!(
                    "<details class=more-categories{open}><summary>{} {}</summary>{more}</details>",
                    tr("More categories", "Další kategorie"),
                    icon("chevron")
                )
            };
            format!(
                "<details class=categories><summary>{} {}</summary><div class=category-links>{categories}{tail}</div></details>",
                tr("Categories", "Kategorie"),
                icon("chevron")
            )
        };
        let state_html = state.map_or_else(String::new, |json| {
            format!("<script type=application/json id=store-data>{json}</script>")
        });
        let search_action = if state.is_some() { "" } else { "apps/" };
        let search_action = if search_action.is_empty() {
            String::new()
        } else {
            format!(" action=\"{home}{search_action}\"")
        };
        let script = if self.route == "404" || picker {
            String::new()
        } else {
            format!(
                r#"<meta name=htmx-config content='{{"allowEval":false,"includeIndicatorCSS":false}}'>
<script defer src="https://cdnjs.cloudflare.com/ajax/libs/htmx/4.0.1/htmx.min.js" integrity="sha384-Qp9rdC8H7EqOoX+nR0P3RPG2Noji+qdwJlGpfzwQJsfOpp3sGwIdSP9xO3+UlEhn" crossorigin=anonymous></script>
<script defer src="https://cdnjs.cloudflare.com/ajax/libs/htmx/4.0.1/ext/hx-preload.min.js" integrity="sha384-7gaXKgQyxJfh9ekNnYPYQ27fsBHx1Qgya7sMCEFLlsW57R8l6rEnCWO8ucRcmYrP" crossorigin=anonymous></script>
<script type=module src="{assets}assets/store.js?v={shell_version}"></script>"#
            )
        };
        format!(
            r##"<!doctype html>
<html lang="{lang}">
<head>
<meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<meta name=theme-color content="#181818"><meta name=color-scheme content=dark>
<meta name=robots content="noindex,nofollow">
<title>{title} · UFlinux</title>
<meta property=og:type content=website><meta property=og:site_name content=UFlinux>
<meta property=og:title content="{title}"><meta property=og:description content="{description}">
<meta property=og:image content="{social_image}">
<meta property=og:image:width content=1200><meta property=og:image:height content=630>
<meta name=twitter:card content=summary_large_image><meta name=twitter:image content="{social_image}">
<link rel=icon href="{assets}assets/favicon.svg" type="image/svg+xml">
<style>{critical}</style>
<link rel=stylesheet href="{assets}assets/site.css?v={shell_version}">
<link rel=stylesheet href="https://fonts.googleapis.com/css2?family=Ubuntu:wght@400;500;700&amp;display=swap">
{picker_styles}<script defer src="/assets/language-picker.js"></script>
{state_html}{script}
</head>
<body>
<a class=skip href="#main">{skip}</a>
<div class=site-chrome>
<header class=site-header>
  <a class=brand href="https://uflinux.org/{prefix}"><img src="{assets}assets/logo.svg" width=35 height=35 alt=""><span translate=no>UFlinux.</span></a>
  <nav aria-label="{main_nav}">
    <a href="https://uflinux.org/{prefix}">{overview}</a>
    <a href="https://uflinux.org/{prefix}downloads/">{downloads}</a>
    <a href="https://uflinux.org/{prefix}guide/">{guide}</a>
    <a href="https://docs.uflinux.org/{prefix}">{docs}</a>
    <a href="{home}" aria-current=page>{store}</a>
  </nav>
  <div class=language><a class="language-button" href="/{prefix}languages/?{return_query}" data-language-button="{return_path}"{language_home} aria-label="{select_lang}">{language_icon}<span class="language-button-label">{language_name}</span></a></div>
</header>
</div>
<div class="store-layout{picker_class}">
  <aside class=sidebar>
    <form id=search class=search role=search method=get{search_action}>
      <label class=visually-hidden for=query>{search_label}</label>
      <input id=query name=q type=search autocomplete=off placeholder="{search_label}">
      <button type=submit title="{search_submit}">{search_icon}<span class=visually-hidden>{search_submit}</span></button>
    </form>
    <nav aria-label="{store_nav}" class=store-nav>{discover}{all_apps}{categories}</nav>
  </aside>
  <main id=main tabindex=-1>{body}</main>
</div>
<footer class=site-footer>
  <a class=brand href="https://uflinux.org/{prefix}" translate=no>UFlinux.</a>
  <nav aria-label="{footer_nav}">
    <a href="https://github.com/UFlinux-project/web-store">GitHub {external}</a>
    <a href="https://github.com/UFlinux-project/web-store/issues">{issue} {external}</a>
    <a href="https://uflinux.org/{prefix}credits/">{credits}</a>
  </nav>
  <small>{copyright}</small>
</footer>
</body></html>"##,
            title = esc(title),
            description = esc(description),
            social_image = SOCIAL_IMAGE,
            lang = self.locale.code(),
            critical = include_str!("../../assets/critical.css").trim(),
            skip = tr("Skip to content", "Přejít k obsahu"),
            main_nav = tr("Main navigation", "Hlavní navigace"),
            overview = tr("Overview", "Přehled"),
            downloads = tr("Downloads", "Ke stažení"),
            guide = tr("Get started", "Začínáme"),
            docs = tr("Documentation", "Dokumentace"),
            store = tr("Store", "Obchod"),
            select_lang = tr("Select language", "Vybrat jazyk"),
            language_icon = icon("language"),
            language_name = tr("English", "Čeština"),
            return_path = esc(&return_path),
            language_home = if no_return { " data-language-home" } else { "" },
            picker_class = if picker {
                " language-picker-layout"
            } else {
                ""
            },
            search_label = tr("Search apps", "Hledat aplikace"),
            search_submit = tr("Search", "Hledat"),
            search_icon = icon("search"),
            store_nav = tr("Store navigation", "Navigace obchodu"),
            footer_nav = tr("Footer links", "Odkazy v zápatí"),
            issue = tr("Report an issue", "Nahlásit chybu"),
            credits = tr("Artwork &amp; licenses", "Autoři a licence"),
            external = icon("external"),
            copyright = tr("© UFlinux contributors", "© Přispěvatelé UFlinux")
        )
    }

    pub fn listing(
        &self,
        rows: &[&Row],
        total: usize,
        filter: Option<&Filter>,
        features: &str,
        state: &str,
    ) -> String {
        let tr = |en, cs| self.locale.text(en, cs);
        let category = filter
            .and_then(|filter| filter.token.strip_prefix("category:"))
            .map(|id| self.locale.category(id));
        let title = category
            .clone()
            .unwrap_or_else(|| tr("All apps", "Všechny aplikace").into());
        let discover = self.route.is_empty();
        let site_switch = if discover {
            format!(
                r#"<a class=site-switch href="https://pkgs.uflinux.org/{}">{}</a>"#,
                self.locale.prefix(),
                tr("Show Packages instead", "Místo toho zobrazit balíčky")
            )
        } else {
            String::new()
        };
        let root = self.locale_root();
        let cards = rows
            .iter()
            .map(|row| row.card_html_at(root))
            .collect::<Vec<_>>()
            .join("\n");
        // The store's own sentence about itself, and the description a shared link of any
        // listing page carries: what the page says under its heading is what it is.
        let intro = self.tagline();
        let body = format!(
            r#"
<section id=shelves{discover_hidden}>
  {site_switch}
  <header class=page-heading><h1>{heading}</h1><p>{intro}</p></header>
  {features}
</section>
<section id=catalogue class="catalogue{catalogue_hidden}" aria-labelledby=results-heading>
  <header class=page-heading>
    <h{level} id=results-heading data-browse-title="{list_title}">{list_title}</h{level}>
    <p id=status class=status role=status>{status}</p>
  </header>
  <ul id=results class=cards>{cards}</ul>
  <div id=load-sentinel class=hidden aria-hidden=true></div>
  <button id=retry class="secondary hidden" type=button>{retry}</button>
</section>
<p id=search-unavailable class=note role=status hidden>{no_script}</p>
<noscript><p class=note>{no_script}</p></noscript>"#,
            discover_hidden = if discover { "" } else { " hidden" },
            catalogue_hidden = if discover { " hidden" } else { "" },
            heading = tr("Discover", "Objevujte"),
            level = if discover { 2 } else { 1 },
            list_title = esc(if discover {
                tr("Search results", "Výsledky hledání")
            } else {
                &title
            }),
            status = self.locale.status(rows.len(), total, ""),
            retry = tr("Try again", "Zkusit znovu"),
            no_script = tr(
                "Enable JavaScript to search and load more apps.",
                "Pro hledání a načtení dalších aplikací povolte JavaScript."
            )
        );
        self.document(
            if discover {
                tr("Software Store", "Obchod s aplikacemi")
            } else {
                &title
            },
            intro,
            &body,
            Some(state),
        )
    }

    pub fn features(
        &self,
        shelves: &[Shelf],
        rows: &[Row],
        rich: &std::collections::BTreeMap<String, Rich>,
    ) -> String {
        let tr = |en, cs| self.locale.text(en, cs);
        let Some(shelf) = shelves.iter().find(|shelf| shelf.id == "hand") else {
            return self.browse_link();
        };
        let mut picks = shelf.rows.iter().filter_map(|index| rows.get(*index));
        let mut features = String::new();
        for (index, row) in picks.by_ref().take(3).enumerate() {
            let fallback = app_icon(row);
            let artwork = rich
                .get(&row.id)
                .and_then(|item| item.featured_preview.as_ref())
                .map_or_else(
                    || fallback.clone(),
                    |picture| {
                        // The hub's own numbers, so the card holds the room the picture will
                        // take and the page does not jump when it lands. A hub that published
                        // no size gets no attribute rather than a guessed one.
                        let room = if picture.width > 0 && picture.height > 0 {
                            format!(" width={} height={}", picture.width, picture.height)
                        } else {
                            String::new()
                        };
                        format!(
                            r#"<span class=feature-fallback>{fallback}</span><img class=feature-image src="{}" alt=""{room} loading=lazy decoding=async referrerpolicy=no-referrer>"#,
                            esc(&picture.url)
                        )
                    },
                );
            features.push_str(&format!(r#"<a class="feature feature-{index}" href="{path}" hx-get="{path}" hx-trigger=none hx-preload=mouseover><span class=feature-art>{artwork}</span><span class=feature-copy>{fallback}<span class=feature-text><strong>{}</strong><span>{}</span></span></span></a>"#,
                esc(&row.name), esc(&row.summary), path = page_path(&row.id)));
        }
        let remaining = picks
            .map(|row| row.card_html_at("./"))
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "<section class=featured aria-labelledby=featured-title><h2 id=featured-title>{}</h2><div class=feature-grid>{features}</div><ul class=cards>{remaining}</ul>{}</section>",
            tr("Featured apps", "Doporučené aplikace"),
            self.browse_link()
        )
    }

    fn browse_link(&self) -> String {
        format!(
            r#"<a class="secondary browse-link" href="apps/" hx-get="apps/" hx-trigger=none hx-preload=mouseover>{}</a>"#,
            self.locale
                .text("Browse all apps", "Procházet všechny aplikace")
        )
    }

    pub fn application(
        &self,
        row: &Row,
        rich: Option<&Rich>,
        sources: &[(String, Vec<&'static str>)],
    ) -> String {
        let tr = |en, cs| self.locale.text(en, cs);
        let name = esc(&row.name);
        let mut facts = String::new();
        if let Some(id) = &row.category {
            facts.push_str(&format!(
                "<div><dt>{}</dt><dd><a href=\"../category/{}/\">{}</a></dd></div>",
                tr("Category", "Kategorie"),
                esc(id),
                esc(&self.locale.category(id))
            ));
        }
        for (label, value) in [
            (
                tr("Developer", "Vývojář"),
                rich.and_then(|r| r.developer.as_deref()),
            ),
            (
                tr("Licence", "Licence"),
                rich.and_then(|r| r.license.as_deref()),
            ),
        ] {
            if let Some(value) = value {
                facts.push_str(&format!(
                    "<div><dt>{label}</dt><dd>{}</dd></div>",
                    esc(value)
                ));
            }
        }
        if !sources.is_empty() {
            let tags = sources
                .iter()
                .map(|(key, arches)| {
                    format!(
                        "<span class=source-tag><span>{}</span><small>{}</small></span>",
                        esc(&self.locale.source(key)),
                        arches.join(" · ")
                    )
                })
                .collect::<String>();
            facts.push_str(&format!(
                "<div><dt>{}</dt><dd class=source-tags>{tags}</dd></div>",
                tr("Sources", "Zdroje")
            ));
        }
        let facts = if facts.is_empty() {
            String::new()
        } else {
            format!("<dl class=facts>{facts}</dl>")
        };
        let description = rich
            .and_then(|item| item.description.as_deref())
            .and_then(crate::markup::description)
            .unwrap_or_default();
        let screenshots = rich.map_or_else(String::new, |item| {
            if item.screenshots.is_empty() { return String::new(); }
            let heading = tr("Screenshots", "Snímky obrazovky");
            let images = item.screenshots.iter().enumerate().map(|(index, url)| format!(
                r#"<img src="{}" alt="{} {}" width=640 loading=lazy decoding=async referrerpolicy=no-referrer>"#,
                esc(url), heading, index + 1)).collect::<String>();
            format!("<section class=screenshots><h2>{heading}</h2><div class=shots tabindex=0 role=region aria-label=\"{heading}\">{images}</div></section>")
        });
        let body = format!(
            r#"
<a class=back href="../apps/" hx-get="../apps/" hx-trigger=none hx-preload=mouseover>{back_icon} {back}</a>
<article class=app-detail>
  <header class=app-heading>
    {tile}<div><h1>{name}</h1><p>{summary}</p></div>
    <a class=download href="appstream://{id}">{download_icon} {download}</a>
  </header>
  {screenshots}
  <section class=about>
    <h2>{about}</h2>
    <div class=description>{description}</div>
    {facts}
  </section>
</article>"#,
            back_icon = icon("back"),
            back = tr("All apps", "Všechny aplikace"),
            tile = app_icon(row),
            summary = esc(&row.summary),
            id = shared::rows::attr(&row.id),
            download_icon = icon("download"),
            download = tr("Install", "Nainstalovat"),
            about = tr("About this app", "O aplikaci"),
        );
        self.document(&row.name, &row.summary, &body, None)
    }

    pub fn languages(&self) -> String {
        let tr = |en, cs| self.locale.text(en, cs);
        let title = tr("Select language", "Vybrat jazyk");
        let card = |locale: Locale, english, native, flag| {
            let (selected, current) = if locale == self.locale {
                (
                    " aria-current=true",
                    format!(
                        r#"<span class="language-picker-current">{}</span>"#,
                        tr("Current language", "Aktuální jazyk")
                    ),
                )
            } else {
                ("", String::new())
            };
            let alternate = if english == native {
                String::new()
            } else {
                format!(r#"<bdi class="language-picker-english" lang="en">{english}</bdi>"#)
            };
            format!(
                r#"<li data-language-card data-language-tag="{code}"><a class="language-picker-card" href="/{prefix}" hreflang="{code}"{selected}>
<span class="language-picker-flag" aria-hidden="true">{flag}</span><span><bdi class="language-picker-native" lang="{code}">{native}</bdi>{alternate}{current}</span></a></li>"#,
                code = locale.code(),
                prefix = locale.prefix()
            )
        };
        let en = card(Locale::En, "English", "English", "🇺🇸");
        let cs = card(Locale::Cs, "Czech", "Čeština", "🇨🇿");
        let cards = if self.locale == Locale::Cs {
            cs + &en
        } else {
            en + &cs
        };
        let body = format!(
            r#"<h1>{title}</h1>
<div class="language-picker" data-language-picker>
<div class="language-picker-controls"><div class="language-picker-search" data-language-search hidden>
<label for="language-search">{search}</label><input id="language-search" type="search" autocomplete="off"></div>
<a class="language-picker-back" data-language-back href="/{prefix}">{back}</a></div>
<p class="language-picker-status" role="status" data-one-result="{one}" data-results="{results}"></p>
<ul class="language-picker-grid">{cards}</ul><p data-no-languages hidden>{empty}</p></div>"#,
            prefix = self.locale.prefix(),
            search = tr("Search languages", "Hledat jazyky"),
            back = tr("Back to the page", "Zpět na stránku"),
            one = tr("1 language", "1 jazyk"),
            results = tr("{count} languages", "Počet jazyků: {count}"),
            empty = tr(
                "No languages found.",
                "Nenašli jsme žádný odpovídající jazyk."
            ),
        );
        self.document(title, self.tagline(), &body, None)
    }

    pub fn not_found(&self) -> String {
        let title = self.locale.text("Page not found", "Stránka nenalezena");
        let link = self.locale.text("Return to Discover", "Zpět na úvod");
        self.document(title, self.tagline(), &format!("<header class=page-heading><h1>{title}</h1><a class=secondary href=\"{}\">{link}</a></header>", self.home()), None)
    }
}

fn app_icon(row: &Row) -> String {
    match &row.icon {
        Some(url) => Tile::Remote(url).html_with_fallback(&row.letters),
        None => Tile::Letters(row.letters.clone()).html(),
    }
}

fn icon(name: &str) -> String {
    format!("<span class=\"ui-icon ui-{name}\" aria-hidden=true></span>")
}

fn category_icon(id: &str) -> &'static str {
    match id {
        "AudioVideo" | "Audio" | "Video" => "music",
        "Communication" => "comments",
        "Development" => "code",
        "Education" => "education",
        "Game" | "Games" => "gamepad",
        "Graphics" => "palette",
        "Network" | "Web" => "globe",
        "Office" => "briefcase",
        "Science" => "science",
        "Settings" | "System" | "Utility" | "Utilities" => "gear",
        _ => "categories",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hubs::Preview;
    use crate::shelves::Shelf;
    use shared::index::Row;
    use std::collections::BTreeMap;
    use ufstore_catalog::EntryKind;

    const EMPTY: &[Filter] = &[];

    fn page() -> Page<'static> {
        Page {
            locale: Locale::En,
            depth: 0,
            route: "",
            filters: EMPTY,
        }
    }

    /// An application with a hub's picture and, optionally, a hub's icon.
    fn row(icon: Option<&str>) -> Row {
        let mut row = Row::stub(
            "GIMP",
            "Edit images",
            EntryKind::Application,
            None,
            String::new(),
        );
        row.id = shared::catalogue_key("org.gimp.GIMP");
        row.icon = icon.map(str::to_owned);
        row
    }

    fn shelf() -> Shelf {
        Shelf {
            id: "hand".to_owned(),
            rows: vec![0],
        }
    }

    fn hub(picture: Preview) -> BTreeMap<String, Rich> {
        let rich = Rich {
            id: shared::catalogue_key("org.gimp.GIMP"),
            featured_preview: Some(picture),
            ..Default::default()
        };
        BTreeMap::from([(rich.id.clone(), rich)])
    }

    fn artwork(features: &str) -> String {
        let art = features
            .split(r#"<span class=feature-art>"#)
            .nth(1)
            .and_then(|rest| rest.split(r#"</span><span class=feature-copy>"#).next())
            .unwrap_or_else(|| panic!("no feature art in {features}"));
        art.to_owned()
    }

    #[test]
    fn a_feature_card_asks_for_the_hubs_own_copy_and_names_the_room_it_will_take() {
        let features = page().features(
            &[shelf()],
            &[row(None)],
            &hub(Preview {
                url: "https://dl.flathub.org/media/a/screenshot.png".to_owned(),
                width: 752,
                height: 423,
            }),
        );
        assert_eq!(
            artwork(&features),
            concat!(
                r#"<span class=feature-fallback><span class="icon letters" aria-hidden="true">GI</span></span>"#,
                r#"<img class=feature-image src="https://dl.flathub.org/media/a/screenshot.png" alt="" width=752 height=423"#,
                " loading=lazy decoding=async referrerpolicy=no-referrer>",
            )
        );
    }

    #[test]
    fn a_hub_that_published_no_size_gets_no_attribute_rather_than_a_guess() {
        let features = page().features(
            &[shelf()],
            &[row(None)],
            &hub(Preview {
                url: "https://flatpark.org/screenshots/a.png".to_owned(),
                ..Default::default()
            }),
        );
        let image = artwork(&features);
        assert!(!image.contains("width="), "{image}");
        assert!(image.contains("loading=lazy"), "{image}");
    }

    #[test]
    fn a_card_with_no_picture_at_all_leaves_the_hub_out() {
        let features = page().features(&[shelf()], &[row(None)], &BTreeMap::new());
        assert!(!features.contains("feature-image"));
        assert!(features.contains(r#"class="icon letters""#));
    }

    #[test]
    fn a_tile_that_loads_a_picture_also_states_the_monogram_behind_it() {
        let tile = app_icon(&row(Some("https://dl.flathub.org/media/a/icon.png")));
        assert!(
            tile.contains(r#"<span class="icon-fallback">GI</span>"#),
            "{tile}"
        );
        assert!(tile.contains("width=\"48\" height=\"48\""), "{tile}");
    }

    #[test]
    fn a_shared_link_to_any_page_carries_a_picture_and_still_asks_not_to_be_indexed() {
        let page = page().not_found();
        assert!(page.contains(r#"<meta name=robots content="noindex,nofollow">"#));
        assert!(
            page.contains(r#"<meta property=og:title content="Page not found">"#),
            "{page}"
        );
        assert!(
            page.contains(r#"content="https://uflinux.org/assets/og-image.jpg""#),
            "{page}"
        );
        assert!(page.contains(r#"<meta name=twitter:card content=summary_large_image>"#));
    }
}
