# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check netlink-numbers (ADR-093): every netlink number the crates write by hand equals the pinned headers.

A number from a header is a one-line integer `const` whose doc comment starts with the header's name for it:

    /// `HWSIM_ATTR_CHANNELS` (u32).
    const HWSIM_ATTR_CHANNELS: u16 = 9;

Each such constant under <root>/crates becomes a `_Static_assert` in one C file that includes the pinned headers, which
$CC compiles: a number that differs, or a name no header has, fails the check. So does a doc comment that cites a
header's name above a constant this script cannot read, and a header no constant cites.

Usage: netlink-numbers.py <root> --hwsim <mac80211_hwsim.h> --nl80211 <nl80211.h> --batman-adv <batman_adv.h>
"""

import argparse
import ast
import operator
import os
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Header:
    option: str
    file: str
    # The prefixes of the names it defines, which tell a doc comment citing it.
    prefixes: tuple[str, ...]


HEADERS = (
    Header("hwsim", "mac80211_hwsim.h", ("HWSIM_", "MAC80211_HWSIM_")),
    Header("nl80211", "nl80211.h", ("NL80211_",)),
    Header("batman-adv", "batman_adv.h", ("BATADV_",)),
)

# mac80211_hwsim.h is a driver header, not a uapi one: it uses the kernel's types and macros without including them.
PRELUDE = """\
#include <stdint.h>
typedef int8_t s8;
typedef uint8_t u8;
typedef uint16_t u16;
#define BIT(nr) (1UL << (nr))
#define __packed __attribute__((__packed__))
"""

DOC = re.compile(r"^\s*///(?!/)(.*)$")
ATTRIBUTE = re.compile(r"^\s*#\[")
CITED = re.compile(r"^\s*`([A-Z][A-Z0-9_]*)`")
VISIBILITY = r"(?:pub(?:\([^)]*\))?\s+)?"
ANY_CONST = re.compile(rf"^\s*{VISIBILITY}const\s+\w+\s*:")
INTEGER_CONST = re.compile(
    rf"^\s*{VISIBILITY}const\s+(?P<name>[A-Z][A-Z0-9_]*)\s*:\s*[iu](?:8|16|32|64|128|size)\s*"
    r"=\s*(?P<value>[^;]+);\s*(?://.*)?$"
)
OPERATORS = {ast.LShift: operator.lshift, ast.BitOr: operator.or_, ast.Add: operator.add, ast.Mult: operator.mul}


@dataclass(frozen=True)
class Number:
    header: Header
    cited: str
    rust: str
    value: int
    where: str

    @property
    def label(self):
        return self.cited if self.rust == self.cited else f"{self.cited} ({self.rust})"

    def assertion(self):
        message = f"{self.where}: {self.label} = {self.value} in Rust differs from {self.header.file}"
        return f'_Static_assert({self.cited} == {self.value}, "{message}");'


def header_of(name):
    return next((h for h in HEADERS if name.startswith(h.prefixes)), None)


def citation(doc):
    """The header's name a doc comment's first line starts with, if it starts with one."""
    m = CITED.match(doc or "")
    return m.group(1) if m and header_of(m.group(1)) else None


def evaluate(node):
    """The value of a Rust integer expression of literals, `<<`, `|`, `+` and `*`, which Python spells the same."""
    match node:
        case ast.Constant(value=int() as value) if not isinstance(value, bool):
            return value
        case ast.UnaryOp(op=ast.USub(), operand=operand):
            return -evaluate(operand)
        case ast.BinOp(left=left, op=op, right=right) if type(op) in OPERATORS:
            return OPERATORS[type(op)](evaluate(left), evaluate(right))
    raise ValueError(ast.unparse(node))


def cited_numbers(path, where):
    """The constants of a Rust file that cite a header, and the problems with those that cite one unreadably."""
    numbers, problems = [], []
    # The first line of the doc comment above the current line, if there is one.
    doc = None
    for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        if doc_line := DOC.match(line):
            doc = doc_line.group(1) if doc is None else doc
            continue
        if ATTRIBUTE.match(line):
            continue
        cited, doc = citation(doc), None
        if not (cited and ANY_CONST.match(line)):
            continue
        m = INTEGER_CONST.match(line)
        try:
            value = evaluate(ast.parse(m.group("value"), mode="eval").body) if m else None
        except SyntaxError, ValueError:
            value = None
        if value is None:
            problems.append(f"{where}:{lineno}: cites {cited}, but is not a one-line integer constant of literals")
        else:
            numbers.append(Number(header_of(cited), cited, m.group("name"), value, f"{where}:{lineno}"))
    return numbers, problems


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("root", type=Path, help="the repository, whose crates/ is searched")
    for h in HEADERS:
        parser.add_argument(f"--{h.option}", type=Path, required=True, metavar=h.file)
    args = parser.parse_args()
    paths = {h: getattr(args, h.option.replace("-", "_")).resolve(strict=True) for h in HEADERS}

    numbers, problems = [], []
    for path in sorted(args.root.glob("crates/**/*.rs")):
        found, wrong = cited_numbers(path, path.relative_to(args.root))
        numbers += found
        problems += wrong

    for h in HEADERS:
        mine = [n for n in numbers if n.header == h]
        print(f"{h.file}: {len(mine)} numbers ({paths[h]})")
        for n in mine:
            print(f"  {n.label} = {n.value}  {n.where}")
        if not mine:
            problems.append(f"{h.file}: no constant in crates/ cites it")
    if problems:
        print("\n".join(["FAIL", *problems]))
        sys.exit(1)

    source = Path("netlink-numbers.c")
    source.write_text(
        "\n".join(
            [
                "/* Generated by nix/tests/netlink-numbers.py. */",
                PRELUDE,
                *(f'#include "{paths[h]}"' for h in HEADERS),
                "",
                *(n.assertion() for n in numbers),
                "",
            ]
        )
    )
    cc = os.environ.get("CC", "cc")
    sys.stdout.flush()
    flags = ["-std=gnu11", "-fsyntax-only", "-Wall", "-Wextra", "-Werror"]
    if subprocess.run([cc, *flags, str(source)], check=False).returncode != 0:
        print(
            "FAIL: each constant the compiler names above differs from the pinned headers, or cites a name they lack."
            " Fix the Rust constant: a kernel or batman-adv bump can change the headers' numbers."
        )
        sys.exit(1)
    print(f"ok: all {len(numbers)} numbers equal the pinned headers")


if __name__ == "__main__":
    main()
