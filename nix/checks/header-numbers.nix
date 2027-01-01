# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (ADR-093): every number the crates copy from a C header, a name's value or a struct's
# `sizeof` or `offsetof`, equals the pinned source's, one `_Static_assert` each, compiled against
# the header that defines the name or the struct (header-numbers.py): the kernel's
# uapi headers as linux-skein exports them, hwsim's from the patched module's source (ADR-088),
# batman-adv's from the pinned release, wmediumd's from the patched fork (ADR-087). Nothing is built
# but the kernel's headers: the other sources are those the packages build, unpacked and patched, and
# only the C compiler's front end reads them.
{
  pkgs,
  linux-skein,
  mac80211-hwsim,
  batman-adv,
  wmediumd,
}:
let
  inherit (pkgs) lib;
  # header-numbers.py reads the crates' Rust files only.
  crates = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.fileFilter (file: file.hasExt "rs") ../../crates;
  };
  # A package's source as its build sees it, which needs none of the build's inputs (the kernel's build
  # tree among them).
  sourceOf =
    pkg:
    (pkgs.srcOnly pkg).overrideAttrs {
      nativeBuildInputs = [ ];
      makeFlags = [ ];
    };
  # `make headers`, from linux-skein's source with the patches its build applies.
  linuxHeaders = pkgs.makeLinuxHeaders { inherit (linux-skein) src version patches; };
  # A header (header-numbers.py): its path in its own source tree (`name`, which a doc comment's tag
  # names), the file read (`path`), the directories searched first for its `#include <…>`, and the
  # prelude of what it uses without including it.
  inSource =
    source: name: extra:
    {
      inherit name;
      path = "${source}/${name}";
    }
    // extra;
  # The includes of linux-skein's uapi headers, and of a module's built against it.
  linuxIncludes.includes = [ "${linuxHeaders}/include" ];
  # A uapi header as `make headers` exports it, by its path in the kernel's tree.
  uapi =
    name:
    {
      inherit name;
      path = "${linuxHeaders}/include/${lib.removePrefix "include/uapi/" name}";
    }
    // linuxIncludes;
  hwsim = sourceOf mac80211-hwsim;
  batmanAdv = sourceOf batman-adv;
  wmediumdSource = sourceOf wmediumd;
  # Every header a constant may cite; one that no constant cites fails the check.
  headers = [
    (uapi "include/uapi/linux/if.h")
    (uapi "include/uapi/linux/if_arp.h")
    (uapi "include/uapi/linux/if_ether.h")
    (uapi "include/uapi/linux/in.h")
    (uapi "include/uapi/linux/ip.h")
    (uapi "include/uapi/linux/limits.h")
    (uapi "include/uapi/linux/nl80211.h")
    (uapi "include/uapi/linux/tcp.h")
    (uapi "include/uapi/linux/udp.h")
    (inSource hwsim "drivers/net/wireless/virtual/mac80211_hwsim.h" { prelude = "kernel-types"; })
    (inSource batmanAdv "include/uapi/linux/batadv_packet.h" linuxIncludes)
    (inSource batmanAdv "include/uapi/linux/batman_adv.h" linuxIncludes)
    (inSource wmediumdSource "wmediumd/frames.h" { })
    (inSource wmediumdSource "wmediumd/wserver_messages.h" { })
  ];
in
pkgs.runCommandCC "header-numbers" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  python3 ${./header-numbers.py} ${crates} ${pkgs.writeText "headers.json" (builtins.toJSON headers)}
  touch $out
''
