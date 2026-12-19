#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Checks a kernel configuration against linux-skein's requirements (07 §5.1, ADR-082).

A requirement is a nixpkgs structured-config value: tristate "m" is met by m or y (the feature is
available), "y" only by y (built in), "n" by n or an unset option; a freeform value must match
exactly. With --kconfig, every required option must also be defined in the kernel's Kconfig files,
so a misspelt option fails instead of counting as unset. With --series, the kernel version must
belong to the pinned series (ADR-082). Used by checks.kernel-config and by the VM test `kernel`
(on /proc/config.gz).
"""

import argparse
import json
import pathlib
import re
import sys

OPTION = re.compile(r"CONFIG_(\w+)=(.*)")
SYMBOL = re.compile(r"\s*(?:menu)?config\s+(\w+)\s*$")


def parse_config(text):
    """Option → value for every set option; unset options ("# CONFIG_X is not set") are absent."""
    values = {}
    for line in text.splitlines():
        match = OPTION.fullmatch(line.strip())
        if match:
            values[match.group(1)] = match.group(2)
    return values


def kconfig_symbols(root):
    """Every option defined by a `config` or `menuconfig` entry in the Kconfig files under root."""
    symbols = set()
    for path in pathlib.Path(root).rglob("Kconfig*"):
        if path.is_file():
            for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
                match = SYMBOL.match(line)
                if match:
                    symbols.add(match.group(1))
    return symbols


def unquote(value):
    return value[1:-1] if len(value) >= 2 and value[0] == value[-1] == '"' else value


def describe(requirement):
    if "freeform" in requirement:
        return f"= {requirement['freeform']!r}"
    return {"y": "y (built in)", "m": "m or y", "n": "n or not set", None: "not set"}[requirement["tristate"]]


def met(requirement, value):
    """Whether an option with this value (None: not set) meets the requirement."""
    if "freeform" in requirement:
        return value is not None and unquote(value) == str(requirement["freeform"])
    tristate = requirement["tristate"]
    if tristate == "y":
        return value == "y"
    if tristate == "m":
        return value in ("m", "y")
    if tristate == "n":
        return value in (None, "n")
    if tristate is None:
        return value is None
    raise ValueError(f"unknown requirement {requirement!r}")


def check(requirements, config, symbols=None):
    """(area, option, wanted, actual) for every requirement the configuration does not meet."""
    failures = []
    for area, options in sorted(requirements.items()):
        for option, requirement in sorted(options.items()):
            if symbols is not None and option not in symbols:
                failures.append((area, option, describe(requirement), "unknown option (no Kconfig entry)"))
                continue
            value = config.get(option)
            if not met(requirement, value):
                failures.append((area, option, describe(requirement), "not set" if value is None else value))
    return failures


def in_series(version, series):
    """Whether a kernel version (7.3.9) belongs to a series (7.3)."""
    return version == series or version.startswith(series + ".")


def self_test():
    m, y, n = ({"tristate": t, "optional": False} for t in ("m", "y", "n"))
    config = parse_config(
        'CONFIG_M=m\nCONFIG_Y=y\n# CONFIG_N is not set\nCONFIG_S="skein"\nCONFIG_I=7\n'
    )
    for requirement, option, expected in [
        (m, "M", True),
        (m, "Y", True),
        (m, "N", False),
        (m, "ABSENT", False),
        (y, "Y", True),
        (y, "M", False),
        (n, "N", True),
        (n, "ABSENT", True),
        (n, "M", False),
        (n, "Y", False),
        ({"freeform": "skein"}, "S", True),
        ({"freeform": "other"}, "S", False),
        ({"freeform": 7}, "I", True),
        ({"freeform": "x"}, "ABSENT", False),
    ]:
        assert met(requirement, config.get(option)) == expected, (requirement, option)
    unknown = check({"a": {"TYPO": n, "M": m}}, config, symbols={"M"})
    assert unknown == [("a", "TYPO", "n or not set", "unknown option (no Kconfig entry)")], unknown
    for version, series, expected in [
        ("7.3.9", "7.3", True),
        ("7.3", "7.3", True),
        ("7.30.1", "7.3", False),
        ("7.4.0", "7.3", False),
        ("6.18.68", "7.3", False),
    ]:
        assert in_series(version, series) == expected, (version, series)


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--requirements", required=True, help="JSON: area → option → requirement")
    parser.add_argument("--config", required=True, help="kernel .config")
    parser.add_argument("--kconfig", help="directory with the kernel's Kconfig files")
    parser.add_argument("--series", help="pinned series, e.g. 7.3")
    parser.add_argument("--version", help="kernel version, e.g. 7.3.9")
    args = parser.parse_args(argv[1:])

    self_test()
    requirements = json.loads(pathlib.Path(args.requirements).read_text(encoding="utf-8"))
    config = parse_config(pathlib.Path(args.config).read_text(encoding="utf-8"))
    symbols = kconfig_symbols(args.kconfig) if args.kconfig else None
    failures = check(requirements, config, symbols)

    ok = not failures
    if args.series:
        series_ok = in_series(args.version, args.series)
        print(f"{'ok' if series_ok else 'FAIL':4}  series      kernel {args.version}, pinned series {args.series}")
        if not series_ok:
            print("      a new series needs a deliberate bump in nix/pkgs/linux-skein (ADR-082, N17)")
        ok = ok and series_ok
    failed_areas = {area for area, *_ in failures}
    for area, options in sorted(requirements.items()):
        status = "FAIL" if area in failed_areas else "ok"
        print(f"{status:4}  {area:11} {len(options)} options")
        for f_area, option, wanted, actual in failures:
            if f_area == area:
                print(f"      CONFIG_{option}: want {wanted}, is {actual}")
    print(f"{sum(len(o) for o in requirements.values())} requirements, {len(failures)} not met")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
