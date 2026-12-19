//! What the site says, and how it decides what to say.
//!
//! This crate is the whole reason the workspace has three members. A row's
//! sentence, a category's word, the folding a query has to share with the data:
//! each is needed twice, once by `site-build` to write HTML and once by the
//! browser module to redraw the same list after a keystroke. Duplicated, those
//! drift, and the drift is invisible until someone notices the web page and the
//! desktop describing the same package in two voices. Here there is one
//! definition and two callers.
//!
//! It is also deliberately free of both `web_sys` and `std::fs`, so it compiles
//! for `wasm32-unknown-unknown` and for the host, and so `site-build` can time
//! a search over a real catalogue on the machine that built it.

use std::collections::BTreeMap;

pub use ufstore_catalog::EntryKind;
use ufstore_core::ComponentId;

pub mod index;
pub mod locale;
pub mod rows;
pub mod search;

/// The catalogue's own key for a component id, which is what a row's `id` holds.
///
/// The desktop case-folds an id before filing an entry under it, so Flathub's
/// `org.gimp.GIMP` is filed as `org.gimp.gimp` and the hub's capitals survive only in
/// the offering's branch. Anything that looks a row up by id - a shelf's hand-written
/// list, a hub's words for a detail page - has to fold the same way, or it misses every
/// application whose id has a capital in it, which is most of Flathub.
pub fn catalogue_key(raw: &str) -> String {
    ComponentId::new(raw)
        .map(|id| id.as_str().to_string())
        .unwrap_or_else(|| raw.to_string())
}

/// One AppStream category, as the chip and the heading will show it.
///
/// The spellings AppStream publishes are not words to put in front of a person:
/// `Office` and `Development` read as file categories, and `AudioVideo` is two
/// words run together. The list is the set the catalogue actually mentions, so
/// an unmapped category falls through title-cased rather than disappearing - a
/// category with no card is a category a person cannot reach.
pub fn category_label(category: &str) -> String {
    let words: &str = match category {
        "AudioVideo" => "Sound and video",
        "Communication" => "Communication",
        "Development" => "Development",
        "Education" => "Education",
        "Game" | "Games" => "Games",
        "Graphics" => "Graphics",
        "Network" | "Web" => "Internet",
        "Office" => "Office",
        "Science" => "Science",
        "Settings" | "System" => "System",
        "Utility" | "Utilities" => "Utilities",
        // An id with no entry here is still a category a person can reach; it is
        // spelled as it spells itself rather than dropped.
        _ => return title_case(category),
    };
    words.to_string()
}

/// Turns an AppStream id into words without inventing a sentence about it.
pub fn title_case(text: &str) -> String {
    text.split(['-', '_', ' '])
        .filter(|part| !part.is_empty())
        .flat_map(|part| {
            // `MachineLearning` is two words that a schema ran together; `AI` stays
            // as it is, because lowercasing an acronym is a worse guess.
            let mut words: Vec<String> = Vec::new();
            for ch in part.chars() {
                match (words.last_mut(), ch.is_uppercase()) {
                    (Some(last), true) if !last.chars().last().is_some_and(char::is_uppercase) => {
                        words.push(ch.to_string());
                    }
                    (Some(last), _) => last.push(ch),
                    (None, _) => words.push(ch.to_string()),
                }
            }
            words
        })
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The letters on a tile for something with no artwork.
///
/// Alpine's `<icon>` entries are themed icon names and a browser has no icon
/// theme, so most entries arrive with nothing to show. Two letters of the name
/// are better than a box of nothing: they identify, they are stable between
/// builds, and they cost no request. Names beginning with a non-letter keep
/// their first characters rather than being dropped, because `9base` is a real
/// package and `BB` would be a lie.
pub fn monogram(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let letters: Vec<char> = match words.as_slice() {
        [] => return "?".to_string(),
        [only] => only.chars().take(2).collect(),
        [first, second, ..] => {
            let mut taken = first.chars().take(1).chain(second.chars().take(1));
            taken.by_ref().take(2).collect()
        }
    };
    letters.into_iter().flat_map(char::to_uppercase).collect()
}

/// Which of the two tiles a row gets: upstream's artwork when the metadata
/// carries a URL, a monogram otherwise.
pub fn tile<'a>(name: &str, icons: &'a [String]) -> Tile<'a> {
    match icons.iter().find(|icon| icon.starts_with("https://")) {
        Some(url) => Tile::Remote(url),
        None => Tile::Letters(monogram(name)),
    }
}

