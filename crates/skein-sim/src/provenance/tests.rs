// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the provenance, read from fake hosts.

use std::collections::BTreeMap;
use std::future::{self, Future};

use nix::errno::Errno;
use skein_common::testing::assert_text_forms;

use super::*;
use crate::testbed::fakes::Transcript;

/// What a fake host answers: `nixos-version --json`'s output or why it did not run, and each
/// file's text; a file it lacks is not found, as the kernel says it.
#[derive(Debug)]
struct FakeHost {
    nixos_version: Result<&'static str, Errno>,
    files: BTreeMap<HostFile, &'static str>,
    transcript: Transcript<String>,
}

impl FakeHost {
    fn new(nixos_version: Result<&'static str, Errno>, files: &[(HostFile, &'static str)]) -> Self {
        Self {
            nixos_version,
            files: files.iter().copied().collect(),
            transcript: Transcript::default(),
        }
    }
}

impl Host for FakeHost {
    fn nixos_version(&self) -> impl Future<Output = Result<Vec<u8>, HostError>> + Send {
        self.transcript.record("nixos-version --json".to_owned());
        future::ready(
            self.nixos_version
                .map(|stdout| stdout.as_bytes().to_vec())
                .map_err(|errno| HostError::Spawn(errno.into())),
        )
    }

    fn read(&self, file: HostFile) -> impl Future<Output = Result<String, HostError>> + Send {
        self.transcript.record(file.path().display().to_string());
        future::ready(
            self.files
                .get(&file)
                .map(|&text| text.to_owned())
                .ok_or_else(|| HostError::Read {
                    file,
                    source: Errno::ENOENT.into(),
                }),
        )
    }
}

fn known(text: &str) -> Fact {
    Fact::Known(text.to_owned())
}

fn unknown(why: &str) -> Fact {
    Fact::Unknown(why.to_owned())
}

#[tokio::test]
async fn a_system_without_its_revision_nor_batman_adv_records_why_and_the_rest() {
    // Recorded on a NixOS 26.11 workstation on 2026-12-25: its configuration sets no revision, and
    // batman-adv is not loaded.
    let host = FakeHost::new(
        Ok(
            "{\"kernelVersion\":\"6.18.66\",\"nixosVersion\":\"26.11.20261203.dd3cfca\",\
             \"nixpkgsRevision\":\"dd3cfcafd3168dacca0c76edcb40f60247041ade\",\
             \"specialisations\":[]}\n",
        ),
        &[(HostFile::KernelRelease, "6.18.66\n")],
    );
    assert_eq!(
        read(&host).await,
        Provenance::from_fn(|name| match name {
            FactName::Revision => unknown(
                "nixos-version --json gives no configurationRevision: the system's configuration \
                 sets none"
            ),
            FactName::Nixos => known("26.11.20261203.dd3cfca"),
            FactName::Kernel => known("6.18.66"),
            FactName::BatmanAdv => unknown(
                "cannot read /sys/module/batman_adv/version: No such file or directory (os error \
                 2)"
            ),
            FactName::FastRepair => unknown(
                "cannot read /sys/module/batman_adv/parameters/fast_repair: No such file or \
                 directory (os error 2)"
            ),
        })
    );
    assert_eq!(
        host.transcript.calls(),
        [
            "nixos-version --json",
            "/proc/sys/kernel/osrelease",
            "/sys/module/batman_adv/version",
            "/sys/module/batman_adv/parameters/fast_repair",
        ]
    );
}

#[tokio::test]
async fn simhost_records_its_flake_revision_and_batman_advs_fast_repair() {
    let host = FakeHost::new(
        Ok(
            "{\"configurationRevision\":\"0123456789abcdef0123456789abcdef01234567\",\
             \"nixosVersion\":\"26.11.20261203.dd3cfca\"}",
        ),
        &[
            (HostFile::KernelRelease, "6.18.66\n"),
            (HostFile::BatmanAdvVersion, "2025.4\n"),
            (HostFile::FastRepair, "1\n"),
        ],
    );
    let provenance = read(&host).await;
    assert_eq!(
        provenance.facts().collect::<Vec<_>>(),
        [
            (
                FactName::Revision,
                &known("0123456789abcdef0123456789abcdef01234567")
            ),
            (FactName::Nixos, &known("26.11.20261203.dd3cfca")),
            (FactName::Kernel, &known("6.18.66")),
            (FactName::BatmanAdv, &known("2025.4")),
            (FactName::FastRepair, &known("1")),
        ]
    );
    let names: Vec<FactName> = provenance.facts().map(|(name, _)| name).collect();
    assert_eq!(names, FactName::VARIANTS, "in their names' order");
}

#[tokio::test]
async fn a_nixos_version_that_does_not_run_or_writes_no_version_leaves_both_its_facts_unknown() {
    let missing = FakeHost::new(Err(Errno::ENOENT), &[]);
    let provenance = read(&missing).await;
    let why = "cannot run /run/current-system/sw/bin/nixos-version --json: No such file or \
               directory (os error 2)";
    assert_eq!(
        (
            &provenance[FactName::Revision],
            &provenance[FactName::Nixos]
        ),
        (&unknown(why), &unknown(why))
    );
    let garbled = FakeHost::new(Ok("26.11.20261203.dd3cfca (Xantusia)\n"), &[]);
    let provenance = read(&garbled).await;
    assert!(
        matches!(&provenance[FactName::Nixos], Fact::Unknown(why)
            if why.starts_with("nixos-version --json wrote no version: ")),
        "{provenance:?}"
    );
    assert_eq!(provenance[FactName::Revision], provenance[FactName::Nixos]);
}

#[test]
fn each_fact_is_named_as_run_toml_writes_it() {
    assert_text_forms::<FactName>(&["revision", "nixos", "kernel", "batman_adv", "fast_repair"]);
}

#[test]
fn each_fact_has_its_names_place_among_the_variants() {
    for (place, &name) in FactName::VARIANTS.iter().enumerate() {
        assert_eq!(name.index(), place, "{name}");
    }
}

#[test]
fn a_provenance_is_built_of_each_fact_in_turn_or_not_at_all() {
    let built = Provenance::from_facts(|name| Ok::<_, ()>(known(name.into())));
    let every: Vec<(FactName, Fact)> = FactName::VARIANTS
        .iter()
        .map(|&name| (name, known(name.into())))
        .collect();
    assert_eq!(
        built.map(|p| {
            p.facts()
                .map(|(name, fact)| (name, fact.clone()))
                .collect::<Vec<_>>()
        }),
        Ok(every)
    );
    let every = Provenance::from_fn(|name| known(name.into()));
    for &name in FactName::VARIANTS {
        assert_eq!(every[name], known(name.into()), "{name}");
    }
    let mut asked = Vec::new();
    let refused = Provenance::from_facts(|name| {
        asked.push(name);
        if name == FactName::Kernel {
            Err(name)
        } else {
            Ok(known("x"))
        }
    });
    assert_eq!(refused, Err(FactName::Kernel));
    assert_eq!(
        asked,
        [FactName::Revision, FactName::Nixos, FactName::Kernel],
        "none after the refused one"
    );
}
