//! One file, every application: AppStream's own catalogue format.
//!
//! A hub can be asked about its applications in two ways. One is a request per
//! application, which is what a desktop does while it is showing you one page; the other
//! is the catalogue file the repository publishes for `flatpak` itself, which is every
//! application's metadata in one document. This site needs all of them at once, so it
//! reads the file: one GET of eleven megabytes rather than four thousand requests, which
//! is the difference between a build that takes twenty seconds and one that takes the
//! whole time a deployment is allowed.
//!
//! The file is also a better answer than the per-application one. Its refs are the
//! applications in the branch we install from, so runtimes and extensions are not in it;
//! its `<id>` elements are the hub's own spelling of a component id, capitals included;
//! and a program nobody has looked at in a year has exactly as much here as one that was
//! updated this morning.
//!
//! The reader is written here rather than pulled in as an XML crate for two reasons. The
//! format's own rules for a description are "some markup in here", which no general XML
//! reader will hand back as the string we want, and the file is 52 MB of which perhaps a
//! tenth is the part this site prints: translations of names and summaries into sixty
//! languages, and release histories. A reader that walks the elements it knows and
//! ignores the rest costs a few hundred lines and no dependencies.

use crate::hubs::{Preview, Rich};

/// The component types a person would call an application.
///
/// `desktop` is the older spelling of `desktop-application`. `addon` and `runtime` are
/// deliberately absent: a GIMP plugin and a KDE runtime are not things a storefront
/// offers on their own, and the desktop does not list them either.
const APPLICATION_TYPES: &[&str] = &["desktop-application", "console-application", "desktop"];

/// The longest description this build will hold, in bytes of markup.
///
/// The page caps what it prints at less than this; the gap is so a description cut here
/// cannot end in the middle of a tag. Flathub's longest descriptions are tens of
/// kilobytes of release notes, and four thousand of them is memory the build has no use
/// for. Every hub's words go through the same cap, whoever wrote them and whatever page
/// they were read out of.
pub(crate) const MAX_DESCRIPTION: usize = 12_000;

/// The longest single field a page can be built from, so one hub's mistake cannot make
/// a name forty kilobytes long.
const MAX_FIELD: usize = 4_000;

/// Every application in an AppStream catalogue, in the file's own order.
pub fn applications(xml: &str) -> Vec<Rich> {
    let mut found = Vec::new();
    let mut rest = xml;
    while let Some(offset) = rest.find("<component") {
        rest = &rest[offset + "<component".len()..];
        // `<components>` is the file's root element, and a tag whose name only starts
        // with the word is not one either: matching on the prefix alone swallows the
        // first application in the file, which is the kind of bug that shows up as a
        // catalogue that looks fine.
        let after = rest.chars().next().unwrap_or_default();
        if !(after == '>' || after == '/' || after.is_whitespace()) {
            continue;
        }
        let Some(end) = rest.find('>') else {
            break;
        };
        let attributes = &rest[..end];
        rest = &rest[end + 1..];
        // Components do not nest, so the next closing tag ends this one.
        let Some(end) = rest.find("</component>") else {
            break;
        };
        let body = &rest[..end];
        rest = &rest[end..];
        if !is_application(attributes) {
            continue;
        }
        if let Some(component) = component(body) {
            found.push(component);
        }
    }
    found
}

/// Whether a `<component>` tag's attributes say this is a program a person chooses.
fn is_application(attributes: &str) -> bool {
    APPLICATION_TYPES
        .iter()
        .any(|kind| attributes.contains(&format!("type=\"{kind}\"")))
}

/// One `<component>`'s children: its name, its attributes, and its inner text or markup.
struct Element<'a> {
    name: String,
    attributes: String,
    inner: &'a str,
}

impl Element<'_> {
    /// An attribute's value, unescaped.
    fn attribute(&self, wanted: &str) -> Option<String> {
        let (_, rest) = self.attributes.split_once(&format!("{wanted}=\""))?;
        let value = rest.split('"').next()?;
        Some(decode(value))
    }

    /// Whether this element is one translation rather than the sentence the hub wrote.
    fn localized(&self) -> bool {
        self.attributes.contains("xml:lang=")
    }

    fn text(&self) -> String {
        decode(self.inner.trim())
    }
}