/// The icon area of a row.
#[derive(Debug, PartialEq, Eq)]
pub enum Tile<'a> {
    /// Artwork upstream published, fetched by the browser and allowed to fail:
    /// a missing picture costs a monogram, not a row.
    Remote(&'a str),
    Letters(String),
}

impl Tile<'_> {
    /// The markup for the tile, sized so nothing shifts when a picture loads.
    pub fn html(&self) -> String {
        self.html_with_fallback("")
    }

    /// Keep a monogram available when a remote icon fails to load.
    ///
    /// The monogram is an element, not a pseudo-element keyed off an attribute: the card's
    /// own grid cell has to be filled by something the page states, and a fallback that only
    /// exists while a stylesheet's `:has()` matches is a fallback the markup cannot show on
    /// its own. The stylesheet hides it while the picture is there, exactly as it hides a
    /// feature card's `feature-fallback`.
    pub fn html_with_fallback(&self, letters: &str) -> String {
        match self {
            Self::Remote(url) => format!(
                "<span class=\"icon\" aria-hidden=\"true\"><span class=\"icon-fallback\">{}</span>\
                 <img src=\"{}\" loading=\"lazy\" \
                 decoding=\"async\" referrerpolicy=\"no-referrer\" width=\"48\" height=\"48\" \
                 alt=\"\"></span>",
                esc(letters),
                esc(url)
            ),
            Self::Letters(letters) => format!(
                "<span class=\"icon letters\" aria-hidden=\"true\">{}</span>",
                esc(letters)
            ),
        }
    }
}

/// Escapes text for an HTML text node or a quoted attribute.
///
/// Package summaries are upstream's sentences and contain `&`, `<` and the
/// occasional stray quote; a summary containing `<b` would otherwise swallow
/// the rest of the page.
pub fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Lowercases and strips accents, so `prekladac` finds `Překladač`.
///
/// A distro that documents itself in Czech cannot require a person to type
/// háčeks, and the desktop's index folds the same way (`AsciiFoldingFilter` in
/// `ufstore-search`), which is the reason this lives here rather than in the
/// browser module: the query and the data must agree about what a word is.
///
/// The table covers the accented Latin this catalogue can contain - Czech,
/// Slovak, Polish, German, French, Spanish, Turkish, Nordic - as one match
/// rather than as a Unicode library. An unknown character is kept, not dropped:
/// a CJK name searched as typed should still match itself.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match fold_char(ch) {
            Some(plain) => out.push_str(plain),
            None => out.extend(ch.to_lowercase()),
        }
    }
    out
}

/// One character's plain form, if it has one.
fn fold_char(ch: char) -> Option<&'static str> {
    Some(match ch {
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => "a",
        'Č' | 'č' | 'Ç' | 'ç' => "c",
        'Ď' | 'ď' | 'Đ' | 'đ' => "d",
        'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' => "e",
        'Ě' | 'ě' => "e",
        'Ĝ' | 'ĝ' | 'Ğ' | 'ğ' | 'Ģ' | 'ģ' | 'Ġ' | 'ġ' => "g",
        'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => "i",
        'İ' => "i",
        'Ł' | 'ł' => "l",
        'Ń' | 'ń' | 'Ň' | 'ň' | 'Ñ' | 'ñ' => "n",
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => "o",
        'Ŕ' | 'ŕ' | 'Ř' | 'ř' => "r",
        'Ś' | 'ś' | 'Š' | 'š' => "s",
        'Ť' | 'ť' | 'Ţ' | 'ţ' => "t",
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' => "u",
        'Ů' | 'ů' => "u",
        'Ý' | 'ý' | 'Ÿ' => "y",
        'Ž' | 'ž' | 'Ż' | 'ż' | 'Ź' | 'ź' => "z",
        'Æ' | 'æ' => "ae",
        'Œ' | 'œ' => "oe",
        'Þ' | 'þ' => "th",
        'ß' | 'ẞ' => "ss",
        _ => return None,
    })
}

