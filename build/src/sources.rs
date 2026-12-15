//! Where the data comes from.
//!
//! Alpine main and community plus one UFLinux manifest. Separate application
//! and system categories retain their existing shelves and priorities.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use sha2::Digest as _;
use ufstore_apk::ApkIndex;
use ufstore_core::Origin;
use ufstore_core::Source;
use ufstore_core::SourceKind;

/// The store revision the crates are pinned to in `Cargo.toml`, and the one
/// `aliases.json` is read from. They are the same number on purpose: the overlay
/// that names components and the code that judges a package by it belong to one
/// commit, and reading today's overlay with last month's classifier is how a
/// catalogue starts disagreeing with itself.
pub const STORE_REVISION: &str = "137e665eafccc66ccc45207bd05e755e546b0883";

/// Alpine 3.25, the release UFLinux is built on.
const MIRROR: &str = "https://dl-cdn.alpinelinux.org/alpine";
const BRANCH: &str = "v3.25";
const ARCH: &str = "x86_64";

/// The project's own repositories, published beside the system.
const DISTRO_REPO: &str = "https://repo.uflinux.org/apk/v3.25/uflinux";
const MANIFEST: &str = "https://repo.uflinux.org/apk/v3.25/uflinux/manifest.json";

/// One repository's index, parsed, with the source it came from.
pub struct Feed {
    pub source: Source,
    pub index: ApkIndex,
    /// The bytes it was parsed from, for the hash the refresh workflow compares.
    pub bytes: Vec<u8>,
}

/// One repository the site covers: its key, its URL, and what to call it.
struct Repository {
    /// The last part of the source key, and the fixture's file name.
    name: &'static str,
    url: String,
    title: &'static str,
    origin: Origin,
}

/// The two UFLinux catalog categories share the same authenticated origin.
fn repositories() -> Vec<Repository> {
    let alpine = |name: &'static str, title: &'static str| Repository {
        name,
        url: format!("{MIRROR}/{BRANCH}/{name}"),
        title,
        origin: Origin::Alpine,
    };
    vec![
        alpine("main", "Alpine main"),
        alpine("community", "Alpine community"),
        Repository {
            name: "uflinux",
            url: DISTRO_REPO.to_string(),
            title: "UFLinux system",
            origin: Origin::UflinuxDistro,
        },
        Repository {
            name: "uflinux-apps",
            url: DISTRO_REPO.to_string(),
            title: "UFLinux apps",
            origin: Origin::UflinuxApps,
        },
    ]
}

/// Adapt APKv3 fields to the text reader in the pinned store dependency.
fn project_index(bytes: &[u8], apps: bool) -> Result<ApkIndex, String> {
    let manifest: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let records = manifest["catalog"][ARCH]
        .as_object()
        .ok_or("Missing UFLinux architecture")?;
    let mut text = String::new();
    for row in records.values() {
        if (row["project"] == "apps") != apps {
            continue;
        }
        for (letter, key) in [
            ("P", "name"),
            ("V", "version"),
            ("C", "hashes"),
            ("A", "arch"),
            ("T", "description"),
            ("S", "file-size"),
            ("I", "installed-size"),
            ("U", "url"),
            ("L", "license"),
            ("o", "origin"),
            ("m", "maintainer"),
            ("t", "build-time"),
            ("c", "repo-commit"),
            ("D", "depends"),
            ("p", "provides"),
            ("i", "install-if"),
            ("k", "provider-priority"),
        ] {
            let value = match &row[key] {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::Array(a) => a
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => continue,
            };
            text.push_str(&format!("{letter}:{}\n", value.replace(['\r', '\n'], " ")));
        }
        text.push('\n');
    }
    if text.is_empty() {
        return Err("Empty UFLinux category".into());
    }
    Ok(ApkIndex::from_text(&text))
}

/// Fetches every index. With a fixture directory the same build runs offline,
/// which is what the tests and anyone without network access need.
pub fn gather(fixture: Option<&Path>) -> Result<Vec<Feed>, String> {
    let mut feeds = Vec::new();
    let manifest = if fixture.is_none() {
        Some(fetch(MANIFEST, 8_388_608)?)
    } else {
        None
    };
    for (position, repository) in repositories().into_iter().enumerate() {
        let project = repository.url == DISTRO_REPO;
        let index_url = if project {
            MANIFEST.to_string()
        } else {
            ufstore_apk::index_url(&repository.url, ARCH)
        };
        let bytes = match fixture {
            Some(directory) => std::fs::read(directory.join(format!("{}.tar.gz", repository.name)))
                .map_err(|error| format!("{}: {error}", directory.display()))?,
            None if project => manifest.as_ref().unwrap().clone(),
            None => fetch(&index_url, 40_000_000)?,
        };
        let index = if project && fixture.is_none() {
            project_index(&bytes, repository.origin == Origin::UflinuxApps)?
        } else {
            ApkIndex::from_tar_gz(&bytes)
                .map_err(|error| format!("{}: index would not parse: {error}", repository.name))?
        };
        feeds.push(Feed {
            source: Source {
                key: format!("apk:{}", repository.name),
                kind: SourceKind::Apk,
                title: repository.title.to_string(),
                url: Some(index_url),
                origin: repository.origin,
                enabled: true,
                managed: false,
                file: None,
                index: position as u16,
            },
            index,
            bytes,
        });
    }
    Ok(feeds)
}

/// The published alias overlay, or `None` when it is unavailable.
///
/// Its absence is not fatal: `Aliases::builtin()` is the same table minus
/// whatever the apps repository added since, so a build without it shows a
/// slightly less generous application list rather than failing. The report says
/// which one happened, because a silent difference is the kind that gets blamed
/// on the data.
pub fn aliases(fixture: Option<&Path>) -> Option<String> {
    match fixture {
        Some(directory) => std::fs::read_to_string(directory.join("aliases.json")).ok(),
        None => fetch(&format!(
            "https://raw.githubusercontent.com/UFlinux-project/store/{STORE_REVISION}/data/aliases.json"
        ), 2_000_000)
            .ok()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
    }
}

