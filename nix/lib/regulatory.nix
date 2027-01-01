# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Build-time regulatory checks (05 §4 as clarified by ADR-072). Pure functions over profile data,
# used by the NixOS module (assertions) and by the tests in nix/tests/regulatory. With the profile
# types (profile-types.nix, the structure), these are the only checks of profile data: the runtime
# trusts the build-checked profiles.json (ADR-076). risk:high.
#
# Every check returns { id, ok, message }; a profile passes when every result is ok.
{ lib }:
let
  inherit (builtins)
    all
    any
    attrNames
    concatMap
    elemAt
    filter
    head
    isInt
    isList
    length
    toJSON
    ;

  range = lo: hi: { inherit lo hi; };

  # Channel centre frequencies in MHz (IEEE 802.11-2020 Annex E): 2.4 GHz channel n (1–13) at
  # 2407 + 5n, 5 GHz channel n at 5000 + 5n.
  freq24 = n: 2407 + 5 * n;
  freq5 = n: 5000 + 5 * n;

  # A 40 MHz pair spans its two 20 MHz channels: lowest centre − 10 to highest centre + 10 MHz.
  span = centres: {
    lo = lib.foldl' lib.min (head centres) centres - 10;
    hi = lib.foldl' lib.max (head centres) centres + 10;
  };
  block24 =
    channel:
    span [
      (freq24 channel)
      (freq24 (channel + 4))
    ];
  block5 = pair: span (map freq5 pair);

  # Overlap with positive width: ranges that only share an edge do not overlap, e.g. 132+136
  # (5650–5690 MHz) does not touch the weather-radar range 5600–5650 MHz.
  overlaps = a: b: a.lo < b.hi && b.lo < a.hi;
  inside = a: r: a.lo >= r.lo && a.hi <= r.hi;

  # The profile types (profile-types.nix) admit only 40 MHz pairs on the raster, for every profile.
  # The eval tests also call these functions on data the types never saw; a pair that is not two
  # integers is skipped there instead of failing to evaluate.
  wellFormedPair = p: isList p && length p == 2 && all isInt p;

  fmtRange = r: "${toJSON r.lo}–${toJSON r.hi} MHz";
  fmtPair =
    p:
    if wellFormedPair p then
      "${toJSON (elemAt p 0)}+${toJSON (elemAt p 1)} (${fmtRange (block5 p)})"
    else
      toJSON p;

  limits = {
    # 05 §3.3, §4 A5: the 2.4 GHz band (EN 300 328).
    band24 = range 2400 2483.5;
    # 05 §3.2, §4 A5: etsi mesh24 maximum EIRP (100 mW).
    etsiMesh24MaxEirpDbm = 20;
    # 05 §3.2–§3.3, §4 A2: etsi mesh5 band, maximum EIRP (500 mW without TPC) and minimum CAC.
    etsiMesh5Band = range 5470 5725;
    etsiMesh5MaxEirpDbm = 27;
    etsiMinCacS = 60;
    # 05 §3.4, §4 A3 (A-REG-3): weather-radar range, never touched.
    weatherRadar = range 5600 5650;
    # 05 §3.1, §3.3, §4 A8: ranges etsi never uses.
    etsiExcluded = [
      (range 5150 5350)
      (range 5725 5875)
    ];
    # 05 §3.1, §3.3, §4 A8: 6 GHz starts at 5925 MHz and is never used by any profile.
    sixGhzStart = 5925;
    # 05 §4 A18, ADR-210: the longest distance whose coverage class, (d + 449) / 450 as
    # `iw phy set distance` computes it (iw 6.17 phy.c:685-687), fits the largest class, 255.
    maxDistanceM = 114750;
  };

  # Frequency ranges with the DFS flag per regdomain, copied from the pinned stock wireless-regdb
  # (2026.09.03 via nixpkgs). checks.regdb-dfs verifies this table against db.txt. A regdomain
  # missing here fails A7 (fail closed).
  dfsRanges = {
    IT = [
      (range 5250 5350)
      (range 5470 5725)
    ];
  };

  result = id: ok: message: { inherit id ok message; };

  # Whole hundredths of a dB, as skein-common counts (ADR-080): a value with at most two decimals
  # as written is exact (the nearest hundredth, divided by 100, gives the same number back); a
  # finer one is rounded towards less TX power: gain up ("up"), limits and losses down ("down").
  # Rust rounds the exact binary value of a finer number, Nix the product × 100; the two differ
  # only below 1e-12 dB.
  hundredths =
    direction: x:
    let
      nearest = builtins.floor (x * 100 + 0.5);
    in
    if nearest / 100.0 == x then
      nearest
    else if direction == "up" then
      builtins.ceil (x * 100)
    else
      builtins.floor (x * 100);

  # 05 §2.3, ADR-060 item 6: the formula counts at most 3 dB of feed loss.
  feedLossCapHundredths = 300;

  # The lowest TX power mac80211 sets (ADR-080): ieee80211_set_tx_power refuses negative dBm.
  minSettableHundredths = 0;

  fmtHundredths =
    h:
    let
      magnitude = if h < 0 then -h else h;
    in
    "${lib.optionalString (h < 0) "-"}${toString (magnitude / 100)}.${
      lib.fixedWidthString 2 "0" (toString (lib.mod magnitude 100))
    }";

  checkProfile =
    name: p:
    let
      isEtsi = name == "etsi";
      b24 = p.bands.mesh24;
      b5 = p.bands.mesh5;
      pairs = b5.allowedPairs;
      goodPairs = filter wellFormedPair pairs;
      blocks = {
        mesh24 = [ (block24 b24.channel) ];
        mesh5 = map block5 goodPairs;
      };
      at = what: "profile ${name}, ${what}";
      dfsData = dfsRanges.${p.regdomain} or null;
      dfsOffBands = filter (band: !p.bands.${band}.dfs) [
        "mesh24"
        "mesh5"
      ];

      # The structure is the profile type's, for every profile (profile-types.nix): allowedPairs
      # (non-empty, no duplicates, 40 MHz pairs on the raster, one definition), both bands' width
      # and mesh5's selection rule (05 §4, ADR-123). A2 is the etsi policy.
      a2 = [
        (result "A2" (b5.dfs == true) "${at "mesh5"}: dfs must be true")
        (result "A2" (
          b5.cacS >= limits.etsiMinCacS
        ) "${at "mesh5"}: CAC ${toJSON b5.cacS} s is shorter than ${toJSON limits.etsiMinCacS} s")
        (result "A2" (b5.maxEirpDbm != null && b5.maxEirpDbm <= limits.etsiMesh5MaxEirpDbm)
          "${at "mesh5"}: maxEirpDbm ${toJSON b5.maxEirpDbm} must be set and at most ${toJSON limits.etsiMesh5MaxEirpDbm} dBm"
        )
      ]
      ++ map (
        pr:
        result "A2" (inside (block5 pr) limits.etsiMesh5Band)
          "${at "mesh5"}: pair ${fmtPair pr} must lie inside ${fmtRange limits.etsiMesh5Band}"
      ) goodPairs;

      a3 = map (
        pr:
        result "A3" (!overlaps (block5 pr) limits.weatherRadar)
          "${at "mesh5"}: pair ${fmtPair pr} touches the weather-radar range ${fmtRange limits.weatherRadar} (A-REG-3)"
      ) goodPairs;

      a4 = [
        (result "A4" (
          p.mountings.uas.mesh5 == false
        ) "${at "mountings"}: uas must not enable mesh5 (use for UAS is not permitted in 5470–5725 MHz)")
      ];

      a5 = [
        (result "A5" (inside (block24 b24.channel) limits.band24)
          "${at "mesh24"}: HE40 pair ${toJSON b24.channel}+${toJSON (b24.channel + 4)} (${fmtRange (block24 b24.channel)}) must be inside 2400–2483.5 MHz"
        )
      ]
      ++ lib.optional isEtsi (
        result "A5" (b24.maxEirpDbm != null && b24.maxEirpDbm <= limits.etsiMesh24MaxEirpDbm)
          "${at "mesh24"}: maxEirpDbm ${toJSON b24.maxEirpDbm} must be set and at most ${toJSON limits.etsiMesh24MaxEirpDbm} dBm"
      );

      a7 =
        if dfsOffBands == [ ] then
          [ ]
        else if dfsData == null then
          [
            (result "A7" false
              "profile ${name}: no DFS ranges known for regdomain ${p.regdomain}; add them to dfsRanges in nix/lib/regulatory.nix (verified against wireless-regdb)"
            )
          ]
        else
          concatMap (
            band:
            map (
              blk:
              result "A7" (
                !any (overlaps blk) dfsData
              ) "${at band}: dfs = false but ${fmtRange blk} overlaps a DFS range of ${p.regdomain}"
            ) blocks.${band}
          ) dfsOffBands;

      a8 = concatMap (
        band:
        concatMap (
          blk:
          [
            (result "A8" (
              blk.hi <= limits.sixGhzStart
            ) "${at band}: ${fmtRange blk} reaches into 6 GHz (from ${toJSON limits.sixGhzStart} MHz)")
          ]
          ++ lib.optional isEtsi (
            result "A8" (
              !any (overlaps blk) limits.etsiExcluded
            ) "${at band}: ${fmtRange blk} overlaps 5150–5350 or 5725–5875 MHz, which etsi never uses"
          )
        ) blocks.${band}
      ) (attrNames blocks);

      # A16, profile part: a conducted-power cap below 0 dBm could never be set.
      a16 = map (
        band:
        let
          cap = p.bands.${band}.maxConductedDbm;
        in
        result "A16" (
          cap == null || hundredths "down" cap >= minSettableHundredths
        ) "${at band}: maxConductedDbm ${toJSON cap} is below 0 dBm, the lowest TX power mac80211 sets"
      ) (attrNames blocks);

      etsiOnly = [
        (result "A9" (p.crypto == true) "${at "crypto"}: must be true (SAE + CCMP + PMF always on in v1)")
        (result "A10" (p.regdomain == "IT") "${at "regdomain"}: must be IT in v1 (is ${p.regdomain})")
      ];

      a13 = [
        (result "A13" (
          p.regdb != "skein-ham" || (p.crypto == false && p.callsignId == true)
        ) "profile ${name}: regdb skein-ham requires crypto = false and callsignId = true")
      ];
      a15 = [
        (result "A15" (
          name != "fcc" || p.regdb == "upstream"
        ) "profile ${name}: fcc must use the stock regdb (regdb = \"upstream\")")
      ];
      # A18: a distance no coverage class can express (ADR-210; owner decision of 2026-12-31).
      a18 = map (
        band:
        let
          distance = p.mesh.distanceM.${band};
        in
        result "A18" (distance <= limits.maxDistanceM)
          "${at "mesh.distanceM.${band}"}: ${toString distance} m is beyond coverage class 255 (at most ${toString limits.maxDistanceM} m)"
      ) (attrNames p.mesh.distanceM);
    in
    a5 ++ a7 ++ a8 ++ a13 ++ a15 ++ a16 ++ a18 ++ lib.optionals isEtsi (a2 ++ a3 ++ a4 ++ etsiOnly);

  # A6 and A16 on the per-band node settings set in Nix (skein.settings.radio, the [radio.<band>]
  # sections of /etc/skein/defaults.toml, node.toml's key names, ADR-085). Feed
  # loss above 3 dB is accepted: the TX power formula counts at most 3 dB (ADR-060 item 6). A16
  # (ADR-080): with every shipped profile (node.toml may select any), the EIRP term of the TX power
  # formula, max EIRP − gain + min(loss, 3 dB), is at least 0 dBm; the same rule and arithmetic as
  # skein-config's TX power formula.
  checkRadioDefaults =
    profiles: radio:
    let
      a16 =
        band: name:
        let
          eirp = profiles.${name}.bands.${band}.maxEirpDbm;
          gain = radio.${band}.antenna_gain_dbi;
          loss = radio.${band}.feed_loss_db;
          term =
            hundredths "down" eirp - hundredths "up" gain
            + lib.min (hundredths "down" loss) feedLossCapHundredths;
        in
        lib.optional (eirp != null) (
          result "A16" (term >= minSettableHundredths)
            "skein.settings.radio.${band}: with profile ${name}, ${toJSON eirp} dBm EIRP − ${toJSON gain} dBi + ${toJSON loss} dB feed loss (at most 3 dB counted) leaves ${fmtHundredths term} dBm, below 0 dBm, the lowest TX power mac80211 sets"
        );
    in
    concatMap
      (
        band:
        [
          (result "A6" (radio.${band}.antenna_gain_dbi >= 0)
            "skein.settings.radio.${band}.antenna_gain_dbi must be ≥ 0 (is ${
              toJSON radio.${band}.antenna_gain_dbi
            })"
          )
          (result "A6" (
            radio.${band}.feed_loss_db >= 0
          ) "skein.settings.radio.${band}.feed_loss_db must be ≥ 0 (is ${toJSON radio.${band}.feed_loss_db})")
        ]
        ++ concatMap (a16 band) (attrNames profiles)
      )
      [
        "mesh24"
        "mesh5"
      ];
in
{
  inherit
    limits
    dfsRanges
    freq24
    freq5
    block24
    block5
    overlaps
    checkProfile
    checkRadioDefaults
    hundredths
    ;

  checkProfiles = profiles: concatMap (name: checkProfile name profiles.${name}) (attrNames profiles);

  # Sorted, de-duplicated IDs of the failed checks.
  failedIds = results: lib.sort lib.lessThan (lib.unique (map (r: r.id) (filter (r: !r.ok) results)));
}
