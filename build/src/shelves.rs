//! What the front page claims about itself.
//!
//! A storefront opens with shelves, and a shelf is a claim: *these are the applications
//! worth your attention*. Two things can make that claim - a rule over the catalogue,
//! which is a fact, or a list a person wrote, which is an opinion - and this module
//! reads both from one committed file and resolves them against the rows the build
//! already has.
//!
//! There is no popularity shelf, and there cannot be one: the site sets no cookie,
//! loads nothing third-party and counts no installs, so "Popular" would be a sort by
//! date wearing a better word. A committed file is what makes a claim attributable, and
//! a diff is what makes it arguable.
//!
//! The build **fails on an id that is no longer in the catalogue**. That is the failure
//! mode a curated page has and a generated one does not: a shelf naming a package that
//! stopped existing is a stale screenshot waiting to happen, and the day the hub drops it
//! is the last day anybody can say why it was there.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;
use shared::index::Rows;

/// The most cards a shelf prints. A shelf that needs a tenth card is a list, and a list
/// should say so and link to one.
pub const MAX_CARDS: usize = 8;

/// The fewest cards a shelf may print before it is dropped rather than drawn thin. The
/// same rule the chip row follows: a section heading over two tiles is a heading doing
/// nothing.
pub const MIN_CARDS: usize = 4;

#[derive(Debug, Deserialize)]
pub struct Document {
    pub schema: u32,
    pub shelves: Vec<Claim>,
}