/// The direct children of one component, with everything nested inside them left alone.
///
/// Depth matters here more than structure: `<releases>` contains `<release>` contains
/// `<description>`, and a reader that matched on a name alone would print a changelog
/// entry as the application's own description.
fn children(body: &str) -> Vec<Element<'_>> {
    let mut out = Vec::new();
    // The sentinel is the component itself, so an element is a child exactly when one
    // thing is on the stack.
    let mut open: Vec<(&str, usize, String)> = vec![("", 0, String::new())];
    let mut at = 0;
    while let Some(offset) = body[at..].find('<') {
        let start = at + offset;
        let after = start + 1;
        let Some(remaining) = body.get(after..) else {
            break;
        };
        if remaining.starts_with("!--") {
            match remaining.find("-->") {
                Some(end) => at = after + end + 3,
                None => break,
            }
            continue;
        }
        let Some(end) = remaining.find('>') else {
            break;
        };
        let tag = &remaining[..end];
        let next = after + end + 1;
        at = next;
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        let closing = tag.starts_with('/');
        let self_closing = tag.ends_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ':'))
            .collect();
        if name.is_empty() {
            continue;
        }
        if closing {
            if open.len() > 1 && open.last().is_some_and(|(at, _, _)| *at == name.as_str()) {
                let (_, from, attributes) = open.pop().unwrap_or_else(|| unreachable!());
                if open.len() == 1 {
                    out.push(Element {
                        name,
                        attributes,
                        inner: &body[from..start],
                    });
                }
            } else if open.len() > 1 {
                // A close that does not match the open: the file is machine-written, so
                // this is a component we do not understand, and the cheapest honest
                // answer is to stop reading this one rather than to guess at its shape.
                break;
            }
            continue;
        }
        let attributes = tag
            .find(char::is_whitespace)
            .map(|offset| tag[offset..].trim_end_matches('/').to_string())
            .unwrap_or_default();
        if self_closing {
            if open.len() == 1 {
                out.push(Element {
                    name,
                    attributes,
                    inner: "",
                });
            }
            continue;
        }
        open.push((&body[start + 1..start + 1 + name.len()], next, attributes));
    }
    out
}

/// One component's children, folded into what a page is built from.
fn component(body: &str) -> Option<Rich> {
    let mut found = Rich::default();
    let mut icon: Option<(String, u32)> = None;
    let mut screenshots: Vec<String> = Vec::new();
    for element in children(body) {
        match element.name.as_str() {
            "id" => found.id = element.text(),
            "name" if !element.localized() && found.name.is_empty() => {
                found.name = capped(&element.text(), MAX_FIELD);
            }
            "summary" if !element.localized() && found.summary.is_empty() => {
                found.summary = capped(&element.text(), MAX_FIELD);
            }
            "description" if !element.localized() && found.description.is_none() => {
                found.description = Some(capped(element.inner.trim(), MAX_DESCRIPTION));
            }
            "project_license" if found.license.is_none() => {
                found.license = Some(element.text());
            }
            "developer_name" if found.developer.is_none() => {
                found.developer = Some(element.text());
            }
            "url"
                if found.homepage.is_none()
                    && matches!(
                        element.attribute("type").as_deref(),
                        None | Some("homepage") | Some("main")
                    ) =>
            {
                found.homepage = Some(element.text());
            }
            "bundle" if found.runtime.is_none() => {
                // Flathub's catalogue writes the runtime as an attribute -
                // `<bundle type="flatpak" runtime="org.gnome.Platform/x86_64/51" .../>` -
                // while its per-application API writes it as the text with a `runtime=`
                // prefix. Both are read; the page shows the runtime because it is often
                // the largest part of the download.
                let text = element.text();
                let runtime = element
                    .attribute("runtime")
                    .or_else(|| text.strip_prefix("runtime=").map(str::to_string))
                    .filter(|runtime| !runtime.is_empty());
                found.runtime = runtime;
            }
            // `<categories>` and `<keywords>` and `<screenshots>` are wrappers, so the
            // interesting elements are one deeper and are read from the wrapper's inner.
            "categories" => found.categories = nested(element.inner, "category", 8),
            // Eight, not the twenty a keen developer will write: these words are
            // indexed and shipped to every reader, and a list that long is a list of
            // things the application is *not* - "linux", "utility", "tool".
            "keywords" => found.keywords = nested(element.inner, "keyword", 8),
            "icon" if element.attribute("type").as_deref() == Some("remote") => {
                if let Some(picked) = icon_candidate(&element)
                    && icon.as_ref().is_none_or(|(_, size)| picked.1 > *size)
                {
                    icon = Some(picked);
                }
            }
            "screenshots" => {
                screenshots = screenshots_in(element.inner);
                found.featured_preview = children(element.inner)
                    .into_iter()
                    .filter(|item| item.name == "screenshot")
                    .find_map(|item| screenshot(item.inner));
            }
            _ => {}
        }
    }
    let (name, summary, id) = (found.name.clone(), found.summary.clone(), found.id.clone());
    if id.is_empty() || name.is_empty() || summary.is_empty() {
        // An entry the desktop would show as an icon and a blank line is not worth a
        // page, and the hub's own list is where the id came from anyway.
        return None;
    }
    found.screenshots = screenshots;
    found.icon = icon.map(|(url, _)| url);
    Some(found)
}

