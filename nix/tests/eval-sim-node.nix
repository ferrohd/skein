# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.01): the sim-node configuration builds and /etc/skein/defaults.toml carries the
# 07 §4 defaults in the node.toml schema (07 §9).
{ pkgs, nixosConfiguration }:
let
  inherit (nixosConfiguration) config;
in
pkgs.runCommand "eval-sim-node"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    toplevel = config.system.build.toplevel;
    defaults = config.environment.etc."skein/defaults.toml".source;
  }
  ''
    test "$(readlink -f "$toplevel/etc/skein/defaults.toml")" = "$(readlink -f "$defaults")"
    python3 - <<'PY'
    import os, tomllib
    with open(os.environ["defaults"], "rb") as f:
        d = tomllib.load(f)
    expected = {
        "node": {"profile": "etsi"},
        "radio": {
            "mesh24": {"antenna_gain_dbi": 5.0, "feed_loss_db": 0.0},
            "mesh5": {"antenna_gain_dbi": 5.0, "feed_loss_db": 0.0},
        },
        "cot": {"format": "protobuf"},
        "audio": {"accessory_power": False},
        "video": {"high_mode": "1080p30"},
        "qos": {"video_cap_mbps": 5, "bulk_cap_mbps": 2},
        "gateway": {"uplink_enabled": False, "bandwidth": "10mbit/10mbit", "health_targets": []},
        "eud": {"default_route": False, "nmea": True},
    }
    assert d == expected, f"defaults.toml mismatch:\n{d}\n!=\n{expected}"
    print("defaults.toml OK")
    PY
    touch $out
  ''
