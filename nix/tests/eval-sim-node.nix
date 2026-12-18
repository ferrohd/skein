# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.01): the sim-node configuration builds, /etc/skein/defaults.toml carries the
# 07 §4 defaults in the node.toml schema (07 §9), and SSH uses the dedicated login (ADR-071).
{ pkgs, nixosConfiguration }:
let
  inherit (nixosConfiguration) config;
  admin = config.users.users.${config.skein.ssh.user};
  ssh = builtins.toJSON {
    inherit (config.skein.ssh) user;
    inherit (config.services.openssh.settings)
      PermitRootLogin
      AllowUsers
      PasswordAuthentication
      KbdInteractiveAuthentication
      ;
    inherit (admin) isNormalUser extraGroups;
    rootKeys = config.users.users.root.openssh.authorizedKeys.keys;
    inherit (config.security.sudo) wheelNeedsPassword;
  };
in
pkgs.runCommand "eval-sim-node"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    toplevel = config.system.build.toplevel;
    defaults = config.environment.etc."skein/defaults.toml".source;
    inherit ssh;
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
            "mesh24": {"enabled": True, "antenna_gain_dbi": 5.0, "feed_loss_db": 0.0},
            "mesh5": {"enabled": True, "antenna_gain_dbi": 5.0, "feed_loss_db": 0.0},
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

    # ADR-071: dedicated key-only SSH login, no root login
    import json
    s = json.loads(os.environ["ssh"])
    assert s["user"] == "admin", s
    assert s["PermitRootLogin"] == "no" and s["AllowUsers"] == ["admin"], s
    assert s["PasswordAuthentication"] is False and s["KbdInteractiveAuthentication"] is False, s
    assert s["isNormalUser"] and "wheel" in s["extraGroups"] and s["rootKeys"] == [], s
    assert s["wheelNeedsPassword"] is False, s
    print("ssh OK")
    PY
    touch $out
  ''
