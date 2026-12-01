//! Upstream's own words, made safe to put in a page.
//!
//! Flathub's `description` is AppStream markup: `<p>`, `<ul>`, `<em>`, `<code>`, and an
//! `<a href>` whose target upstream chose. It is the most valuable thing on a hub's page
//! and the only thing on it that somebody else typed, so it is filtered rather than
//! trusted: an allowlist of tags, `href` only on a link and only `https`, everything else
//! turned back into text.
//!
//! The page's own Content-Security-Policy already forbids a script a hub managed to
//! smuggle in, so this is not the browser's threat model. It is layout: a stray `<div
//! style>` from an application's metadata would otherwise be the one place on this site
//! where a supplier could restyle our page, and a storefront that lets its suppliers
//! choose its layout has a wallpaper of the month.

/// Tags that survive. `a` is the only one allowed an attribute.
const ALLOWED: &[&str] = &[
    "p", "br", "ul", "ol", "li", "em", "i", "strong", "b", "code", "pre", "a",
];

/// Tags whose contents are not prose: a `<style>` block's text is CSS and a `<script>`'s
/// is code, and neither belongs in a paragraph about an application.
const DROPPED_CONTENT: &[&str] = &["style", "script", "iframe", "svg", "video", "audio"];

/// The longest description a page will carry, in characters of markup. Flathub's longest
/// is tens of kilobytes of release notes; a page that prints all of them is a page nobody
/// scrolls, and four thousand pages of it is a deploy nobody waits for.
const MAX_LENGTH: usize = 8_000;

/// The longest link a page will print.
const MAX_HREF: usize = 400;

