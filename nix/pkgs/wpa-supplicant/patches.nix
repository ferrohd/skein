# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The patches of Skein's wpa_supplicant (ADR-063, ADR-084), applied in this order after nixpkgs'
# own patches. Each is either an upstream commit not yet in a release, or an OpenWrt hostapd patch
# taken at one pinned OpenWrt commit. `status`:
#   verbatim  the file is its source unchanged (checks.wpa-supplicant-patches compares them: byte for
#             byte, or only the diff where `source.generated`);
#   rebased   the source does not apply to 2.12.2; `rebase` says what differs, the code does not.
# `source.hash` is the hash of the source file, so the check notices if the pin changes underneath.
let
  openwrt = {
    commit = "514ed9c98ec03a4ff41d36714aee542d47fc136d"; # main, 2026-12-19
    url =
      name:
      "https://raw.githubusercontent.com/openwrt/openwrt/${openwrt.commit}/package/network/services/hostapd/patches/${name}";
  };
  fromOpenwrt = name: hash: {
    url = openwrt.url name;
    inherit hash;
  };
in
{
  inherit openwrt;
  patches = [
    {
      file = "005-mesh-Enable-HE40-channel-width-in-2.4-GHz-mesh-BSS.patch";
      status = "verbatim";
      source = {
        # hostap master, after 2.12; OpenWrt's 301 builds on it. cgit generates the file on request: its
        # footer names the cgit version and its index lines abbreviate hashes to a length that grows
        # with the repository, so only the diff is compared and hashed.
        url = "https://w1.fi/cgit/hostap/patch/?id=1e07a2ade411136f3f24aee0f43a2805a32b2b3a";
        generated = true;
        hash = "sha256-yGdCwe9hqFUajOekYGj/L2rqY4buaIqdOgo9QL2gQqk=";
      };
      purpose = "40 MHz mesh on 2.4 GHz at all: 2.12.x limits a 2.4 GHz mesh to 20 MHz (mesh24 HE40, 04 §4)";
    }
    {
      file = "010-mesh-Allow-DFS-channels-to-be-selected-if-dfs-is-ena.patch";
      status = "verbatim";
      source = fromOpenwrt "010-mesh-Allow-DFS-channels-to-be-selected-if-dfs-is-ena.patch" "sha256-+8lndu5b5uHsX3kNo8O2AnzCxX7JeqglGG2A7Dn+XaY=";
      purpose = "mesh on DFS channels when a country is set (mesh5, 05 §3.4)";
    }
    {
      file = "011-mesh-use-deterministic-channel-on-channel-switch.patch";
      status = "verbatim";
      source = fromOpenwrt "011-mesh-use-deterministic-channel-on-channel-switch.patch" "sha256-6XjswoDfsk0xWjiA8rqaq3o5BOZiPnYRjaMF6ucsKMY=";
      purpose = "a DFS channel switch picks the same channel on every node (no mesh split)";
    }
    {
      file = "012-nl80211-set-HANDLE_DFS-for-the-channel-switch-of-a-mesh.patch";
      status = "verbatim";
      source = fromOpenwrt "012-nl80211-set-HANDLE_DFS-for-the-channel-switch-of-a-mesh.patch" "sha256-at+W4W6MWYoMUDJ99IYjGOvJ9PIEojpOY7pX4TDIUyE=";
      purpose = "the kernel accepts a mesh channel switch to another DFS channel";
    }
    {
      file = "013-nl80211-return-ENOBUFS-when-the-channel-switch-request-does-not-fit.patch";
      status = "verbatim";
      source = fromOpenwrt "013-nl80211-return-ENOBUFS-when-the-channel-switch-request-does-not-fit.patch" "sha256-Mf19p688sLERH/x0T98UsZvDiLsKYbSHk3wFz8yTt7A=";
      purpose = "a channel-switch request that does not fit fails instead of reporting a switch the driver never got";
    }
    {
      file = "212-Move-definition-of-WLAN_SUPP_RATES_MAX-to-defs.h.patch";
      status = "rebased";
      source = fromOpenwrt "212-Move-definition-of-WLAN_SUPP_RATES_MAX-to-defs.h.patch" "sha256-0Zu9xaZR/QeP+P55eVDmJwSvwE9YBu3qZKf0mN1KIAo=";
      rebase = "the same move with the 2.12.2 context of sta_info.h and defs.h";
      purpose = "WLAN_SUPP_RATES_MAX visible where 460 uses it (driver.h, config_ssid.h)";
    }
    {
      file = "300-noscan.patch";
      status = "rebased";
      source = fromOpenwrt "300-noscan.patch" "sha256-5IAhWvdZlWC4zJVae9GD6yxLVIJNZqB8yc6awEb1XNk=";
      rebase = "hostapd/config_file.c hunk dropped: the wpa_supplicant tarball has no hostapd/";
      purpose = "the noscan/no_ht_coex fields of the AP code that 301 sets for a mesh";
    }
    {
      file = "301-mesh-noscan.patch";
      status = "verbatim";
      source = fromOpenwrt "301-mesh-noscan.patch" "sha256-VpBRdwxI04JaWgbsN2+SMmxeEIbxn/s7qosDMax2RxY=";
      purpose = "noscan=1: HE40 on 2.4 GHz without the 20/40 coexistence fallback (V-NET-14)";
    }
    {
      file = "460-wpa_supplicant-add-new-config-params-to-be-used-with.patch";
      status = "rebased";
      source = fromOpenwrt "460-wpa_supplicant-add-new-config-params-to-be-used-with.patch" "sha256-+8NyeyhWuIhXfvHBCUnFlLfIQYN4gHUEyO8v/YdSEv8=";
      rebase = "the config.c parser functions placed after #endif /* CONFIG_PASN */ (2.12.2 context)";
      # Its wpa_config_write_mcast_rate() never writes a set rate (`!ssid->mcast_rate == 0`); it
      # only matters for update_config, which Skein does not use.
      purpose = "the mcast_rate network field (04 §4: mcast_rate=24)";
    }
    {
      file = "463-add-mcast_rate-to-11s.patch";
      status = "verbatim";
      source = fromOpenwrt "463-add-mcast_rate-to-11s.patch" "sha256-+/zKWrwpAPvoFLWuKNq+M4Ew0RKj+liR31Uk+3vBGJM=";
      purpose = "mcast_rate passed to the kernel at mesh join";
    }
    {
      file = "464-fix-mesh-obss-check.patch";
      status = "verbatim";
      source = fromOpenwrt "464-fix-mesh-obss-check.patch" "sha256-+8YcR4uOaTkG7eZDBtRfHyXzXnCPJ5jJB4k+s+A6lrU=";
      purpose = "with fixed_freq=1 a mesh keeps its primary channel (no OBSS swap), so nodes agree";
    }
  ];
}
