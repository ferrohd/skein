# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The sim platform's static mesh (S2.03, ADR-100): temporary, until skein-radiod configures the node
# (S3.04 wpa_supplicant, S3.07 batman-adv, S3.08 the bridge), which removes this module.
#
# At boot, skein-static-mesh reads the node's configuration with the node's own checks and writes
# each running band's wpa_supplicant configuration (04 §4.1) and static-mesh.env to /run/skein. The
# setup applies the env file: on each running band's radio a mesh point named after the band (MTU
# 1560, its 04 §9 MAC); bat0 (B.A.T.M.A.N. V) with mesh24 added first, so it is primary (04 §5);
# br0 = bat0 + usb0 with 10.73.N.1/16 (04 §7, §9). Each interface gets disable_ipv6 = 1 before it
# comes up (ADR-180 item 3, S2.24): the node sends no IPv6. Then one wpa_supplicant per running band
# joins the mesh, and mesh_nolearn is set once it has joined (04 §4.1). The rest of 04 §4–§7 comes
# with radiod: batman options, TX power, distance, snooping, filters, DHCP.
{
  config,
  lib,
  pkgs,
  skeinPkgs,
  ...
}:
let
  cfg = config.skein.staticMesh;
  runDir = "/run/skein";
  bands = [
    "mesh24"
    "mesh5"
  ];
  wpaConfig = band: "${runDir}/wpa_supplicant-${band}.conf";
in
{
  options.skein.staticMesh = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = config.skein.enable && config.skein.platform == "sim";
      defaultText = lib.literalExpression ''config.skein.enable && config.skein.platform == "sim"'';
      description = "The temporary static mesh of a simulator node, until skein-radiod (ADR-100).";
    };
    package = lib.mkPackageOption skeinPkgs.rust.packages "skein-static-mesh" {
      pkgsText = "skeinPkgs.rust.packages";
    };
    debug = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Runs each band's wpa_supplicant with `-dd -t`: its debug log, with message dumps and timestamps,
        into the journal, unthrottled, to investigate peering in the simulator (#278). Without `-K`, so
        keys and the passphrase stay out of it. Sim nodes only.
      '';
    };
  };

  config = lib.mkMerge [
    {
      assertions = [
        {
          assertion = !cfg.debug || config.skein.platform == "sim";
          message = "skein.staticMesh.debug is for sim nodes only (#278).";
        }
      ];
    }
    (lib.mkIf cfg.enable {
      environment.systemPackages = [ pkgs.iw ];

      systemd.services = {
        skein-static-mesh = {
          description = "Skein's static mesh: interfaces, bat0 and br0 (temporary, ADR-100)";
          wantedBy = [ "multi-user.target" ];
          path = [
            cfg.package
            pkgs.iw
            pkgs.iproute2
          ];
          enableStrictShellChecks = true;
          # It writes into /run/skein, which tmpfiles makes (default.nix, ADR-209).
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
          };
          script = ''
            skein-static-mesh ${runDir}
            # shellcheck source=/dev/null
            . ${runDir}/static-mesh.env
            # No IPv6 on the node's own interfaces (ADR-180 item 3), written while the interface is down,
            # so it sends no DAD, MLD or router solicitation when it comes up. Every interface the
            # script creates is new, at the namespace's default; usb0 is skein-sim's, created down.
            v6off() { echo 1 > "/proc/sys/net/ipv6/conf/$1/disable_ipv6"; }
            # The node's namespace outlives a container that reboots: start from nothing.
            for dev in br0 bat0; do ip link del "$dev" 2>/dev/null || true; done
            for band in ${lib.concatStringsSep " " bands}; do iw dev "$band" del 2>/dev/null || true; done
            if [ -z "$BANDS" ]; then
              exit 0
            fi
            for band in $BANDS; do
              phy="PHY_$band"
              mac="MAC_$band"
              iw phy "''${!phy}" interface add "$band" type mp
              v6off "$band"
              ip link set "$band" address "''${!mac}" mtu "$MESH_MTU"
            done
            ip link add bat0 type batadv ra BATMAN_V
            v6off bat0
            ip link set bat0 address "$BRIDGE_MAC"
            # batman makes the first active hard interface primary (04 §5). BANDS lists mesh24 first,
            # and it goes up as it joins bat0, so it is active before wpa_supplicant brings up mesh5.
            primary=true
            for band in $BANDS; do
              ip link set "$band" master bat0
              if "$primary"; then
                ip link set "$band" up
                primary=false
              fi
            done
            ip link set bat0 up
            ip link add br0 type bridge
            v6off br0
            ip link set br0 address "$BRIDGE_MAC"
            ip link set bat0 master br0
            if ip link show usb0 >/dev/null 2>&1; then
              v6off usb0
              ip link set usb0 master br0
              ip link set usb0 up
            fi
            ip address add "$BRIDGE_ADDRESS" dev br0
            ip link set br0 up
          '';
        };
      }
      // lib.listToAttrs (
        lib.concatMap (band: [
          (lib.nameValuePair "skein-static-wpa-${band}" {
            description = "wpa_supplicant of ${band} (static mesh, ADR-100)";
            wantedBy = [ "multi-user.target" ];
            requires = [ "skein-static-mesh.service" ];
            after = [ "skein-static-mesh.service" ];
            # Written only while the band runs.
            unitConfig.ConditionPathExists = wpaConfig band;
            serviceConfig = {
              ExecStart = "${lib.getExe' config.skein.wpaSupplicant.package "wpa_supplicant"} -D nl80211 -i ${band} -c ${wpaConfig band}${lib.optionalString cfg.debug " -dd -t"}";
              Restart = "on-failure";
            }
            # journald's default limit (10000 lines in 30 s) would drop lines of the debug log.
            // lib.optionalAttrs cfg.debug { LogRateLimitIntervalSec = 0; };
          })
          # mesh_nolearn needs a joined mesh, and mesh5 joins after its 60-s CAC: a separate unit that
          # waits, so the boot doesn't.
          (lib.nameValuePair "skein-static-nolearn-${band}" {
            description = "mesh_nolearn on ${band} once it has joined (static mesh, ADR-100)";
            wantedBy = [ "skein-static-wpa-${band}.service" ];
            bindsTo = [ "skein-static-wpa-${band}.service" ];
            after = [ "skein-static-wpa-${band}.service" ];
            path = [ pkgs.iw ];
            enableStrictShellChecks = true;
            serviceConfig.Type = "exec";
            script = ''
              until iw dev ${band} set mesh_param mesh_nolearn 1 2>/dev/null; do
                sleep 1
              done
            '';
          })
        ]) bands
      );
    })
  ];
}
