// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the static mesh writes: each running band's `wpa_supplicant` configuration (04 §4.1), and
//! the values the setup script reads (ADR-100). Every value comes from the band's plan, which the
//! node's own checks built (05 §4), and from the address plan of `skein-common` (ADR-086).

use std::fmt::{self, Write as _};

use skein_common::config::BandPlan;
use skein_common::identity::{MacAddress, MacRole};
use skein_common::regulatory::{Band, Khz, LinkSecurity};
use zeroize::Zeroizing;

use crate::radios::WiphyName;

/// The MTU of `mesh24` and `mesh5`, so `bat0` carries 1500-byte frames (04 §4.3, ADR-053).
pub(crate) const MESH_MTU: u16 = 1560;
/// The control sockets' directory, one socket per interface (04 §4.1).
const CTRL_INTERFACE: &str = "/run/wpa_supplicant";
/// `wpa_supplicant`'s `mesh_basic_rates` are in units of 100 kb/s.
const RATE_UNITS_PER_MBPS: u64 = 10;

/// A band the node runs: its plan, which the node's checks built. `mesh24` is on the profile's
/// channel (05 §2.1); `mesh5` on the operating pair of the mesh's `chan-seq-v1` order, whose
/// primary channel carries the mesh (04 §4.4).
#[derive(Debug, Clone, Copy)]
pub(crate) struct RunningBand<'a>(BandPlan<'a>);

impl<'a> RunningBand<'a> {
    /// The band of `plan`.
    pub(crate) const fn new(plan: BandPlan<'a>) -> Self {
        Self(plan)
    }

    /// The band.
    pub(crate) const fn band(&self) -> Band {
        self.0.band()
    }

    /// Its interface, named after the band (04 §4).
    pub(crate) fn interface(&self) -> &'static str {
        self.band().into()
    }

    /// Its address, which is also its radio's permanent address in the simulator (04 §9,
    /// ADR-093).
    pub(crate) const fn address(&self) -> MacAddress {
        self.0.mac()
    }

    /// The mesh's frequency.
    pub(crate) const fn frequency(&self) -> Khz {
        self.0.frequency()
    }

    /// Its `wpa_supplicant` configuration.
    pub(crate) const fn wpa_config(&self) -> WpaConfig<'_> {
        WpaConfig(self)
    }
}

/// A band's `wpa_supplicant` configuration: the settings of 04 §4.1 with the profile's values.
/// The mesh ID and the passphrase are written in hex, so no byte of them needs quoting (ADR-100).
#[derive(Debug, Clone, Copy)]
pub(crate) struct WpaConfig<'a>(&'a RunningBand<'a>);

impl WpaConfig<'_> {
    /// Its text, which holds the passphrase: wiped when dropped, and written into a buffer sized
    /// for it first, so it never grows, which would leave a copy behind (ADR-115).
    ///
    /// # Errors
    /// None in practice: both writers take every byte.
    pub(crate) fn render(self) -> Result<Zeroizing<String>, fmt::Error> {
        let mut length = Length(0);
        write!(length, "{self}")?;
        let mut text = Zeroizing::new(String::with_capacity(length.0));
        write!(text, "{self}")?;
        Ok(text)
    }
}

/// Counts the bytes written to it, and keeps none.
struct Length(usize);

impl fmt::Write for Length {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.0 = self.0.saturating_add(s.len());
        Ok(())
    }
}

