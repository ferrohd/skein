// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a whole run: a node's files and radios in a temporary directory.

use skein_common::testing::assert_text_forms;
use skein_config::fixtures::DEFAULTS_TOML;
use skein_profiles::fixtures::PROFILES_JSON;
use tempfile::TempDir;

use super::*;

const GROUND: &str = "[node]\nid = 7\nmounting = \"ground\"\n[mesh]\nname = \"alpha\"\n";
const UAS: &str = "[node]\nid = 7\nmounting = \"uas\"\n[mesh]\nname = \"alpha\"\n";

/// A node: its files, its radios (node 7's, and node 9's that it must not take, named as on
/// hardware, so only their addresses tell them apart) and an output directory.
struct Node {
    dir: TempDir,
    paths: Paths,
}

impl Node {
    fn new(node_toml: &str) -> Self {
        let dir = tempfile::tempdir().expect("temporary directory");
        let file = |name: &str, text: &str| {
            let path = dir.path().join(name);
            fs::write(&path, text).expect("test file");
            path
        };
        let paths = Paths {
            defaults: file("defaults.toml", DEFAULTS_TOML),
            node: file("node.toml", node_toml),
            passphrase: file("mesh-passphrase", "correct horse battery\n"),
            profiles: file("profiles.json", PROFILES_JSON),
        };
        for (name, address) in [
            ("phy0", "02:73:00:09:00:24"),
            ("phy1", "02:73:00:07:00:05"),
            ("phy2", "02:73:00:07:00:24"),
        ] {
            let radio = dir.path().join("ieee80211").join(name);
            fs::create_dir_all(&radio).expect("radio");
            fs::write(radio.join("macaddress"), format!("{address}\n")).expect("address");
        }
        fs::create_dir(dir.path().join("out")).expect("output directory");
        Self { dir, paths }
    }

    fn run(&self) -> Result<String, Error> {
        run(
            &self.paths,
            &self.dir.path().join("ieee80211"),
            &self.out(""),
        )
    }

    fn out(&self, name: &str) -> PathBuf {
        self.dir.path().join("out").join(name)
    }