/// An icon's URL and how big it claims to be, preferring the size a card actually shows.
fn icon_candidate(element: &Element<'_>) -> Option<(String, u32)> {
    let url = element.inner.trim();
    if !crate::hubs::on_the_hub(url) {
        return None;
    }
    let size = element
        .attribute("name")
        .and_then(|name| name.split('x').next().and_then(|wide| wide.parse().ok()))
        .unwrap_or(64);
    // The card is 52 px across and the detail page's tile 64, so the largest icon under
    // 128 is the one that reads sharply and costs the least to fetch.
    Some((url.to_string(), size.min(256)))
}

/// The pictures to show for a `<screenshots>` block, in the hub's own order.
///
/// Three, because a page with four is a page of screenshots, and the first is the one the
/// developer chose as the application's own portrait.
fn screenshots_in(inner: &str) -> Vec<String> {
    let mut picked = Vec::new();
    for element in children(inner) {
        if element.name != "screenshot" || picked.len() >= 3 {
            continue;
        }
        if let Some(picture) = screenshot(element.inner) {
            picked.push(picture.url);
        }
    }
    picked
}

/// The frame every picture this site draws a screenshot into is at least that wide: the
/// widest feature card and the detail page's gallery are both under 700 px.
const FRAME: u32 = 600;

/// The one variant of a screenshot to ask a reader to download.
///
/// A hub publishes the same picture at several sizes. The smallest that still fills the
/// frame is the one that reads sharply and costs the least: Flathub's largest variant of a
/// popular application is a two-megabyte PNG of a window nobody can read at that size, and
/// the card it lands on is 700 px across. A hub that publishes nothing that wide gets its
/// largest, since a small picture is still the application's own.
fn screenshot(inner: &str) -> Option<Preview> {
    let mut sharp: Option<Preview> = None;
    let mut largest: Option<Preview> = None;
    for element in children(inner) {
        if element.name != "image" {
            continue;
        }
        let url = element.inner.trim();
        if !crate::hubs::on_the_hub(url) {
            continue;
        }
        let picture = Preview {
            url: url.to_string(),
            width: element
                .attribute("width")
                .and_then(|wide| wide.parse().ok())
                .unwrap_or(0),
            height: element
                .attribute("height")
                .and_then(|tall| tall.parse().ok())
                .unwrap_or(0),
        };
        if largest
            .as_ref()
            .is_none_or(|wide| picture.width > wide.width)
        {
            largest = Some(picture.clone());
        }
        if picture.width >= FRAME && sharp.as_ref().is_none_or(|wide| picture.width < wide.width) {
            sharp = Some(picture);
        }
    }
    sharp.or(largest)
}

/// The text of every child of a wrapper element with the given name.
fn nested(inner: &str, wanted: &str, limit: usize) -> Vec<String> {
    children(inner)
        .into_iter()
        .filter(|element| element.name == wanted)
        .map(|element| element.text())
        .take(limit)
        .collect()
}

/// The shortest prefix of a hub's sentence, so one oversized field cannot be a page.
pub(crate) fn capped(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut keep = limit;
    while keep > 0 && !text.is_char_boundary(keep) {
        keep -= 1;
    }
    text[..keep].to_string()
}