/// Filters AppStream markup to the allowlist and caps its length.
///
/// Returns `None` when nothing survives, which the caller renders as the sentence about
/// Alpine publishing no long description rather than as an empty box with a heading.
pub fn description(html: &str) -> Option<String> {
    let mut out = String::with_capacity(html.len().min(MAX_LENGTH));
    let mut rest = html;
    // The contents of a `<style>` we are dropping, until its own closing tag.
    let mut skipping: Option<String> = None;
    // Whether the `<a>` we dropped had no target: its `</a>` goes the same way, or the
    // page ends up with a closing tag it never opened.
    let mut dropped_link = false;
    while !rest.is_empty() {
        let Some(offset) = rest.find('<') else {
            if skipping.is_none() {
                push_capped(&mut out, rest);
            }
            break;
        };
        // The text before the tag is prose only when we are not inside a block whose
        // contents are not prose: `<style>body{color:red}</style>` has to lose the CSS too,
        // not just the tags around it.
        if skipping.is_none() && push_capped(&mut out, &rest[..offset]) {
            break; // the cap is reached; a tag after it would print past the budget
        }
        rest = &rest[offset..];
        let Some(end) = rest.find('>') else {
            // A `<` that never closes is text with a stray angle bracket, and the rest of
            // the document with it.
            push_capped(&mut out, rest);
            break;
        };
        let body = &rest[1..end];
        rest = &rest[end + 1..];
        let closing = body.starts_with('/');
        let name: String = body
            .trim_start_matches('/')
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        if let Some(ignored) = &skipping {
            if ignored == &name {
                skipping = None;
            }
            continue;
        }
        if !closing && DROPPED_CONTENT.contains(&name.as_str()) {
            skipping = Some(name);
            continue;
        }
        if !ALLOWED.contains(&name.as_str()) {
            // Includes `img`: an image inside a description is a screenshot wearing no
            // size, and this page shows screenshots in their own row instead.
            continue;
        }
        if name == "a" {
            if closing {
                if dropped_link {
                    dropped_link = false;
                } else {
                    out.push_str("</a>");
                }
                continue;
            }
            // A link to nowhere is a word with an underline: keep the word, drop the tag,
            // and drop its partner when it arrives.
            match link_target(body) {
                Some(href) => out.push_str(&format!(
                    "<a href=\"{href}\" rel=\"noopener noreferrer external\">"
                )),
                None => dropped_link = true,
            }
            continue;
        }
        if closing {
            out.push_str("</");
            out.push_str(&name);
            out.push('>');
            continue;
        }
        out.push('<');
        out.push_str(&name);
        out.push('>');
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// XML and HTML's named entities and the numeric ones, decoded.
///
/// A hub's metadata escapes what it means: a name containing `&` arrives as `&amp;`, and a
/// summary about `<=` arrives as `&lt;=`. Printing those as written would put an
/// ampersand-and-four-letters in a program's name, so every field a page shows goes
/// through here. An entity this does not know is left exactly as written: `&eacute;` in a
/// name is rarer than a page that has to explain itself, and the wrong answer is the one
/// that eats the rest of the string.
pub fn entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(offset) = rest.find('&') {
        out.push_str(&rest[..offset]);
        rest = &rest[offset + 1..];
        let Some(end) = rest.find(';') else {
            out.push('&');
            continue;
        };
        let entity = &rest[..end];
        let named = match entity {
            "amp" => Some("&"),
            "lt" => Some("<"),
            "gt" => Some(">"),
            "quot" => Some("\""),
            "apos" => Some("'"),
            "nbsp" => Some(" "),
            _ => None,
        };
        let number = entity
            .strip_prefix("#x")
            .or(entity.strip_prefix("#X"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .or_else(|| {
                entity
                    .strip_prefix('#')
                    .and_then(|digits| digits.parse().ok())
            });
        let decoded: Option<String> = match named {
            Some(text) => Some(text.to_string()),
            None => number.and_then(char::from_u32).map(|ch| ch.to_string()),
        };
        match decoded {
            Some(text) => {
                out.push_str(&text);
                rest = &rest[end + 1..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// Appends text, reporting whether this is where a page's description stops.
///
/// Cut at a character boundary, and with an ellipsis rather than mid-sentence silently: a
/// description that ends in the middle of a word should look like it does. The caller
/// stops reading on `true`, because a tag after the cut would print past the budget.
fn push_capped(out: &mut String, text: &str) -> bool {
    if out.len() + text.len() <= MAX_LENGTH {
        out.push_str(text);
        return false;
    }
    let room = MAX_LENGTH.saturating_sub(out.len());
    let mut keep = room;
    while keep > 0 && !text.is_char_boundary(keep) {
        keep -= 1;
    }
    out.push_str(&text[..keep]);
    out.push('…');
    out.push_str("</p>");
    true
}

/// The `href` of a tag, when it is an absolute `https` URL.
fn link_target(tag: &str) -> Option<String> {
    let (_, rest) = tag.split_once("href=\"")?;
    let href = rest.split('"').next()?.trim();
    let worth_printing = href.starts_with("https://")
        && !href.contains('<')
        && href.len() < MAX_HREF
        && !href.to_ascii_lowercase().contains("javascript:");
    worth_printing.then(|| escape_attribute(href))
}

/// Escapes what would end the attribute early, leaving an entity that is already one
/// alone: `&amp;` in a URL upstream wrote stays one entity rather than becoming two.
fn escape_attribute(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::with_capacity(value.len());
    for (index, ch) in chars.iter().copied().enumerate() {
        match ch {
            '&' if !starts_an_entity(&chars[index + 1..]) => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            other => out.push(other),
        }
    }
    out
}

/// Whether what follows an `&` is the rest of a character entity, `amp;` or `#39;`.
fn starts_an_entity(after: &[char]) -> bool {
    let mut seen = false;
    for ch in after {
        match ch {
            ';' => return seen,
            'a'..='z' | 'A'..='Z' | '0'..='9' | '#' => seen = true,
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_markup_upstream_writes_survives() {
        let html = description(
            "<p>VLC is a <em>player</em> that plays <code>dvd://</code>.</p>\n    \
             <ul><li>Free</li><li>Everywhere</li></ul>",
        )
        .expect("something");
        assert!(html.starts_with("<p>VLC is a <em>player</em>"), "{html}");
        assert!(
            html.contains("<ul><li>Free</li><li>Everywhere</li></ul>"),
            "{html}"
        );
    }

    #[test]
    fn a_style_or_a_script_from_a_hub_disappears_with_its_contents() {
        let html = description(
            "<div class=x><style>body{color:red}</style>text<script>alert(1)</script></div>",
        )
        .expect("something");
        assert_eq!(html, "text", "a hub's CSS is not our reader's prose");
    }

    #[test]
    fn a_link_keeps_its_target_when_it_is_https_and_loses_it_otherwise() {
        let html = description("<a href=\"https://www.videolan.org/vlc/\">VLC</a>").expect("link");
        assert!(
            html.contains("href=\"https://www.videolan.org/vlc/\""),
            "{html}"
        );
        assert!(html.contains("rel=\"noopener noreferrer external\""));
        assert_eq!(
            description("<a href=\"javascript:alert(1)\">click</a>").as_deref(),
            Some("click"),
            "a target we will not visit is not a link, and no closing tag either"
        );
        assert_eq!(
            description("<a href=\"http://unencrypted.example/\">x</a>").as_deref(),
            Some("x")
        );
    }

    #[test]
    fn an_ampersand_in_a_url_stays_one_entity() {
        let html = description("<a href=\"https://e/x?a=1&amp;b=2\">x</a>").expect("link");
        assert!(html.contains("a=1&amp;b=2"), "{html}");
        let html = description("<a href=\"https://e/x?a=1&b=2\">x</a>").expect("link");
        assert!(
            html.contains("a=1&amp;b=2"),
            "and a bare one becomes one: {html}"
        );
    }

    #[test]
    fn an_inline_image_is_left_to_the_screenshot_row() {
        assert_eq!(
            description("<p>Look: <img src=\"https://e/x.png\"></p>").as_deref(),
            Some("<p>Look: </p>")
        );
    }

    #[test]
    fn a_description_long_enough_to_be_release_notes_is_cut() {
        let body = "<p>".to_string() + &"x".repeat(20_000) + "</p>";
        let html = description(&body).expect("something");
        assert!(html.len() <= MAX_LENGTH + 16, "{} bytes", html.len());
        assert!(html.ends_with("…</p>"), "{}", &html[html.len() - 20..]);
    }

    #[test]
    fn a_description_cut_in_the_middle_of_a_word_does_not_cut_a_character() {
        let body = "<p>héllo ".to_string() + &"x".repeat(20_000);
        let html = description(&body).expect("something");
        assert!(html.contains("héllo"), "{html}");
        assert!(
            !html
                .chars()
                .next_back()
                .is_some_and(|ch| (ch as u32) > 127 && ch != '…'),
            "the cut lands on a boundary"
        );
    }

    #[test]
    fn nothing_left_after_filtering_is_nothing_said() {
        assert_eq!(description("<style>p{}</style>"), None);
        assert_eq!(description("<script>var x = 1;</script>"), None);
        assert_eq!(description("   "), None);
        assert_eq!(description(""), None);
    }

    #[test]
    fn a_hub_s_entity_comes_back_as_the_character_it_stands_for() {
        assert_eq!(
            entities("a &amp; b &lt; c &#39;d&#39; &eacute; &"),
            "a & b < c 'd' &eacute; &",
            "and an ampersand that is not an entity stays one character"
        );
    }

    #[test]
    fn a_stray_angle_bracket_ends_the_description_rather_than_eating_it() {
        assert_eq!(
            description("<p>fine</p>3 < 4").as_deref(),
            Some("<p>fine</p>3 < 4")
        );
    }
}
