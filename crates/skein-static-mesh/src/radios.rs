// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The node's radios, by permanent address. hwsim radios support every band, so the simulator gives
//! each radio the address of its band (ADR-093), and the node finds a band's radio by it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use skein_common::identity::MacAddress;

/// Where the kernel lists the wiphys of the node's network namespace, each with its permanent
/// address in `macaddress`.
pub(crate) const RADIOS_DIR: &str = "/sys/class/ieee80211";

/// A radio: its wiphy name and permanent address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Radio {
    /// The wiphy name, which `iw phy` takes.
    pub(crate) name: String,
    /// The permanent address.
    pub(crate) address: MacAddress,
}

/// Lists the radios in `dir` ([`RADIOS_DIR`] on a node). A radio whose name the setup script
/// could not take as one word, or whose address does not parse, is left out.
///
/// # Errors
/// The I/O error of reading `dir` or an address.
pub(crate) fn list(dir: &Path) -> Result<Vec<Radio>, (PathBuf, io::Error)> {
    let failed = |path: &Path| {
        let path = path.to_owned();
        move |e| (path, e)
    };
    let mut radios = Vec::new();
    for entry in fs::read_dir(dir).map_err(failed(dir))? {
        let entry = entry.map_err(failed(dir))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            continue;
        }
        let path = entry.path().join("macaddress");
        let text = fs::read_to_string(&path).map_err(failed(&path))?;
        if let Ok(address) = text.trim().parse() {
            radios.push(Radio { name, address });
        }
    }
    radios.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(radios)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn radio(dir: &Path, name: &str, address: &str) {
        fs::create_dir(dir.join(name)).expect("radio directory");
        fs::write(dir.join(name).join("macaddress"), format!("{address}\n")).expect("address");
    }

    #[test]
    fn radios_are_listed_with_their_permanent_address_and_odd_ones_left_out() {
        let dir = tempfile::tempdir().expect("temporary directory");
        radio(dir.path(), "skein-7-mesh5", "02:73:00:07:00:05");
        radio(dir.path(), "skein-7-mesh24", "02:73:00:07:00:24");
        radio(dir.path(), "phy 9", "02:73:00:09:00:24");
        radio(dir.path(), "phy10", "not an address");
        let radios = list(dir.path()).expect("listed");
        let found: Vec<(&str, String)> = radios
            .iter()
            .map(|r| (r.name.as_str(), r.address.to_string()))
            .collect();
        assert_eq!(
            found,
            [
                ("skein-7-mesh24", "02:73:00:07:00:24".to_owned()),
                ("skein-7-mesh5", "02:73:00:07:00:05".to_owned()),
            ]
        );
    }

    #[test]
    fn a_missing_directory_is_an_error_naming_it() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let missing = dir.path().join("ieee80211");
        let (path, error) = list(&missing).expect_err("no directory");
        assert_eq!(path, missing);
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
