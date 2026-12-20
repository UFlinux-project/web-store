//! The store's ranking rules, run over [`Rows`] instead of over an index.
//!
//! The desktop asks tantivy, which answers from postings with BM25 and the field
//! boosts below. The browser has the rows and these rules, and no index format:
//! every word has to match somewhere, and where it matched decides how high the
//! row sits. The weights are `ufstore-search`'s own, copied rather than
//! reinvented, because "a name is worth four times a keyword" is a decision the
//! desktop already made and a second site should not quietly revise.
//!
//! What that costs is stated in the plan and repeated here so nobody rediscovers
//! it: this is a sum of field weights, not BM25, so term frequency and document
//! length do not enter. For the queries that matter - one or two words, a person
//! looking for something - the head of the list is the same list. In a long tail
//! of a query that matches half the catalogue in prose, the two can differ.

use crate::fold;
use crate::index::IN_NAME;
use crate::index::IN_SUMMARY;
use crate::index::IN_TERMS;
use crate::index::Rows;

/// A match in the name.
pub const WEIGHT_NAME: u32 = 12;
/// A match that is only the start of a name word.
pub const WEIGHT_PREFIX: u32 = 5;
/// A match in the terms: id, package, commands, keywords, categories.
pub const WEIGHT_TERMS: u32 = 3;
/// A match in the one-line summary.
pub const WEIGHT_SUMMARY: u32 = 2;
/// Every word, adjacent, in the name.
pub const WEIGHT_PHRASE: u32 = 30;

/// Shortest typed word worth treating as a prefix, and longest indexed one. The
/// store's `MIN_PREFIX` and `MAX_PREFIX`: below two characters a prefix matches
/// half the list, past twelve nobody is still choosing an application.
pub const MIN_PREFIX: usize = 2;
pub const MAX_PREFIX: usize = 12;

/// What was asked for.
pub struct Query<'a> {
    pub text: &'a str,
    /// A chip, in the `category:<id>` or `source:<key>` spelling below. A filter,
    /// not a word: it never contributes to a score.
    pub filter: Option<&'a str>,
    /// The applications-only rule, which is the site's default and the store's
    /// `EntryKind::exploriable`.
    pub applications_only: bool,
}

impl Query<'_> {
    /// Nothing to ask, which is how the caller knows to show the browse list
    /// rather than a result list. The store's `Request::is_empty`, for the same
    /// reason: a page that opens saying "0 results" is a page that lied.
    ///
    /// A filter alone counts as something asked for, because it changes the list.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.filter.is_none()
    }
}

/// The filter for a category, in the one spelling a URL, a chip and a query share.
pub fn in_category(category: &str) -> String {
    format!("category:{category}")
}

/// The filter for a repository, which is what a chip offers when the catalogue has
/// no categories at all - the case for a catalogue built from Alpine's indexes,
/// which publish no AppStream data next to them.
pub fn in_source(source: &str) -> String {
    format!("source:{source}")
}

/// Whether a row is the kind the filter asks for.
fn matches(category: Option<&str>, source: &str, filter: &str) -> bool {
    match filter.split_once(':') {
        Some(("category", wanted)) => {
            category.is_some_and(|have| have.eq_ignore_ascii_case(wanted))
        }
        Some(("source", wanted)) => source.eq_ignore_ascii_case(wanted),
        // A filter nobody offered is a filter that matches nothing, rather than
        // one that silently shows everything: a typo in a URL should look wrong.
        _ => false,
    }
}

/// One answer: which row, and how well it matched.
#[derive(Debug, PartialEq, Eq)]
pub struct Hit {
    pub row: usize,
    pub score: u32,
}

/// The answer to a request, best first.
///
/// Ties break by position in the catalogue, which is browse order, so two builds
/// of the same data agree and a tie shows the better-ordered row first rather
/// than whichever the allocator reached.
pub fn search(rows: &Rows, query: &Query) -> Vec<Hit> {
    rank(
        rows.items
            .iter()
            .enumerate()
            .filter(|(_, r)| !query.applications_only || r.kind.exploriable())
            .map(|(i, r)| (i, r.category.as_deref(), r.source.as_str(), &r.text)),
        query,
    )
}

