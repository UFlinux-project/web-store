//! Package availability from APK indexes and Flatpak catalogues.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ufstore_apk::ApkIndex;
use ufstore_catalog::Offering;

use crate::{appstream, hubs, sources};

const EXTRA: [&str; 3] = ["aarch64", "ppc64le", "riscv64"];

#[derive(Default)]
pub struct Availability(BTreeMap<(String, &'static str), BTreeSet<String>>);

impl Availability {
    pub fn gather(feeds: &[sources::Feed], hubs: &[hubs::Feed], fixture: Option<&Path>) -> Self {
        let mut inventory = Self::default();
        for feed in feeds {
            for arch in EXTRA {
                let Some(url) = &feed.source.url else {
                    continue;
                };
                let bytes = match fixture {
                    Some(dir) => {
                        let repo = feed.source.key.trim_start_matches("apk:");
                        std::fs::read(dir.join(format!("{repo}-{arch}.tar.gz")))
                            .map_err(|error| error.to_string())
                    }
                    None => {
                        sources::fetch(&url.replace("/x86_64/", &format!("/{arch}/")), 40_000_000)
                    }
                };
                match bytes.and_then(|bytes| {
                    ApkIndex::from_tar_gz(&bytes).map_err(|error| error.to_string())
                }) {
                    Ok(index) => {
                        inventory.0.insert(
                            (feed.source.key.clone(), arch),
                            index
                                .records()
                                .iter()
                                .map(|record| record.name.clone())
                                .collect(),
                        );
                    }
                    Err(error) if fixture.is_none() && !error.contains("404") => {
                        eprintln!("{} {arch}: {error}", feed.source.key)
                    }
                    Err(_) => {}
                }
            }
        }
        for feed in hubs {
            if feed.ids.is_empty() {
                continue;
            }
            let hub = &feed.hub;
            if hub.key == "flatpak:flathub" {
                for arch in EXTRA {
                    let bytes = match fixture {
                        Some(dir) => std::fs::read(
                            dir.join(format!("flatpak-flathub-{arch}-catalogue.xml.gz")),
                        )
                        .map_err(|error| error.to_string()),
                        None => sources::fetch(
                            &format!(
                                "https://dl.flathub.org/repo/appstream/{arch}/appstream.xml.gz"
                            ),
                            hub.max_catalogue,
                        ),
                    };
                    let xml = bytes
                        .and_then(|bytes| hubs::gunzip(&bytes))
                        .and_then(|bytes| {
                            String::from_utf8(bytes).map_err(|error| error.to_string())
                        });
                    match xml {
                        Ok(xml) => {
                            inventory.0.insert(
                                (hub.key.into(), arch),
                                appstream::applications(&xml)
                                    .into_iter()
                                    .map(|app| app.id)
                                    .collect(),
                            );
                        }
                        Err(error) if fixture.is_none() && !error.contains("404") => {
                            eprintln!("{} {arch}: {error}", hub.key)
                        }
                        Err(_) => {}
                    }
                }
            } else {
                let summary = match fixture {
                    Some(dir) => std::fs::read(dir.join("flatpak-flatpark-summary.bin"))
                        .map_err(|error| error.to_string()),
                    None => sources::fetch(hub.summary_url, hub.max_summary),
                };
                match summary {
                    Ok(summary) => {
                        for arch in EXTRA {
                            inventory.0.insert(
                                (hub.key.into(), arch),
                                hubs::refs_for_arch(&summary, arch).into_iter().collect(),
                            );
                        }
                    }
                    Err(error) if fixture.is_none() => {
                        eprintln!("{} architectures: {error}", hub.key)
                    }
                    Err(_) => {}
                }
            }
        }
        inventory
    }

    pub fn for_offering(&self, offering: &Offering) -> Vec<&'static str> {
        // The build's primary catalogue is sourced from x86_64 indexes and refs.
        let mut arches = vec!["x86_64"];
        let package = offering
            .package
            .split('/')
            .next()
            .unwrap_or(&offering.package);
        arches.extend(EXTRA.into_iter().filter(|arch| {
            self.0
                .get(&(offering.source_key.clone(), arch))
                .is_some_and(|packages| packages.contains(package))
        }));
        arches
    }

    pub fn fingerprint(&self) -> Vec<u8> {
        self.0
            .iter()
            .flat_map(|((key, arch), packages)| {
                std::iter::once(format!("{key}/{arch}")).chain(packages.iter().cloned())
            })
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes()
    }
}
