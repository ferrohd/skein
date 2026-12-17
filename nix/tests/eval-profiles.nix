# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.02): profile data matches the tables of 05 §3 (etsi) and 05 §6 (L5 reference),
# restated here independently of profiles.nix.
{ pkgs, nixosConfiguration }:
let
  inherit (nixosConfiguration.config) skein;
  data = pkgs.writeText "profiles.json" (
    builtins.toJSON {
      selected = skein.profile.data;
      etsi = skein.profiles.etsi;
      batmanOption = skein.batman;
      l5 = import ../modules/skein/profiles-l5.nix;
    }
  );
in
pkgs.runCommand "eval-profiles" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  python3 - ${data} <<'PY'
  import json, sys
  d = json.load(open(sys.argv[1]))
  e = d["etsi"]
  assert d["selected"] == e, "selected profile must be etsi"

  # 05 §3.1
  assert (e["regdomain"], e["regdb"], e["crypto"], e["callsignId"], e["hamTrafficWarning"], e["gatewayAllowed"]) \
      == ("IT", "upstream", True, False, False, True)
  # 05 §3.2: mountings
  assert e["mountings"] == {"ground": {"mesh24": True, "mesh5": True}, "uas": {"mesh24": True, "mesh5": False}}
  # 05 §3.2: mesh24 1+5 HE40, 20 dBm EIRP, no DFS
  b24 = e["bands"]["mesh24"]
  assert (b24["channel"], b24["widthMHz"], b24["maxEirpDbm"], b24["maxConductedDbm"], b24["dfs"], b24["cacS"]) \
      == (1, 40, 20, None, False, 0)
  # 05 §3.2/§3.4: mesh5 pairs, hash selection, 27 dBm EIRP, DFS with 60 s CAC
  b5 = e["bands"]["mesh5"]
  assert b5["allowedPairs"] == [[100, 104], [108, 112], [132, 136]]
  assert (b5["channelSelection"], b5["widthMHz"], b5["maxEirpDbm"], b5["maxConductedDbm"],
          b5["dfs"], b5["cacS"]) == ("hash(meshId)", 40, 27, None, True, 60)
  # Per-band shapes (05 §2.1): mesh24 has a fixed channel, mesh5 a pair list and a selection rule.
  assert "channel" not in b5 and "allowedPairs" not in b24 and "channelSelection" not in b24
  # 05 §2.1: mesh link settings, batman timers, gossip interval
  assert e["mesh"] == {
      "beaconIntTU": 200, "basicRatesMbps": [6, 12, 24], "mcastRateMbps": 24,
      "rssiThresholdDbm": {"mesh24": -80, "mesh5": -82}, "distanceM": {"mesh24": 5000, "mesh5": 3000},
      "maxPeerLinks": 16, "plinkTimeouts": 255, "maxInactivityS": 30,
  }
  assert e["batman"] == {"origIntervalMs": 1000, "elpIntervalMs": {"mesh24": 1000, "mesh5": 1000}}
  assert e["gossipIntervalS"] == 10
  # skein.batman timers default to the profile
  bo = d["batmanOption"]
  assert bo["origIntervalMs"] == 1000 and bo["elpIntervalMs"] == {"mesh24": 1000, "mesh5": 1000}

  # 05 §6.1 fcc
  f = d["l5"]["fcc"]
  assert (f["regdomain"], f["regdb"], f["crypto"], f["gatewayAllowed"]) == ("US", "upstream", True, True)
  assert f["mountings"]["uas"] == {"mesh24": True, "mesh5": True}
  for band in ("mesh24", "mesh5"):
      fb = f["bands"][band]
      assert (fb["maxConductedDbm"], fb["maxEirpDbm"], fb["dfs"], fb["widthMHz"]) == (30, 36, False, 40), band
  assert f["bands"]["mesh24"]["channel"] == 1 and f["bands"]["mesh5"]["allowedPairs"] == [[149, 153]]
  # 05 §6.2 ham-us
  h = d["l5"]["ham-us"]
  assert (h["regdb"], h["crypto"], h["callsignId"], h["hamTrafficWarning"], h["gatewayAllowed"]) \
      == ("skein-ham", False, True, True, True)
  assert h["bands"]["mesh24"] == f["bands"]["mesh24"], "ham-us mesh24 is as fcc"
  hb5 = h["bands"]["mesh5"]
  assert (hb5["allowedPairs"], hb5["maxEirpDbm"], hb5["maxConductedDbm"], hb5["dfs"]) == ([[173, 177]], None, None, True)
  print("profiles OK")
  PY
  touch $out
''