pub(crate) fn rank<'a>(
    rows: impl Iterator<
        Item = (
            usize,
            Option<&'a str>,
            &'a str,
            &'a crate::index::SearchText,
        ),
    >,
    query: &Query,
) -> Vec<Hit> {
    let typed = typed_words(query.text);
    let phrase = if typed.len() > 1 {
        Some(format!(" {} ", typed.join(" ")))
    } else {
        None
    };
    let category = query.filter;

    let padded: Vec<String> = typed.iter().map(|word| format!(" {word} ")).collect();

    let mut hits: Vec<Hit> = Vec::new();
    for (index, row_category, source, row) in rows {
        if let Some(wanted) = category
            && !matches(row_category, source, wanted)
        {
            continue;
        }
        // One scan of one string answers "could any of these words be here", and
        // for the majority of a catalogue that a query cannot match, that is the
        // only scan it gets.
        if !typed.iter().all(|word| row.anywhere(word)) {
            continue;
        }
        let mut score = 0u32;
        // A query with no words is a filter, and a filter is a question: everything
        // that passes it is an answer, at score zero, in browse order.
        let mut matched = true;
        for (word, word_padded) in typed.iter().zip(&padded) {
            let mut word_score = 0;
            if row.has(IN_NAME, word_padded) {
                word_score += WEIGHT_NAME;
            }
            if row.has(IN_TERMS, word_padded) {
                word_score += WEIGHT_TERMS;
            }
            if row.has(IN_SUMMARY, word_padded) {
                word_score += WEIGHT_SUMMARY;
            }
            // The prefix rule is what makes a half-typed name find the program, and
            // it is the only rule that has to look at each word of a name in turn.
            // A word already found exactly does not also need it.
            if word_score == 0 && row.starts_with_word(word) {
                word_score += WEIGHT_PREFIX;
            }
            if word_score == 0 {
                matched = false;
                break;
            }
            score += word_score;
        }
        if !matched {
            continue;
        }
        if let Some(phrase) = &phrase
            && row.phrase_in_name(phrase)
        {
            score += WEIGHT_PHRASE;
        }
        hits.push(Hit { row: index, score });
    }
    hits.sort_by(|left, right| right.score.cmp(&left.score).then(left.row.cmp(&right.row)));
    hits
}

