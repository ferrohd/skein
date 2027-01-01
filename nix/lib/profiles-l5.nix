# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# L5 reference data (05 §6, ADR-068). Not selectable in v1: skein.settings.node.profile accepts etsi only.
# Partial on purpose — 05 §6 does not set: the mesh link settings, batman timers and gossip interval
# of either profile, the fcc mesh5 channelSelection (single pair), and the ham-us regdomain and mesh5
# CAC ("DFS kept as a courtesy"). They are decided by an ADR at L5 before these profiles become
# selectable. risk:high, like profiles.nix.
{
  fcc = {
    regdomain = "US";
    regdb = "upstream";
    crypto = true;
    callsignId = false;
    hamTrafficWarning = false;
    gatewayAllowed = true;
    mountings = {
      ground = {
        mesh24 = true;
        mesh5 = true;
      };
      uas = {
        mesh24 = true;
        mesh5 = true;
      };
    };
    bands = {
      mesh24 = {
        channel = 1;
        widthMHz = 40;
        maxEirpDbm = 36;
        maxConductedDbm = 30;
        dfs = false;
        cacS = 0;
      };
      mesh5 = {
        allowedPairs = [
          [
            149
            153
          ]
        ];
        widthMHz = 40;
        maxEirpDbm = 36;
        maxConductedDbm = 30;
        dfs = false;
        cacS = 0;
      };
    };
  };

  ham-us = {
    regdb = "skein-ham";
    crypto = false;
    callsignId = true;
    hamTrafficWarning = true;
    gatewayAllowed = true;
    mountings = {
      ground = {
        mesh24 = true;
        mesh5 = true;
      };
      uas = {
        mesh24 = true;
        mesh5 = true;
      };
    };
    bands = {
      mesh24 = {
        channel = 1;
        widthMHz = 40;
        maxEirpDbm = 36;
        maxConductedDbm = 30;
        dfs = false;
        cacS = 0;
      };
      mesh5 = {
        allowedPairs = [
          [
            173
            177
          ]
        ];
        widthMHz = 40;
        maxEirpDbm = null;
        maxConductedDbm = null;
        dfs = true;
      };
    };
  };
}
