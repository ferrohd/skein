# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.01): the reference node (ADR-085) builds, /etc/skein/defaults.toml carries the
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
pkgs.runCommand "eval-defaults"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    toplevel = config.system.build.toplevel;
    defaults = config.environment.etc."skein/defaults.toml".source;
    inherit ssh;
  }
  ''
    test "$(readlink -f "$toplevel/etc/skein/defaults.toml")" = "$(readlink -f "$defaults")"
    python3 ${./eval-defaults.py}
    touch $out
  ''