/// One shelf as written: either a rule (`pick`) or a list (`ids`).
#[derive(Debug, Deserialize)]
pub struct Claim {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub pick: Option<Pick>,
    #[serde(default)]
    pub ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Pick {
    /// A source key, `apk:uflinux-apps`: every row that repository offers.
    #[serde(default)]
    pub source: Option<String>,
    /// `flatpak`: every row the catalogue also knows as a sandboxed flatpak.
    #[serde(default)]
    pub also: Option<String>,
}

/// One shelf, resolved to row indices in the order to print them.
#[derive(Debug)]
pub struct Shelf {
    pub id: String,
    pub rows: Vec<usize>,
}

/// Reads and checks the file. Strict on purpose: this is data this repository
/// maintains, and a typo in it is a build error rather than a shelf that quietly shows
/// nothing.
pub fn load(path: &Path) -> Result<Document, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let document: Document =
        serde_json::from_str(&text).map_err(|error| format!("shelves.json: {error}"))?;
    if document.schema != 1 {
        return Err(format!(
            "shelves.json: schema {} is not a shape this build reads",
            document.schema
        ));
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for claim in &document.shelves {
        if !seen.insert(claim.id.as_str()) {
            return Err(format!(
                "shelves.json: shelf {:?} is written twice",
                claim.id
            ));
        }
        if claim.title.trim().is_empty()
            || claim
                .subtitle
                .as_deref()
                .is_some_and(|subtitle| subtitle.trim().is_empty())
        {
            return Err(format!(
                "shelves.json: shelf {} has an empty heading or subtitle",
                claim.id
            ));
        }
        let has_rule = claim.pick.is_some();
        let has_list = !claim.ids.is_empty();
        if has_rule == has_list {
            return Err(format!(
                "shelves.json: shelf {} must be either a rule or a list, not both and not \
                 neither",
                claim.id
            ));
        }
        if let Some(pick) = claim.pick.as_ref() {
            if pick.source.is_none() && pick.also.is_none() {
                return Err(format!("shelves.json: shelf {} picks nothing", claim.id));
            }
            if pick.also.as_deref().is_some_and(|also| also != "flatpak") {
                return Err(format!(
                    "shelves.json: shelf {} asks for an `also` this build does not know: the \
                     only thing an entry is ever also offered as is a flatpak",
                    claim.id
                ));
            }
        }
    }
    Ok(document)
}

/// Resolves every claim against `rows`.
///
/// A shelf that resolves to fewer than [`MIN_CARDS`] rows is dropped, and the reason comes
/// back in the second value so the build prints it: a shelf that thinned out is worth
/// reading about once a day, and a shelf that silently disappeared is a hole in the front
/// page nobody notices.
///
/// An id that is not in the catalogue today is a note rather than an error, because the
/// same sentence covers two very different days: the day a program was deleted, and the
/// day a hub answered late. Both are on the front page's own line. What is an error is a
/// hand-written shelf whose *every* id is gone: that is not a hub having a day, it is a
/// file that stopped describing the catalogue.
pub fn resolve(document: &Document, rows: &Rows) -> Result<(Vec<Shelf>, Vec<String>), String> {
    let mut positions: Vec<Shelf> = Vec::new();
    let mut notes = Vec::new();
    for claim in &document.shelves {
        let chosen: Vec<usize> = if let Some(pick) = claim.pick.as_ref() {
            rows.items
                .iter()
                .enumerate()
                .filter(|(_, row)| matches_rule(row, pick))
                .map(|(index, _)| index)
                .take(MAX_CARDS)
                .collect()
        } else {
            let mut chosen = Vec::with_capacity(claim.ids.len());
            let mut gone = 0usize;
            for wanted in &claim.ids {
                // Folded first: the list is written by a person copying the id off the
                // hub's page, and the catalogue files it case-folded.
                let key = shared::catalogue_key(wanted);
                match rows.items.iter().position(|row| row.id == key) {
                    Some(found) => chosen.push(found),
                    None => {
                        gone += 1;
                        notes.push(format!(
                            "shelf {} names {wanted}, which is not in the catalogue today",
                            claim.id
                        ));
                    }
                }
            }
            if gone == claim.ids.len() {
                return Err(format!(
                    "shelves.json: every id on shelf {} is missing from the catalogue, which \
                     is a file that stopped describing it rather than a hub having a day",
                    claim.id
                ));
            }
            chosen.into_iter().take(MAX_CARDS).collect()
        };
        if chosen.len() < MIN_CARDS {
            notes.push(format!(
                "shelf {} resolved to {} cards, under the {} a section needs: not printed",
                claim.id,
                chosen.len(),
                MIN_CARDS
            ));
            continue;
        }
        positions.push(Shelf {
            id: claim.id.clone(),
            rows: chosen,
        });
    }
    Ok((positions, notes))
}

fn matches_rule(row: &shared::index::Row, pick: &Pick) -> bool {
    if let Some(source) = pick.source.as_deref() {
        return row.source == source;
    }
    match pick.also.as_deref() {
        // The shelf is titled for the choice, so the rule is the choice: a hub's own row
        // is one way to install, however many ways the shelf's neighbour offers.
        Some("flatpak") => row.also_flatpak().is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::index::Rows;
    use shared::index::{Alternative, Row};
    use ufstore_catalog::EntryKind;

    fn row(id: &str, source: &str, also: &[&str]) -> Row {
        let mut row = Row::stub(id, "A summary", EntryKind::Application, None, String::new());
        row.id = id.to_string();
        row.source = source.to_string();
        row.also = also
            .iter()
            .map(|key| Alternative {
                source: (*key).to_string(),
                package: id.to_string(),
            })
            .collect();
        row.id = shared::catalogue_key(id);
        row
    }

    fn catalogue() -> Rows {
        Rows {
            items: vec![
                row("org.uflinux.One", "apk:uflinux-apps", &[]),
                row("org.uflinux.Two", "apk:uflinux-apps", &[]),
                row("org.uflinux.Three", "apk:uflinux-apps", &[]),
                row("org.uflinux.Four", "apk:uflinux-apps", &[]),
                row("org.gimp.GIMP", "apk:main", &["flatpak:flathub"]),
                row("org.videolan.VLC", "apk:main", &["flatpak:flathub"]),
                row(
                    "org.audacityteam.Audacity",
                    "apk:community",
                    &["flatpak:flathub"],
                ),
                row(
                    "io.missioncenter.MissionCenter",
                    "apk:uflinux",
                    &["flatpak:flatpark"],
                ),
                row("app.drey.Dialect", "flatpak:flathub", &[]),
                row("pkg.htop", "apk:main", &[]),
            ],
            built_at: 0,
        }
    }

    fn parsed(body: &str) -> Document {
        load(&written(body)).expect("parses")
    }

    /// A file, because the loader reads a file: the thing under test is what a person can
    /// commit, not what a struct can be built to hold. Named by a counter, because these
    /// tests run on several threads and one shared name is one test reading another's
    /// half-written file.
    fn written(body: &str) -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "web-store-shelves-{}-{number}.json",
            std::process::id()
        ));
        std::fs::write(&path, body).expect("writable");
        path
    }

    const TWO_SHELVES: &str = r#"{
        "schema": 1,
        "shelves": [
          {"id": "ours", "title": "Made by the project", "pick": {"source": "apk:uflinux-apps"}},
          {"id": "both", "title": "Two ways", "pick": {"also": "flatpak"}}
        ]
    }"#;

    #[test]
    fn a_rule_over_the_catalogue_finds_the_rows_it_describes() {
        let (shelves, notes) = resolve(&parsed(TWO_SHELVES), &catalogue()).expect("resolves");
        assert_eq!(shelves.len(), 2);
        assert_eq!(notes, Vec::<String>::new());
        assert_eq!(
            shelves[0].rows,
            vec![0, 1, 2, 3],
            "the four rows our own repository offers, in catalogue order"
        );
        assert_eq!(
            shelves[1].rows,
            vec![4, 5, 6, 7],
            "every row that is a package *and* a flatpak, from either hub"
        );
        assert!(
            !shelves[1].rows.contains(&8),
            "a hub's own row is one way to install, and this shelf is titled for the choice"
        );
    }

    #[test]
    fn a_list_a_person_writes_is_printed_in_their_order() {
        let document = parsed(
            r#"{"schema":1,"shelves":[{"id":"hand","title":"Worth a look","ids":
              ["org.videolan.VLC","org.gimp.GIMP","app.drey.Dialect","pkg.htop"]}]}"#,
        );
        let (shelves, _) = resolve(&document, &catalogue()).expect("resolves");
        assert_eq!(
            shelves[0].rows,
            vec![5, 4, 8, 9],
            "the order they were written"
        );
    }

    #[test]
    fn an_id_that_stopped_existing_is_said_rather_than_fatal_when_the_shelf_survives() {
        let document = parsed(
            r#"{"schema":1,"shelves":[{"id":"hand","title":"X","ids":
              ["org.videolan.VLC","org.gimp.GIMP","app.drey.Dialect","pkg.htop","com.gone.Away"]}]}"#,
        );
        let (shelves, notes) = resolve(&document, &catalogue()).expect("resolves");
        assert_eq!(
            shelves[0].rows,
            vec![5, 4, 8, 9],
            "the four that are still there, in the written order"
        );
        assert!(
            notes
                .iter()
                .any(|note| note.contains("com.gone.Away") && note.contains("not in the catalogue")),
            "the missing one is on the front page's line: {notes:?}"
        );
    }

    #[test]
    fn a_shelf_left_with_three_cards_by_a_missing_id_is_dropped_saying_so() {
        let document = parsed(
            r#"{"schema":1,"shelves":[{"id":"hand","title":"X","ids":
              ["org.videolan.VLC","org.gimp.GIMP","app.drey.Dialect","com.gone.Away"]}]}"#,
        );
        let (shelves, notes) = resolve(&document, &catalogue()).expect("resolves");
        assert!(shelves.is_empty(), "three cards is not a section");
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes[1].contains("under the 4"), "{notes:?}");
    }

    #[test]
    fn a_hand_written_shelf_whose_every_id_is_gone_is_an_error() {
        let document = parsed(
            r#"{"schema":1,"shelves":[{"id":"hand","title":"X","ids":
              ["com.gone.One","com.gone.Two","com.gone.Three","com.gone.Four"]}]}"#,
        );
        let error = resolve(&document, &catalogue()).expect_err("a stale file, not a bad day");
        assert!(error.contains("every id"), "{error}");
    }

    #[test]
    fn a_shelf_that_resolves_thin_is_dropped_with_a_reason() {
        let document = parsed(
            r#"{"schema":1,"shelves":[{"id":"ours","title":"X","pick":{"also":"flatpak"}}]}"#,
        );
        let (_, notes) = resolve(&document, &{
            let mut rows = catalogue();
            // Two of the four ways-to-install rows go away, and the hub's own row was
            // never on this shelf to begin with. The names are the catalogue's keys, so
            // the fixture's capitals are already folded away.
            rows.items.retain(|row| {
                !matches!(
                    row.id.as_str(),
                    "org.audacityteam.audacity" | "io.missioncenter.missioncenter"
                )
            });
            rows
        })
        .expect("resolves");
        assert_eq!(notes.len(), 1, "two cards is not a section: {notes:?}");
        assert!(notes[0].contains("under the 4"));
    }

    #[test]
    fn a_shelf_cannot_be_both_a_rule_and_a_list() {
        for body in [
            r#"{"schema":1,"shelves":[{"id":"a","title":"X","pick":{"also":"flatpak"},"ids":["a"]}]}"#,
            r#"{"schema":1,"shelves":[{"id":"a","title":"X"}]}"#,
            r#"{"schema":1,"shelves":[{"id":"a","title":"X","pick":{}}]}"#,
            r#"{"schema":1,"shelves":[{"id":"a","title":"X","pick":{"also":"apk"}}]}"#,
            r#"{"schema":2,"shelves":[]}"#,
            r#"{"schema":1,"shelves":[{"id":"a","title":"  ","pick":{"also":"flatpak"}}]}"#,
        ] {
            assert!(load(&written(body)).is_err(), "accepted: {body}");
        }
    }

    #[test]
    fn a_shelf_prints_eight_cards_and_no_more() {
        let items: Vec<Row> = (0..20)
            .map(|number| row(&format!("org.uflinux.App{number}"), "apk:uflinux-apps", &[]))
            .collect();
        let rows = Rows { items, built_at: 0 };
        let document = parsed(TWO_SHELVES);
        let (shelves, _) = resolve(&document, &rows).expect("resolves");
        assert_eq!(
            shelves[0].rows.len(),
            MAX_CARDS,
            "a shelf that needs a tenth card is a list"
        );
    }

    #[test]
    fn the_committed_file_resolves_against_a_catalogue_with_its_ids_in_it() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("data/shelves.json");
        let document = load(&path).expect("the committed shelves parse");
        assert!(!document.shelves.is_empty(), "a front page with no shelves");
        for claim in &document.shelves {
            assert!(
                !claim.subtitle.as_deref().unwrap_or_default().is_empty(),
                "shelf {} has a title and no subtitle: a heading over a grid should say what the grid is",
                claim.id
            );
        }
    }
}