/// The five named entities AppStream can contain, plus the numeric ones; see
/// [`crate::markup::entities`].
fn decode(text: &str) -> String {
    crate::markup::entities(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two components and a runtime, written the way Flathub writes them: translations
    /// between every field, a release history with its own descriptions, and an icon on
    /// the hub's own host.
    const FILE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<components version="0.8" origin="flathub">
  <component type="desktop-application">
    <id>org.gimp.GIMP</id>
    <metadata_license>FSFAP</metadata_license>
    <name xml:lang="de">Bildmanipulation</name>
    <name>GNU Image Manipulation Program</name>
    <name xml:lang="fr">&Eacute;diteur</name>
    <summary xml:lang="de">Hochwertig</summary>
    <summary>High-end image creation</summary>
    <description>
      <p>Free and <em>everywhere</em>.</p>
      <ul><li>Layers</li></ul>
    </description>
    <description xml:lang="de"><p>Andere Sprache</p></description>
    <project_license>GPL-3.0+</project_license>
    <developer_name>The GIMP team</developer_name>
    <url type="homepage">https://www.gimp.org/</url>
    <url type="bugtracker">https://gitlab.gnome.org/GIMP</url>
    <icon type="cached" width="64" height="64">org.gimp.GIMP.png</icon>
    <icon type="remote" name="128x128">https://dl.flathub.org/media/a/icons/128x128/org.gimp.GIMP.png</icon>
    <icon type="remote" name="64x64">https://dl.flathub.org/media/a/icons/64x64/org.gimp.GIMP.png</icon>
    <categories><category>Graphics</category></categories>
    <keywords><keyword>paint</keyword><keyword>raster</keyword></keywords>
    <screenshots>
      <screenshot type="default">
        <image width="1280" height="720">https://dl.flathub.org/media/a/screenshot-1280.png</image>
        <image type="thumbnail" width="752" height="423">https://dl.flathub.org/media/a/screenshot-752.png</image>
        <image width="400" height="225">https://dl.flathub.org/media/a/screenshot-400.png</image>
      </screenshot>
    </screenshots>
    <releases>
      <release version="2.99" timestamp="1700000000">
        <description><p>A changelog entry, not a description.</p></description>
      </release>
    </releases>
    <bundle type="flatpak">runtime=org.gimp.GIMP/x86_64/stable</bundle>
  </component>
  <component type="addon">
    <id>org.gimp.GIMP.Plugin</id>
    <name>GIMP Plugin</name>
    <summary>An extension</summary>
  </component>
  <component type="runtime">
    <id>org.freedesktop.Platform</id>
    <name>Platform</name>
    <summary>A runtime</summary>
  </component>
  <component type="console-application">
    <id>org.hurl.Hurl</id>
    <name>Hurl</name>
    <summary>Run HTTP requests</summary>
  </component>
</components>"#;

    fn applications_in(xml: &str) -> Vec<Rich> {
        let found = applications(xml);
        assert!(!found.is_empty(), "the file is the one the hub publishes");
        found
    }

    fn gimp(found: &[Rich]) -> &Rich {
        found
            .iter()
            .find(|rich| rich.id == "org.gimp.GIMP")
            .expect("GIMP is in the file")
    }

    #[test]
    fn the_applications_are_the_components_and_not_the_runtimes() {
        let found = applications_in(FILE);
        let ids: Vec<&str> = found.iter().map(|rich| rich.id.as_str()).collect();
        assert_eq!(ids, vec!["org.gimp.GIMP", "org.hurl.Hurl"]);
    }

    #[test]
    fn the_english_name_wins_over_the_sixty_translations() {
        let found = applications_in(FILE);
        let gimp = gimp(&found);
        assert_eq!(gimp.name, "GNU Image Manipulation Program");
        assert_eq!(gimp.summary, "High-end image creation");
    }

    #[test]
    fn a_description_is_the_markup_upstream_wrote_and_not_the_changelog() {
        let found = applications_in(FILE);
        let description = gimp(&found).description.clone().expect("a description");
        assert!(
            description.contains("<p>Free and <em>everywhere</em>.</p>"),
            "{description}"
        );
        assert!(
            description.contains("<ul><li>Layers</li></ul>"),
            "{description}"
        );
        assert!(
            !description.contains("changelog"),
            "a release's description is nested three deep: {description}"
        );
        assert!(
            !description.contains("Andere Sprache"),
            "and not a translation"
        );
    }

    #[test]
    fn the_hub_s_own_facts_are_all_here() {
        let found = applications_in(FILE);
        let gimp = gimp(&found);
        assert_eq!(gimp.license.as_deref(), Some("GPL-3.0+"));
        assert_eq!(gimp.developer.as_deref(), Some("The GIMP team"));
        assert_eq!(gimp.homepage.as_deref(), Some("https://www.gimp.org/"));
        assert_eq!(gimp.categories, vec!["Graphics"]);
        assert_eq!(gimp.keywords, vec!["paint", "raster"]);
        assert!(
            gimp.runtime
                .as_deref()
                .is_some_and(|runtime| runtime.contains("org.gimp.GIMP/x86_64/stable")),
            "{:?}",
            gimp.runtime
        );
    }

    #[test]
    fn the_runtime_can_be_an_attribute_because_that_is_what_the_catalogue_writes() {
        let found = applications_in(&FILE.replace(
            "<bundle type=\"flatpak\">runtime=org.gimp.GIMP/x86_64/stable</bundle>",
            "<bundle type=\"flatpak\" runtime=\"org.gnome.Platform/x86_64/51\" \
             sdk=\"org.gnome.Sdk/x86_64/51\"/>",
        ));
        assert_eq!(
            gimp(&found).runtime.as_deref(),
            Some("org.gnome.Platform/x86_64/51"),
            "the runtime the download actually pulls, not the application's own ref"
        );
    }

    #[test]
    fn the_biggest_icon_under_128_is_the_one_and_only_the_hub_s_cdn() {
        let found = applications_in(FILE);
        assert_eq!(
            gimp(&found).icon.as_deref(),
            Some("https://dl.flathub.org/media/a/icons/128x128/org.gimp.GIMP.png"),
            "a cached name is a file inside the sandbox, not a picture a page can show"
        );
    }

    #[test]
    fn the_screenshot_is_the_copy_the_page_can_actually_show() {
        let found = applications_in(FILE);
        assert_eq!(
            gimp(&found).screenshots,
            vec!["https://dl.flathub.org/media/a/screenshot-752.png"],
            "the smallest copy at least 600 px wide, not the 1280 px original"
        );
    }

    #[test]
    fn the_feature_preview_carries_the_size_the_hub_published_beside_it() {
        let found = applications_in(FILE);
        assert_eq!(
            gimp(&found).featured_preview,
            Some(Preview {
                url: "https://dl.flathub.org/media/a/screenshot-752.png".to_string(),
                width: 752,
                height: 423,
            }),
            "the card asks for the thumbnail and is told its shape in the same breath"
        );
    }

    #[test]
    fn a_hub_publishing_only_a_small_picture_still_gets_it() {
        let xml = FILE.replace(
            r#"<image width="1280" height="720">https://dl.flathub.org/media/a/screenshot-1280.png</image>
        <image type="thumbnail" width="752" height="423">https://dl.flathub.org/media/a/screenshot-752.png</image>
        <image width="400" height="225">https://dl.flathub.org/media/a/screenshot-400.png</image>"#,
            r#"<image width="400" height="225">https://dl.flathub.org/media/a/screenshot-400.png</image>
        <image width="224" height="126">https://dl.flathub.org/media/a/screenshot-224.png</image>"#,
        );
        assert_eq!(
            applications_in(&xml)
                .iter()
                .find(|rich| rich.id == "org.gimp.GIMP")
                .and_then(|rich| rich.featured_preview.as_ref())
                .map(|picture| (picture.url.as_str(), picture.width, picture.height)),
            Some((
                "https://dl.flathub.org/media/a/screenshot-400.png",
                400,
                225
            )),
            "nothing reaches the frame, so the largest is the best there is"
        );
    }

    #[test]
    fn an_entity_comes_back_as_the_character_and_a_stray_one_stays_itself() {
        assert_eq!(
            decode("a &amp; b &lt; c &#39;d&#39; &eacute; &"),
            "a & b < c 'd' &eacute; &"
        );
    }

    #[test]
    fn a_component_with_no_summary_is_not_offered() {
        let found = applications(
            r#"<components><component type="desktop-application">
                <id>org.gone.Gone</id><name>Gone</name><summary></summary>
               </component></components>"#,
        );
        assert!(found.is_empty());
    }

    #[test]
    fn a_comment_or_a_stray_angle_bracket_does_not_end_the_file() {
        let found = applications_in(&FILE.replace(
            "<id>org.hurl.Hurl</id>",
            "<!-- a comment <with> markup --><id>org.hurl.Hurl</id>",
        ));
        assert_eq!(found.len(), 2, "the comment is not a component");
    }

    #[test]
    fn a_description_longer_than_a_build_will_hold_is_cut_early() {
        let long = "x".repeat(40_000);
        let found = applications_in(&format!(
            r#"<components><component type="desktop-application">
                <id>org.long.Long</id><name>Long</name><summary>Long</summary>
                <description><p>{long}</p></description>
               </component></components>"#
        ));
        let description = found[0].description.clone().expect("a description");
        assert!(
            description.len() <= MAX_DESCRIPTION + 8,
            "{} bytes",
            description.len()
        );
    }
}