/// Splits text into folded words, dropping everything that is not a letter or a
/// digit. Shared by the index and the query so neither can be cleverer than the
/// other.
pub fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// Counts per category, biggest first, which is the order the chips go in.
///
/// Each entry is the AppStream id, the words to show for it, and how many entries
/// carry it: the id is what a chip filters on, the words are what it says.
///
/// A category with no entries is not mentioned, which is the store's rule for
/// Explore: a machine with no games in its repositories gets no Games card.
pub fn category_counts(
    categories: impl IntoIterator<Item = String>,
) -> Vec<(String, String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for category in categories {
        *counts.entry(category).or_default() += 1;
    }
    let mut ordered: Vec<(String, String, usize)> = counts
        .into_iter()
        .map(|(category, count)| (category.clone(), category_label(&category), count))
        .collect();
    ordered.sort_by(|left, right| right.2.cmp(&left.2).then_with(|| left.1.cmp(&right.1)));
    ordered
}

/// `28663` as `28,663`.
///
/// The catalogue's numbers are big enough to need it, and a reader shown `28663
/// packages` parses them by luck. Shared because the same count appears in generated
/// HTML and in a sentence the browser module writes after a keystroke, and those two
/// must not disagree about how a number looks.
pub fn thousands(count: usize) -> String {
    let digits = count.to_string();
    digits
        .as_bytes()
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                format!(",{}", *byte as char)
            } else {
                (*byte as char).to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_numbers_are_readable() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1_000_000), "1,000,000");
        assert_eq!(thousands(28_663), "28,663");
    }

    #[test]
    fn accented_names_are_found_by_plain_typing() {
        assert_eq!(fold("Překladač"), "prekladac");
        assert_eq!(fold("Žluťoučký Kůň"), "zlutoucky kun");
        assert_eq!(fold("GNOME Text Editor"), "gnome text editor");
    }

    #[test]
    fn a_name_nobody_can_fold_is_kept_rather_than_dropped() {
        assert_eq!(fold("日本語"), "日本語");
        assert_eq!(
            words("C++"),
            ["c"],
            "punctuation is where a word ends, not a character to keep"
        );
    }

    #[test]
    fn monograms_take_two_words_when_there_are_two() {
        assert_eq!(monogram("Text Editor"), "TE");
        assert_eq!(monogram("Firefox"), "FI");
        assert_eq!(monogram("9base"), "9B");
        assert_eq!(monogram(""), "?");
    }

    #[test]
    fn a_summary_with_markup_cannot_swallow_the_page() {
        assert_eq!(esc("a <b> & \"c\""), "a &lt;b&gt; &amp; &quot;c&quot;");
    }

    #[test]
    fn categories_are_words_and_biggest_first() {
        let counts = category_counts([
            "Utility".into(),
            "Utility".into(),
            "AudioVideo".into(),
            "Network".into(),
        ]);
        assert_eq!(
            counts,
            vec![
                ("Utility".to_string(), "Utilities".to_string(), 2),
                ("Network".to_string(), "Internet".to_string(), 1),
                ("AudioVideo".to_string(), "Sound and video".to_string(), 1),
            ]
        );
    }

    #[test]
    fn an_unknown_category_is_still_reachable() {
        assert_eq!(category_label("MachineLearning"), "Machine Learning");
        assert_eq!(category_label("AI_Research"), "AI Research");
    }
}