/// The site's own additions to the overlay, read from this repository.
///
/// Committed rather than fetched because these are claims we make and can be
/// argued with in a diff: our applications under the component ids the hubs
/// repackage them under, so that one card offers both install commands.
pub fn local_overlay() -> Option<String> {
    let path = repo_file("data/aliases.local.json");
    std::fs::read_to_string(&path)
        .map_err(|error| {
            eprintln!("site-build: {path:?}: {error}, using the published overlay alone")
        })
        .ok()
}

/// The published overlay with ours merged on top, as the JSON
/// [`ufstore_catalog::Aliases::from_json`] reads.
///
/// Merged as text rather than as two [`ufstore_catalog::Aliases`] because that is
/// the type with a parser and a validator, and a second implementation of "the
/// later file wins" in the caller is how two files start disagreeing about who is
/// right. Going through the same parser also means a typo in our own file fails
/// the build in the same words it would fail the store's.
pub fn merged_overlay(published: Option<&str>, local: Option<&str>) -> Result<String, String> {
    let mut merged: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    for text in [published, local].into_iter().flatten() {
        let parsed: BTreeMap<String, serde_json::Value> =
            serde_json::from_str(text).map_err(|error| format!("overlay: {error}"))?;
        for (package, id) in parsed {
            if package.starts_with('_') {
                continue;
            }
            merged.insert(package, id);
        }
    }
    if merged.is_empty() {
        return Err(
            "both alias overlays are empty: the application list is built from them".into(),
        );
    }
    serde_json::to_string(&merged).map_err(|error| format!("overlay: {error}"))
}

/// The bytes every source contributed, hashed. What the daily workflow compares with
/// the live site to decide whether a rebuild is worth asking for.
///
/// Keyed pairs rather than feeds, because a hub's contribution to the fingerprint is its
/// summary and nothing else: a hub's documents change without the catalogue changing, and
/// a fingerprint that moved every time Flathub fixed a typo would rebuild and republish
/// the site daily for no reader's benefit. The apk indexes are the same story the other
/// way round: they are the list, in full.
pub fn fingerprint(named: &[(&str, &[u8])]) -> String {
    let mut hash = sha2::Sha256::new();
    for (key, bytes) in named {
        hash.update(key.as_bytes());
        hash.update(bytes);
    }
    let digest = hash.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A file in this repository, wherever the build was started from.
pub fn repo_file(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

/// One GET, with a ceiling on size and time.
pub fn fetch(url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    // The ceiling is generous for an index and small enough that a mirror serving
    // an error page as `application/octet-stream` cannot end the build by swapping.
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "60",
            "--compressed",
            "--max-filesize",
        ])
        .arg(max_bytes.to_string())
        .arg(url)
        .output()
        .map_err(|error| format!("curl: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{url}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_categories_do_not_duplicate_packages() {
        let data = br#"{"catalog":{"x86_64":{"one":{"project":"apps","name":"files","version":"1-r0"},"two":{"project":"kernel","name":"linux","version":"2-r0"}}}}"#;
        assert_eq!(project_index(data, true).unwrap().len(), 1);
        assert_eq!(project_index(data, false).unwrap().len(), 1);
    }

    #[test]
    fn the_project_s_own_repositories_are_covered() {
        let names: Vec<&str> = repositories().iter().map(|r| r.name).collect();
        assert_eq!(
            names,
            vec!["main", "community", "uflinux", "uflinux-apps"],
            "four indexes, and the order is the order the source list shows"
        );
        let apps = repositories()
            .into_iter()
            .find(|r| r.name == "uflinux-apps")
            .expect("the apps repository is covered");
        assert_eq!(apps.origin, Origin::UflinuxApps);
        assert_eq!(apps.url, DISTRO_REPO);
    }

    #[test]
    fn our_overlay_wins_and_a_comment_line_is_not_a_package() {
        let published = r#"{"firefox":"org.mozilla.firefox","photocraft":"photocraft"}"#;
        let local = r#"{"_comment":["a note"],"photocraft":"ai.storyteller.photocraft"}"#;
        let merged = merged_overlay(Some(published), Some(local)).expect("merges");
        let parsed: BTreeMap<String, String> = serde_json::from_str(&merged).expect("json");
        assert_eq!(
            parsed.get("firefox").map(String::as_str),
            Some("org.mozilla.firefox")
        );
        assert_eq!(
            parsed.get("photocraft").map(String::as_str),
            Some("ai.storyteller.photocraft"),
            "the later file is the one that knows"
        );
        assert!(
            !parsed.contains_key("_comment"),
            "a comment is not a package, and the validator would say so"
        );
    }

    #[test]
    fn an_overlay_with_nothing_in_it_is_an_error_not_an_empty_list() {
        assert!(merged_overlay(Some("{}"), Some("{}")).is_err());
        assert!(merged_overlay(None, None).is_err());
    }

    /// The committed file has to survive the same parser the store's does, or the
    /// build fails at three in the morning on a line somebody typed by hand.
    #[test]
    fn the_committed_overlay_parses() {
        let text =
            std::fs::read_to_string(repo_file("data/aliases.local.json")).expect("committed");
        let merged = merged_overlay(Some(&text), None).expect("parses as an overlay");
        let aliases = ufstore_catalog::Aliases::from_json(&merged).expect("validates");
        assert!(
            aliases
                .component_for("photocraft")
                .is_some_and(|id| id == "ai.storyteller.photocraft")
        );
    }
}