    fn written(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.out(""))
            .expect("output directory")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn a_ground_node_runs_both_bands_on_its_own_radios() {
    let node = Node::new(GROUND);
    let report = node.run().expect("written");
    assert_eq!(
        report,
        "mesh24: runs on phy2 at 2412 MHz\nmesh5: runs on phy1 at 5500 MHz\n"
    );
    assert_eq!(
        node.written(),
        [
            "static-mesh.env",
            "wpa_supplicant-mesh24.conf",
            "wpa_supplicant-mesh5.conf"
        ]
    );
    for config in ["wpa_supplicant-mesh24.conf", "wpa_supplicant-mesh5.conf"] {
        assert_eq!(
            mode(&node.out(config)),
            0o600,
            "{config} holds the passphrase"
        );
    }
    assert_eq!(mode(&node.out("static-mesh.env")), 0o644);
    let env = fs::read_to_string(node.out("static-mesh.env")).expect("env");
    assert!(
        env.starts_with("BANDS=\"mesh24 mesh5\"\nPHY_mesh24=phy2\nMAC_mesh24=02:73:00:07:00:24\nPHY_mesh5=phy1\n"),
        "{env}"
    );
}

#[test]
fn a_band_that_stops_running_loses_its_configuration() {
    let node = Node::new(GROUND);
    node.run().expect("both bands");
    fs::write(&node.paths.node, UAS).expect("now uas");
    let report = node.run().expect("mesh24 only");
    assert_eq!(
        report,
        "mesh24: runs on phy2 at 2412 MHz\nmesh5: down (mounting-forbids-band)\n"
    );
    assert_eq!(
        node.written(),
        ["static-mesh.env", "wpa_supplicant-mesh24.conf"]
    );
}

#[test]
fn a_node_that_is_not_provisioned_sets_up_nothing() {
    let node = Node::new("[node]\nid = 7\nmounting = \"ground\"\n");
    // No radio is needed when no band runs.
    fs::remove_dir_all(node.dir.path().join("ieee80211")).expect("radios");
    let report = node.run().expect("written");
    assert_eq!(
        report,
        "mesh24: down (not-provisioned)\nmesh5: down (not-provisioned)\n"
    );
    assert_eq!(node.written(), ["static-mesh.env"]);
    assert_eq!(
        fs::read_to_string(node.out("static-mesh.env")).expect("env"),
        "BANDS=\"\"\n"
    );
}

#[test]
fn a_running_band_without_its_radio_is_an_error() {
    let node = Node::new(GROUND);
    fs::remove_dir_all(node.dir.path().join("ieee80211/phy1")).expect("radio");
    let error = node.run().expect_err("no mesh5 radio");
    assert_eq!(
        error.to_string(),
        "no radio has the address of mesh5, 02:73:00:07:00:05"
    );
    assert_eq!(error.kind(), ErrorKind::NoRadio);
    assert_eq!(node.written(), Vec::<String>::new(), "nothing written");
}

#[test]
fn plink_timeouts_wpa_supplicant_cannot_read_write_nothing() {
    let node = Node::new(GROUND);
    let profiles =
        PROFILES_JSON.replacen("\"plinkTimeouts\": 255", "\"plinkTimeouts\": 2147483648", 1);
    assert_ne!(profiles, PROFILES_JSON, "the fixture sets plinkTimeouts");
    fs::write(&node.paths.profiles, profiles).expect("profiles");
    let error = node.run().expect_err("more than a C int");
    assert_eq!(error.kind(), ErrorKind::PlinkTimeout);
    let printed = ErrorChain(&error).to_string();
    let message = "peer-link timeouts of 2147483648 ms are more than wpa_supplicant reads";
    assert!(printed.starts_with(message), "{printed}");
    assert_eq!(printed.matches(message).count(), 1, "{printed}");
    assert_eq!(node.written(), Vec::<String>::new(), "nothing written");
}

#[test]
fn a_missing_radio_names_the_radios_left_out() {
    let node = Node::new(GROUND);
    fs::write(node.dir.path().join("ieee80211/phy1/macaddress"), "zz\n").expect("address");
    let error = node.run().expect_err("no mesh5 radio");
    assert_eq!(
        error.to_string(),
        "no radio has the address of mesh5, 02:73:00:07:00:05; left out: phy1's address: \
         not a MAC address (xx:xx:xx:xx:xx:xx): \"zz\""
    );
}

#[test]
fn files_are_replaced_whole_and_a_symlink_at_their_path_is_not_followed() {
    let node = Node::new(GROUND);
    let elsewhere = node.dir.path().join("elsewhere");
    fs::write(&elsewhere, "untouched").expect("target");
    std::os::unix::fs::symlink(&elsewhere, node.out("wpa_supplicant-mesh24.conf"))
        .expect("symlink");
    node.run().expect("written");
    assert_eq!(
        fs::read_to_string(&elsewhere).expect("target"),
        "untouched",
        "the passphrase never went through the link"
    );
    let config = node.out("wpa_supplicant-mesh24.conf");
    assert!(
        !fs::symlink_metadata(&config).expect("config").is_symlink(),
        "replaced by a file"
    );
    assert_eq!(mode(&config), 0o600);
    assert_eq!(
        node.written(),
        [
            "static-mesh.env",
            "wpa_supplicant-mesh24.conf",
            "wpa_supplicant-mesh5.conf"
        ],
        "no temporary file is left"
    );
}

#[test]
fn a_node_that_cannot_read_its_configuration_runs_nothing() {
    let node = Node::new("[node]\nno_such_key = 1\n");
    let error = node.run().expect_err("unreadable");
    assert_eq!(
        error.kind(),
        ErrorKind::Config(ConfigErrorKind::Settings(SettingsErrorKind::Node))
    );
    let printed = ErrorChain(&error).to_string();
    assert!(
        printed.starts_with("the node cannot read its configuration: node.toml is not valid: "),
        "{printed}"
    );
    assert_eq!(
        printed.matches("node.toml is not valid").count(),
        1,
        "{printed}"
    );
}

#[test]
fn error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<ErrorKind>(&[
        "defaults-toml-invalid",
        "node-toml-invalid",
        "profiles-json-invalid",
        "config-value-missing",
        "profile-not-shipped",
        "config-io",
        "no-radio",
        "plink-timeout-range",
        "report",
        "io",
    ]);
    assert_eq!(
        "radio".parse::<ErrorKind>().map_err(|e| e.to_string()),
        Err(r#"unknown static-mesh error "radio""#.to_owned())
    );
}

/// Position of each kind in `VARIANTS`; the exhaustive match stops compiling when a kind of any of
/// the three enums is added.
fn error_kind_index(kind: ErrorKind) -> usize {
    match kind {
        ErrorKind::Config(ConfigErrorKind::Settings(SettingsErrorKind::Defaults)) => 0,
        ErrorKind::Config(ConfigErrorKind::Settings(SettingsErrorKind::Node)) => 1,
        ErrorKind::Config(ConfigErrorKind::Profiles) => 2,
        ErrorKind::Config(ConfigErrorKind::Settings(SettingsErrorKind::Missing)) => 3,
        ErrorKind::Config(ConfigErrorKind::ProfileNotShipped) => 4,
        ErrorKind::Config(ConfigErrorKind::Settings(SettingsErrorKind::Io)) => 5,
        ErrorKind::NoRadio => 6,
        ErrorKind::PlinkTimeout => 7,
        ErrorKind::Report => 8,
        ErrorKind::Io => 9,
    }
}

/// The hand-written list holds every kind once, the configuration's nested ones included, as
/// `ConfigErrorKind`'s.
#[test]
fn every_error_kind_is_listed_once_in_variants_order() {
    for (i, &kind) in ErrorKind::VARIANTS.iter().enumerate() {
        assert_eq!(error_kind_index(kind), i, "{kind:?}");
    }
    assert_eq!(ErrorKind::VARIANTS.len(), 10);
}
