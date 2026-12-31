// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the node system's resolution.

use rstest::rstest;

use super::*;

#[rstest]
#[case::a_system_in_the_store(
    "/nix/store/0gp1izk7wc1lfb1ys6dnc5gj443mr8bm-nixos-system-skein-sim-26.11",
    true
)]
#[case::the_other_bytes_of_a_store_path("/nix/store/abc-name+with?odd=bytes_.x", true)]
#[case::a_relative_path("nix/store/abc-relative", false)]
#[case::a_space("/nix/store/abc with space", false)]
#[case::a_new_line("/nix/store/abc\nNETWORK_NAMESPACE_PATH=/", false)]
#[case::quotes("/nix/store/abc\"quoted\"", false)]
#[case::a_dollar_sign("/nix/store/$HOME", false)]
#[case::a_letter_past_ascii("/nix/store/àccent", false)]
fn only_an_absolute_path_of_store_path_bytes_is_a_node_system(
    #[case] path: &str,
    #[case] usable: bool,
) {
    assert_eq!(NodeSystem::new(PathBuf::from(path)).is_ok(), usable);
}

#[test]
fn a_link_resolves_to_its_target_and_a_missing_one_says_what_to_set() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let target = dir.path().join("nixos-system");
    std::fs::create_dir(&target).expect("target");
    let link = dir.path().join("node-system");
    std::os::unix::fs::symlink(&target, &link).expect("link");
    let system = NodeSystem::resolve(&link).expect("resolves");
    assert_eq!(
        system.path(),
        target.canonicalize().expect("canonical target")
    );
    assert_eq!(system.config_dir(), system.path().join("etc/skein"));

    let missing = NodeSystem::resolve(&dir.path().join("none")).expect_err("no link");
    assert_eq!(missing.kind(), "node-system-missing");
    assert!(
        missing
            .to_string()
            .ends_with("is skein.simhost.nodeSystem set?"),
        "{missing}"
    );
}
