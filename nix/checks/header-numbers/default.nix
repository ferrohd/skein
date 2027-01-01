# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (ADR-093): every number the crates copy from a C header, a name's value or a struct's
# `sizeof` or `offsetof`, equals the pinned source's, one `_Static_assert` each, compiled against
# the header that defines the name or the struct (header-numbers.py): the kernel's
# uapi headers as linux-skein exports them, hwsim's from the patched module's source (ADR-088),
# batman-adv's from the pinned release, wmediumd's from the patched fork (ADR-087). Nothing is built
# but the kernel's headers: the other sources are those the packages build, unpacked and patched, and
# only the C compiler's front end reads them. A generic netlink family's typed numbers (skein-netlink's
# `Command`, `AttributeType`) carry their C names, which the check asserts are their identifiers, and
# production code makes none but in a constant the check reads, nor hides one (a `use` rename from
# genl, a `type` alias, `new` as a function value); the fixture refused/ must fail it with exactly the
# problems `refusals` lists (#967).
{
  pkgs,
  lib,
  linux-skein,
  mac80211-hwsim,
  batman-adv,
  wmediumd,
  skeinPkgs,
}:
let
  # header-numbers.py reads the crates' Rust files only.
  crates = lib.fileset.toSource {
    root = ../../..;
    fileset = lib.fileset.fileFilter (file: file.hasExt "rs") ../../../crates;
  };
  # A file is production code unless the crates' sources leave it out as test-only (ADR-176).
  testOnly = pkgs.writeText "test-only.json" (
    builtins.toJSON {
      dirs = skeinPkgs.rust.testOnlyDirs;
      files = skeinPkgs.rust.testOnlyFiles;
    }
  );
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
  json = name: value: pkgs.writeText name (builtins.toJSON value);
  # What the check must report of refused/, which cites batman_adv.h alone: each typed number it refuses, in order.
  refusals = [
    "crates/fixture/src/lib.rs:13: ORIGINATORS is a typed number (Command) whose doc comment cites no C name, so no header checks it"
    "crates/fixture/src/lib.rs:19: AttributeType::new outside a typed constant, a number no header checks: make each typed number a constant whose doc comment cites its C name"
    "crates/fixture/src/lib.rs:21: Command::new outside a typed constant, a number no header checks: make each typed number a constant whose doc comment cites its C name"
    "crates/fixture/src/lib.rs:44: AttributeType::new as a function value, whose numbers no header checks: make each typed number a constant whose doc comment cites its C name"
    "crates/fixture/src/lib.rs:45: Command::new outside a typed constant, a number no header checks: make each typed number a constant whose doc comment cites its C name"
    "crates/fixture/src/lib.rs:51: genl's Command renamed GenlCommand, whose `new` the check cannot see: make each typed number a constant whose doc comment cites its C name"
    "crates/fixture/src/lib.rs:55: AttributeType aliased as Attr, whose `new` the check cannot see: make each typed number a constant whose doc comment cites its C name"
    "crates/fixture/src/lib.rs:15: BATADV_ATTR_THROUGHPUT cites BATADV_ATTR_THROUGHPUT, but its C name is \"BATADV_ATTR_TQ\": a typed constant's C name is its identifier and the name it cites"
  ];
  batmanHeader = lib.filter (header: header.name == "include/uapi/linux/batman_adv.h") headers;
in
pkgs.runCommandCC "header-numbers" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  python3 ${./header-numbers.py} ${crates} ${json "headers.json" headers} ${testOnly}
  if python3 ${./header-numbers.py} ${./refused} ${json "batman.json" batmanHeader} ${testOnly} > refused.log; then
    cat refused.log
    echo "FAIL: refused/ passed the check, which must refuse its typed numbers"
    exit 1
  fi
  sed '1,/^FAIL$/d' refused.log > refused.problems
  diff -u ${pkgs.writeText "refusals" (lib.concatLines refusals)} refused.problems
  touch $out
''
