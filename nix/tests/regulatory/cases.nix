# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Build-time regulatory check cases (05 §4, ADR-072; tests T8/T28). Profile data is checked only here,
# at build time (ADR-076).
#
# Fields:
#   name          unique case name
#   profile       name the data is checked as (default "etsi"); other names exercise the checks that
#                 apply to every profile and can only be tested on the pure functions and the profile
#                 type (v1 ships etsi only)
#   set           deep-merged into the shipped etsi profile data (lists are replaced)
#   radio         deep-merged into the per-band node settings (skein.settings.radio.<band>, node.toml names)
#   expect        IDs of the checks that must fail, sorted as strings ([ ] = valid)
#   typeRejected  the profile type (and for etsi the NixOS option types) already rejects the value,
#                 before any check runs (with expect = [ ]: a structural value no check covers)
[
  # Valid
  {
    name = "etsi-as-shipped";
    expect = [ ];
  }
  {
    name = "feed-loss-above-3-db-is-clamped-not-rejected";
    radio.mesh24.feed_loss_db = 4.5;
    expect = [ ];
  }
  {
    name = "antenna-gain-zero";
    radio.mesh5.antenna_gain_dbi = 0.0;
    expect = [ ];
  }
  {
    name = "mesh24-channel-9-is-highest-inside-band";
    set.bands.mesh24.channel = 9;
    expect = [ ];
  }
  {
    name = "pair-132-136-only-shares-edge-with-weather-radar";
    set.bands.mesh5.allowedPairs = [
      [
        132
        136
      ]
    ];
    expect = [ ];
  }

  # A2: etsi mesh5 pairs inside 5470–5725 MHz, DFS, CAC, EIRP (the structure of allowedPairs, the
  # width and the selection rule are the profile type's, see "Structure" below)
  {
    name = "a2-pair-140-144-exceeds-5725";
    set.bands.mesh5.allowedPairs = [
      [
        140
        144
      ]
    ];
    expect = [
      "A2"
      "A8"
    ];
  }
  {
    name = "a2-pair-52-56-below-band";
    set.bands.mesh5.allowedPairs = [
      [
        52
        56
      ]
    ];
    expect = [
      "A2"
      "A8"
    ];
  }
  {
    name = "a2-dfs-off";
    set.bands.mesh5.dfs = false;
    expect = [
      "A2"
      "A7"
    ];
  }
  {
    name = "a2-cac-59-s";
    set.bands.mesh5.cacS = 59;
    expect = [ "A2" ];
  }
  {
    name = "a2-eirp-28-dbm";
    set.bands.mesh5.maxEirpDbm = 28;
    expect = [ "A2" ];
  }
  {
    name = "a2-eirp-unset";
    set.bands.mesh5.maxEirpDbm = null;
    expect = [ "A2" ];
  }

  # A3: weather-radar pairs
  {
    name = "a3-pair-116-120";
    set.bands.mesh5.allowedPairs = [
      [
        100
        104
      ]
      [
        116
        120
      ]
    ];
    expect = [ "A3" ];
  }
  {
    name = "a3-pair-124-128";
    set.bands.mesh5.allowedPairs = [
      [
        124
        128
      ]
    ];
    expect = [ "A3" ];
  }

  # A4: UAS ban in the etsi data
  {
    name = "a4-uas-enables-mesh5";
    set.mountings.uas.mesh5 = true;
    expect = [ "A4" ];
  }

  # A5: mesh24 EIRP and HE40 pair inside 2400–2483.5 MHz
  {
    name = "a5-eirp-21-dbm";
    set.bands.mesh24.maxEirpDbm = 21;
    expect = [ "A5" ];
  }
  {
    name = "a5-eirp-unset";
    set.bands.mesh24.maxEirpDbm = null;
    expect = [ "A5" ];
  }
  {
    name = "a5-channel-10-pair-leaves-band";
    set.bands.mesh24.channel = 10;
    expect = [ "A5" ];
  }
  {
    name = "a5-channel-13-pair-leaves-band";
    set.bands.mesh24.channel = 13;
    expect = [ "A5" ];
  }
  {
    name = "a5-channel-14";
    set.bands.mesh24.channel = 14;
    expect = [ "A5" ];
    typeRejected = true;
  }

  # A6: node defaults (feed loss above 3 dB is valid, see above)
  {
    name = "a6-negative-antenna-gain";
    radio.mesh24.antenna_gain_dbi = -1.0;
    expect = [ "A6" ];
  }
  {
    name = "a6-negative-feed-loss";
    radio.mesh5.feed_loss_db = -0.5;
    expect = [ "A6" ];
  }

  # A16: the TX power formula's EIRP term with the defaults is at least 0 dBm (ADR-080), in exact
  # hundredths of a dB on both sides (the Rust validator replays these cases)
  {
    name = "a16-mesh24-gain-equal-to-the-eirp-limit-gives-0-dbm";
    radio.mesh24.antenna_gain_dbi = 20.0;
    expect = [ ];
  }
  {
    # Floating point gives 20 − 20.1 + 0.1 = −1.4e-15 and would fail this case.
    name = "a16-decimals-are-exact-20-minus-20.1-plus-0.1-is-0";
    radio.mesh24 = {
      antenna_gain_dbi = 20.1;
      feed_loss_db = 0.1;
    };
    expect = [ ];
  }
  {
    name = "a16-mesh5-27.5-dbi-with-0.5-db-loss-gives-0-dbm";
    radio.mesh5 = {
      antenna_gain_dbi = 27.5;
      feed_loss_db = 0.5;
    };
    expect = [ ];
  }
  {
    name = "a16-mesh24-gain-just-above-the-eirp-limit";
    radio.mesh24.antenna_gain_dbi = 20.01;
    expect = [ "A16" ];
  }
  {
    # Finer than 0.01 dB: the gain rounds up to 20.01 dBi, towards less TX power.
    name = "a16-a-finer-gain-rounds-up";
    radio.mesh24.antenna_gain_dbi = 20.001;
    expect = [ "A16" ];
  }
  {
    name = "a16-feed-loss-above-3-db-counts-as-3";
    radio.mesh5 = {
      antenna_gain_dbi = 30.01;
      feed_loss_db = 5.0;
    };
    expect = [ "A16" ];
  }
  {
    name = "a16-negative-conducted-cap";
    set.bands.mesh24.maxConductedDbm = -1;
    expect = [ "A16" ];
  }

  # A7 (and A10): DFS data for the regdomain
  {
    name = "a7-a10-regdomain-without-dfs-data";
    set.regdomain = "DE";
    expect = [
      "A10"
      "A7"
    ];
  }
  {
    name = "a7-a10-lowercase-regdomain";
    set.regdomain = "it";
    expect = [
      "A10"
      "A7"
    ];
    typeRejected = true;
  }

  # A8: 6 GHz for every profile; 5150–5350 / 5725–5875 MHz for etsi
  {
    # 181 is off the raster (no raster pair reaches 6 GHz), so the type rejects the pair as well.
    name = "a8-pair-reaching-6-ghz";
    set.bands.mesh5.allowedPairs = [
      [
        181
        185
      ]
    ];
    expect = [
      "A2"
      "A8"
    ];
    typeRejected = true;
  }
  {
    name = "a8-generic-profile-may-use-5725-5875";
    profile = "lab";
    set.bands.mesh5.allowedPairs = [
      [
        173
        177
      ]
    ];
    expect = [ ];
  }
  {
    name = "a8-generic-profile-never-6-ghz";
    profile = "lab";
    set.bands.mesh5.allowedPairs = [
      [
        181
        185
      ]
    ];
    expect = [ "A8" ];
    typeRejected = true;
  }

  # A18: a coverage-class distance within class 255 (ADR-210; owner decision of 2026-12-31)
  {
    name = "a18-distance-at-coverage-class-255";
    set.mesh.distanceM.mesh24 = 114750;
    expect = [ ];
  }
  {
    name = "a18-distance-past-coverage-class-255";
    set.mesh.distanceM.mesh5 = 114751;
    expect = [ "A18" ];
  }
  {
    name = "a18-generic-profile-distance-past-coverage-class-255";
    profile = "lab";
    set.mesh.distanceM.mesh24 = 114751;
    expect = [ "A18" ];
  }

  # A9, A13, A15
  {
    name = "a9-crypto-off";
    set.crypto = false;
    expect = [ "A9" ];
  }
  {
    name = "a13-ham-regdb-with-crypto";
    set.regdb = "skein-ham";
    expect = [ "A13" ];
  }
  {
    name = "a9-etsi-cannot-be-a-ham-profile";
    set = {
      regdb = "skein-ham";
      crypto = false;
      callsignId = true;
    };
    expect = [ "A9" ];
  }
  {
    name = "a15-fcc-with-custom-regdb";
    profile = "fcc";
    set = {
      regdb = "skein-ham";
      crypto = false;
      callsignId = true;
    };
    expect = [ "A15" ];
  }
  {
    name = "a15-fcc-with-stock-regdb";
    profile = "fcc";
    expect = [ ];
  }

  # Several failures at once
  {
    name = "multiple-dfs-off-eirp-30-crypto-off";
    set = {
      crypto = false;
      bands.mesh5 = {
        dfs = false;
        maxEirpDbm = 30;
      };
    };
    expect = [
      "A2"
      "A7"
      "A9"
    ];
  }

  # Structure alone: no check fails, the option types refuse the value (as skein-profiles' parser)
  #
  # allowedPairs, for every profile: non-empty, no duplicates, 40 MHz pairs [ n, n + 4 ] on the
  # raster (05 §4 conventions; owner decision on #312, item 2). The fcc pair cases start from its
  # pair 149+153 (05 §6.1). That the list is one definition is checked by the definitions table
  # in default.nix (ADR-123).
  {
    name = "types-empty-pair-list";
    set.bands.mesh5.allowedPairs = [ ];
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-duplicate-pair";
    set.bands.mesh5.allowedPairs = [
      [
        100
        104
      ]
      [
        100
        104
      ]
      [
        108
        112
      ]
    ];
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-channels-not-adjacent";
    set.bands.mesh5.allowedPairs = [
      [
        100
        108
      ]
    ];
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-pair-off-40-mhz-raster";
    set.bands.mesh5.allowedPairs = [
      [
        104
        108
      ]
    ];
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-primary-above-secondary";
    set.bands.mesh5.allowedPairs = [
      [
        104
        100
      ]
    ];
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-fcc-pair-149-153";
    profile = "fcc";
    set.bands.mesh5.allowedPairs = [
      [
        149
        153
      ]
    ];
    expect = [ ];
  }
  {
    name = "types-fcc-empty-pair-list";
    profile = "fcc";
    set.bands.mesh5.allowedPairs = [ ];
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-fcc-duplicate-pair";
    profile = "fcc";
    set.bands.mesh5.allowedPairs = [
      [
        149
        153
      ]
      [
        149
        153
      ]
    ];
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-fcc-pair-off-40-mhz-raster";
    profile = "fcc";
    set.bands.mesh5.allowedPairs = [
      [
        153
        157
      ]
    ];
    expect = [ ];
    typeRejected = true;
  }

  # Both bands' width and mesh5's selection rule, for every profile: A2 and A5 do not check them
  # (05 §4, ADR-123).
  {
    name = "types-mesh24-width-20-mhz";
    set.bands.mesh24.widthMHz = 20;
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-mesh5-width-20-mhz";
    set.bands.mesh5.widthMHz = 20;
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-fixed-channel-selection";
    set.bands.mesh5.channelSelection = "fixed";
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-fcc-mesh24-width-20-mhz";
    profile = "fcc";
    set.bands.mesh24.widthMHz = 20;
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-fcc-mesh5-width-20-mhz";
    profile = "fcc";
    set.bands.mesh5.widthMHz = 20;
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-fcc-fixed-channel-selection";
    profile = "fcc";
    set.bands.mesh5.channelSelection = "fixed";
    expect = [ ];
    typeRejected = true;
  }

  {
    name = "types-basic-rates-empty";
    set.mesh.basicRatesMbps = [ ];
    expect = [ ];
    typeRejected = true;
  }
  {
    name = "types-rssi-threshold-fractional";
    set.mesh.rssiThresholdDbm.mesh5 = -82.5;
    expect = [ ];
    typeRejected = true;
  }
]