impl fmt::Display for WpaConfig<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let plan = &self.0.0;
        let (band, frequency, mesh, link) =
            (plan.band(), plan.frequency(), plan.mesh(), plan.link());
        let settings = link.settings();
        let plink_timeouts = settings.plink_timeouts();
        writeln!(f, "ctrl_interface={CTRL_INTERFACE}")?;
        writeln!(f, "country={}", link.regdomain().as_str())?;
        writeln!(f, "user_mpm=1")?;
        writeln!(f, "max_peer_links={}", settings.max_peer_links())?;
        writeln!(
            f,
            "mesh_max_inactivity={}",
            settings.max_inactivity().as_secs()
        )?;
        writeln!(f, "network={{")?;
        writeln!(f, "    ssid={}", Hex(mesh.id().as_bytes()))?;
        writeln!(f, "    mode=5")?;
        writeln!(f, "    frequency={frequency}")?;
        writeln!(f, "    fixed_freq=1")?;
        writeln!(f, "    ht40=1")?;
        writeln!(f, "    he=1")?;
        writeln!(f, "    max_oper_chwidth=0")?;
        match band {
            // Patch 301: HE40 kept, no 20/40 coexistence fallback (V-NET-14).
            Band::Mesh24 => writeln!(f, "    noscan=1")?,
            Band::Mesh5 => {}
        }
        writeln!(f, "    beacon_int={}", settings.beacon_interval().count())?;
        write!(f, "    mesh_basic_rates=")?;
        for (i, rate) in settings.basic_rates_mbps().iter().enumerate() {
            let separator = if i == 0 { "" } else { " " };
            let units = rate.get().saturating_mul(RATE_UNITS_PER_MBPS);
            write!(f, "{separator}{units}")?;
        }
        writeln!(f)?;
        writeln!(f, "    mcast_rate={}", settings.mcast_rate_mbps())?;
        writeln!(f, "    mesh_fwding=0")?;
        writeln!(
            f,
            "    mesh_rssi_threshold={}",
            settings.rssi_threshold(band).dbm()
        )?;
        writeln!(f, "    dot11MeshRetryTimeout={plink_timeouts}")?;
        writeln!(f, "    dot11MeshConfirmTimeout={plink_timeouts}")?;
        writeln!(f, "    dot11MeshHoldingTimeout={plink_timeouts}")?;
        match link.security() {
            LinkSecurity::Sae => {
                writeln!(f, "    key_mgmt=SAE")?;
                writeln!(
                    f,
                    "    sae_password={}",
                    Hex(mesh.passphrase().expose_secret().as_bytes())
                )?;
                writeln!(f, "    pairwise=CCMP")?;
                writeln!(f, "    group=CCMP")?;
                writeln!(f, "    ieee80211w=2")?;
            }
            LinkSecurity::Open => writeln!(f, "    key_mgmt=NONE")?,
        }
        writeln!(f, "}}")
    }
}

/// Bytes as lowercase hex, as `wpa_supplicant` reads an unquoted string value.
struct Hex<'a>(&'a [u8]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// The values the setup script reads (`static-mesh.env`), as shell assignments that systemd's
/// `EnvironmentFile=` reads too: the running bands, each with its radio and address; then, if any
/// band runs, the mesh MTU and the bridge's address and MAC (04 §9).
#[derive(Debug, Clone, Copy)]
pub(crate) struct SetupEnv<'a> {
    /// The running bands, `mesh24` first, each with its radio's wiphy name.
    pub(crate) bands: &'a [(RunningBand<'a>, WiphyName)],
}

impl fmt::Display for SetupEnv<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut names = String::new();
        for (i, (band, _)) in self.bands.iter().enumerate() {
            let separator = if i == 0 { "" } else { " " };
            write!(names, "{separator}{}", band.interface())?;
        }
        writeln!(f, "BANDS=\"{names}\"")?;
        let Some((first, _)) = self.bands.first() else {
            return Ok(());
        };
        for (band, phy) in self.bands {
            let interface = band.interface();
            writeln!(f, "PHY_{interface}={phy}")?;
            writeln!(f, "MAC_{interface}={}", band.address())?;
        }
        let node = first.0.node_id();
        writeln!(f, "MESH_MTU={MESH_MTU}")?;
        writeln!(f, "BRIDGE_MAC={}", node.mac(MacRole::Bridge))?;
        writeln!(f, "BRIDGE_ADDRESS={}", node.bridge_address())
    }
}

#[cfg(test)]
mod tests;
