//! Where the data comes from.
//!
//! Two Alpine indexes and one file from the store, at a pinned revision. The
//! matrix lives here rather than in a config file because it is four strings and
//! because a build that silently fetched a different architecture than the one
//! the desktop runs would produce a list nobody can reproduce.
//!
//! Fetching is `curl`, as a child process, for three reasons: the build needs no
//! HTTP stack of its own, `curl` is on every image this runs on, and
//! `--max-filesize` refuses an index that has grown past any sane size before it
//! fills the disk.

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

/// Alpine 3.24, the release UFLinux is built on.
const MIRROR: &str = "https://dl-cdn.alpinelinux.org/alpine";
const BRANCH: &str = "v3.24";
const ARCH: &str = "x86_64";

/// One repository's index, parsed, with the source it came from.
pub struct Feed {
    pub source: Source,
    pub index: ApkIndex,
    /// The bytes it was parsed from, for the hash the refresh workflow compares.
    pub bytes: Vec<u8>,
}

/// The two repositories the site covers: the system's `main` and `community`.
///
/// The UFLinux applications repository is deliberately absent. Its packages are
/// the desktop's own software, and a store that lists its own installer as an
/// application to install is a loop rather than a catalogue.
pub fn repositories() -> Vec<(String, String)> {
    vec![
        ("main".to_string(), format!("{MIRROR}/{BRANCH}/main")),
        (
            "community".to_string(),
            format!("{MIRROR}/{BRANCH}/community"),
        ),
    ]
}

/// Fetches everything. With a fixture directory the same build runs offline,
/// which is what the tests and anyone without network access need.
pub fn gather(fixture: Option<&Path>) -> Result<Vec<Feed>, String> {
    let mut feeds = Vec::new();
    for (position, (name, url)) in repositories().into_iter().enumerate() {
        let index_url = ufstore_apk::index_url(&url, ARCH);
        let bytes = match fixture {
            Some(directory) => std::fs::read(directory.join(format!("{name}.tar.gz")))
                .map_err(|error| format!("{}: {error}", directory.display()))?,
            None => fetch(&index_url)?,
        };
        let index = ApkIndex::from_tar_gz(&bytes)
            .map_err(|error| format!("{name}: index would not parse: {error}"))?;
        feeds.push(Feed {
            source: Source {
                key: format!("apk:{name}"),
                kind: SourceKind::Apk,
                title: match name.as_str() {
                    "main" => "Alpine main".to_string(),
                    _ => "Alpine community".to_string(),
                },
                url: Some(index_url),
                origin: Origin::Alpine,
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
        ))
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
    }
}

/// One GET, with a ceiling on size and time.
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    // 40 MB is generous for an index and small enough that a mirror serving an
    // error page as `application/octet-stream` cannot end the build by swapping.
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "120",
            "--max-filesize",
            "41943040",
            url,
        ])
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

/// The fingerprint of everything fetched, which is what the refresh workflow
/// compares against the deployed copy to decide whether a rebuild would change
/// anything.
///
/// The URLs are inside the hash, so a mirror moving or the branch advancing to
/// the next release counts as a change even when the bytes happen to match.
pub fn fingerprint(feeds: &[Feed]) -> String {
    let mut digest = sha2::Sha256::new();
    for feed in feeds {
        digest.update(feed.source.url.as_deref().unwrap_or("").as_bytes());
        digest.update([0]);
        digest.update(&feed.bytes);
    }
    let bytes = digest.finalize();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