/// Splits and folds what was typed, dropping repeats: two of one word are one
/// requirement, and counting them twice would rank a repeated word over a second
/// one.
fn typed_words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in fold(text).split(|ch: char| !ch.is_alphanumeric()) {
        if !word.is_empty() && !words.iter().any(|kept| kept == word) {
            words.push(word.to_string());
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EntryKind;
    use crate::index::IN_NAME;
    use crate::index::IN_SUMMARY;
    use crate::index::IN_TERMS;
    #[cfg(test)]
    use crate::index::Row;
    use crate::index::push_run;

    fn row(name: &str, summary: &str, kind: EntryKind, category: Option<&str>) -> Row {
        let name_words = crate::words(name);
        let summary_words = crate::words(summary);
        let mut terms = name_words.clone();
        terms.extend(summary_words.iter().cloned());
        terms.sort();
        terms.dedup();
        let mut run = String::new();
        push_run(&mut run, IN_NAME, &name_words);
        push_run(&mut run, IN_TERMS, &terms);
        push_run(&mut run, IN_SUMMARY, &summary_words);
        Row::stub(name, summary, kind, category, run)
    }

    fn rows(list: Vec<Row>) -> Rows {
        Rows {
            items: list,
            built_at: 0,
        }
    }

    fn query<'a>(text: &'a str) -> Query<'a> {
        Query {
            text,
            filter: None,
            applications_only: false,
        }
    }

    fn order(list: &Rows, text: &str) -> Vec<String> {
        search(list, &query(text))
            .into_iter()
            .map(|hit| list.items[hit.row].name.clone())
            .collect()
    }

    #[test]
    fn every_word_has_to_match_somewhere() {
        let list = rows(vec![row(
            "Text Editor",
            "edits text files",
            EntryKind::Application,
            None,
        )]);
        assert_eq!(order(&list, "text editor"), ["Text Editor"]);
        assert!(
            order(&list, "text spreadsheet").is_empty(),
            "one unmatched word is no match, so `text editor` cannot degrade into \
             everything mentioning text"
        );
    }

    #[test]
    fn a_name_beats_a_description_of_a_name() {
        let list = rows(vec![
            row("Notes", "a text editor", EntryKind::Application, None),
            row(
                "Text Editor",
                "writes things down",
                EntryKind::Application,
                None,
            ),
        ]);
        assert_eq!(order(&list, "text editor")[0], "Text Editor");
    }

    #[test]
    fn the_whole_phrase_in_a_name_beats_its_words_scattered() {
        let list = rows(vec![
            row(
                "Editor Tools",
                "text utilities and editor helpers",
                EntryKind::Application,
                None,
            ),
            row(
                "Text Editor",
                "writes things down",
                EntryKind::Application,
                None,
            ),
        ]);
        assert_eq!(order(&list, "text editor")[0], "Text Editor");
    }

    #[test]
    fn a_prefix_finds_an_application_being_typed() {
        let list = rows(vec![row(
            "Text Editor",
            "writes things down",
            EntryKind::Application,
            None,
        )]);
        assert_eq!(order(&list, "edi"), ["Text Editor"]);
        assert!(
            order(&list, "t").is_empty(),
            "one character is not a prefix, it is a shrug"
        );
    }

    #[test]
    fn accents_are_not_required_to_find_a_name_with_them() {
        let list = rows(vec![row(
            "Překladač",
            "translates",
            EntryKind::Application,
            None,
        )]);
        assert_eq!(order(&list, "prekladac"), ["Překladač"]);
        assert_eq!(order(&list, "Překladač"), ["Překladač"]);
    }

    #[test]
    fn a_category_chip_narrows_rather_than_searches() {
        let list = rows(vec![
            row(
                "Calculator",
                "counts",
                EntryKind::Application,
                Some("Utility"),
            ),
            row(
                "Calculator",
                "counts",
                EntryKind::Application,
                Some("Education"),
            ),
        ]);
        let filtered = search(
            &list,
            &Query {
                text: "calculator",
                filter: Some(&in_category("Utility")),
                applications_only: false,
            },
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(
            list.items[filtered[0].row].category.as_deref(),
            Some("Utility")
        );
    }

    #[test]
    fn the_applications_only_rule_is_the_store_s() {
        let list = rows(vec![
            row("Firefox", "browser", EntryKind::Application, None),
            row("firefox-debug", "symbols", EntryKind::Component, None),
        ]);
        let hits = search(
            &list,
            &Query {
                text: "firefox",
                filter: None,
                applications_only: true,
            },
        );
        assert_eq!(
            hits.len(),
            1,
            "a debug symbol package is not an application"
        );
    }

    #[test]
    fn blanks_are_not_a_query_but_a_chip_is() {
        assert!(
            Query {
                text: "   ",
                filter: None,
                applications_only: true
            }
            .is_empty()
        );
        assert!(
            !Query {
                text: "   ",
                filter: Some(&in_category("Utility")),
                applications_only: true
            }
            .is_empty()
        );
    }

    #[test]
    fn a_repository_chip_filters_by_the_source_a_row_came_from() {
        let list = rows(vec![row(
            "Firefox",
            "browser",
            EntryKind::Application,
            None,
        )]);
        let hits = search(
            &list,
            &Query {
                text: "",
                filter: Some(&in_source("apk:main")),
                applications_only: false,
            },
        );
        assert_eq!(hits.len(), 1);
        assert!(
            search(
                &list,
                &Query {
                    text: "",
                    filter: Some(&in_source("apk:community")),
                    applications_only: false,
                },
            )
            .is_empty(),
            "a row is not in a repository it did not come from"
        );
    }

    #[test]
    fn a_filter_nobody_offered_matches_nothing_rather_than_everything() {
        let list = rows(vec![row(
            "Firefox",
            "browser",
            EntryKind::Application,
            None,
        )]);
        assert!(
            search(
                &list,
                &Query {
                    text: "firefox",
                    filter: Some("catgory:Utility"),
                    applications_only: false,
                },
            )
            .is_empty(),
            "a typo in a URL should look wrong, not like a browse list"
        );
    }

    #[test]
    fn a_repeated_word_is_one_requirement() {
        let list = rows(vec![row(
            "Text Editor",
            "writes things down",
            EntryKind::Application,
            None,
        )]);
        let once = search(&list, &query("text"));
        let twice = search(&list, &query("text text"));
        assert_eq!(once[0].score, twice[0].score);
    }
}
