# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check header-numbers (ADR-093): every number the crates copy from a C header equals the pinned header's.

A number from a header is a one-line integer `const` whose doc comment starts with the header's name for it, or with
the C expression of a size or an offset, optionally followed by the header; or, a generic netlink family's command or
attribute type, a `const` of skein-netlink's typed form, whose number is its `new`'s first argument and whose C name,
its second, is its identifier and the name its doc comment cites (one statement, which rustfmt may wrap onto a second
line):

    /// `HWSIM_ATTR_CHANNELS` (u32).
    const HWSIM_ATTR_CHANNELS: AttributeType<Hwsim> = AttributeType::new(9, "HWSIM_ATTR_CHANNELS");
    /// `BATADV_CMD_GET_ORIGINATORS`.
    const BATADV_CMD_GET_ORIGINATORS: Command<Batadv> = Command::new(8, "BATADV_CMD_GET_ORIGINATORS");
    /// `IFNAMSIZ` (`include/uapi/linux/if.h`): an interface name's bytes and their NUL.
    const IFNAMSIZ: usize = 16;
    /// `offsetof(struct batadv_mcast_packet, tvlv_len)`: the TVLVs' length.
    const MCAST_TVLV_LENGTH: usize = 4;
    /// `sizeof(one_way_snr_update_request)`: a request.
    const REQUEST_LEN: usize = 1 + 6 + 6 + 4;

Every `const` under <root>/crates whose doc comment's first line starts with a backticked ALL_CAPS C name, `sizeof` or
`offsetof` cites one. A name resolves to the one configured header that defines it, as a `#define` or an enumerator.
A size or an offset is exactly `sizeof(T)` or `offsetof(T, member)`, where `member.member` names a nested member, and
its constant is a `usize`. As in C, T is `struct NAME` or `union NAME`, which resolves to the one configured header
that defines the struct or union with its body, or a bare NAME, a typedef, which resolves to the one whose top-level
`typedef` declares it. Only a header's own text counts, without its comments. A ``(`file.h`)`` tag after
the citation names that header (a suffix of its path in its own source tree). The value is literals, `<<`, `|`, `+`,
`*` and the names of the file's other one-line integer constants. Each header gets a C file of its own: <stddef.h>
(offsetof), its prelude, the header and one `_Static_assert` per number, which $CC compiles. The check fails on:
- a name or type no configured header defines, or that two define;
- a tag naming another header;
- any other `sizeof` or `offsetof` form, or a size or an offset whose constant is not a `usize`;
- a citing constant it cannot read;
- a typed constant whose C name is not its identifier or the name it cites;
- in a production file, a typed constant that cites no C name, or a typed number made anywhere but in a typed
  constant (`Command::new(N, "NAME")`, `AttributeType::<F>::new(N, "NAME")`, `<Command<F>>::new(N, "NAME")`), which
  no header checks; nor may it take a wrapper's `new` as a function value, rename a wrapper in a `use` tree from
  genl, or alias one with `type`. A file is production unless test-only.json lists its name or a directory it is in
  (the Nix sources' testOnlyFiles and testOnlyDirs); comments, doc tests among them, are no code. A `Command::new` of
  one argument is std's or tokio's, and so is `Command::new` as a value in a file that does not import genl's;
- a configured header no constant cites;
- a number that differs.

Usage: header-numbers.py <root> <headers.json> <test-only.json>: the headers, a list of {name, path, includes?,
prelude?} (default.nix), and the test-only names, {dirs, files}.
"""

import argparse
import ast
import json
import operator
import os
import re
import subprocess
import sys
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path

# mac80211_hwsim.h is a driver header, not a uapi one: it uses the kernel's types and macros without including them.
PRELUDES = {
    "": "",
    "kernel-types": """\
#include <stdint.h>
typedef int8_t s8;
typedef uint8_t u8;
typedef uint16_t u16;
#define BIT(nr) (1UL << (nr))
#define __packed __attribute__((__packed__))
""",
}

C_NAME = r"[A-Za-z_][A-Za-z0-9_]*"
# The keywords of a type named by its tag.
KEYWORDS = ("struct", "union")

# Rust.
DOC = re.compile(r"^\s*///(?!/)(.*)$")
ATTRIBUTE = re.compile(r"^\s*#\[")
STRING = re.compile(r'"(?:\\.|[^"\\])*"')
HEADER_TAG = r"(?:\s*\(`(?P<tag>[^`]+\.h)`\))?"
CITED = re.compile(rf"^\s*`(?P<name>[A-Z][A-Z0-9_]*)`{HEADER_TAG}")
LAYOUT = re.compile(
    rf"^\s*`(?P<cited>(?P<operator>sizeof|offsetof)\((?P<type>(?:(?:{'|'.join(KEYWORDS)}) )?{C_NAME})"
    rf"(?:, (?P<member>{C_NAME}(?:\.{C_NAME})*))?\))`{HEADER_TAG}"
)
# A doc comment that starts as a size or an offset, which LAYOUT must then read.
LAYOUT_START = re.compile(r"^\s*`(?:sizeof|offsetof)\b")
CODE_SPAN = re.compile(r"^\s*`([^`]*)")
VISIBILITY = r"(?:pub(?:\([^)]*\))?\s+)?"
ANY_CONST = re.compile(rf"^\s*{VISIBILITY}const\s+\w+\s*:")
INTEGER_CONST = re.compile(
    rf"^\s*{VISIBILITY}const\s+(?P<name>[A-Z][A-Z0-9_]*)\s*:\s*(?P<type>[iu](?:8|16|32|64|128|size))\s*"
    r"=\s*(?P<value>[^;]+);\s*(?://.*)?$"
)
# skein-netlink's typed numbers of a generic netlink family (`genl`): the type and its `new` name the same wrapper, the
# first argument is the number, the second the C name.
TYPED = ("Command", "AttributeType")
TYPED_DECLARATION = re.compile(rf"^\s*{VISIBILITY}const\s+(?P<name>\w+)\s*:\s*(?P<wrapper>{'|'.join(TYPED)})\s*<")
TYPED_CONST = re.compile(
    rf"^\s*{VISIBILITY}const\s+(?P<name>[A-Z][A-Z0-9_]*)\s*:\s*(?P<type>(?P<wrapper>{'|'.join(TYPED)})<\w+>)\s*"
    r'=\s*(?P=wrapper)::new\(\s*(?P<value>[^,;]+?)\s*,\s*"(?P<c_name>[^"\\]*)"\s*,?\s*\);\s*(?://.*)?$'
)
# The wrapper's `new` in code: after a turbofish (`Command::<F>::new`) or as a qualified path's (`<Command<F>>::new`).
TYPED_NEW = rf"\b(?P<wrapper>{'|'.join(TYPED)})\s*(?:::\s*<[^<>]*>|<[^<>]*>\s*>)?\s*::\s*new\b"
# A typed number made in code, and the wrapper's `new` as a function value, which makes them where nothing reads it.
TYPED_CALL = re.compile(rf"{TYPED_NEW}\s*\(")
TYPED_VALUE = re.compile(rf"{TYPED_NEW}(?!\s*\()")
# A `use` tree, and a wrapper it renames: from genl, it hides the wrapper's numbers, as a type alias does.
USE_TREE = re.compile(r"\buse\b[^;]*;")
RENAMED = re.compile(rf"\b(?P<wrapper>{'|'.join(TYPED)})\s+as\s+(?P<alias>\w+)")
TYPE_ALIAS = re.compile(
    rf"\btype\s+(?P<alias>\w+)\s*(?:<[^=;]*>)?\s*=\s*(?:\w+\s*::\s*)*(?P<wrapper>{'|'.join(TYPED)})\s*<"
)
# What of Rust is no code: comments (doc comments and their tests among them) and the text of literals, whose commas and
# parentheses are no arguments. A lifetime is no character literal: it has no closing quote.
NOT_CODE = re.compile(
    r"//[^\n]*"
    r"|/\*.*?\*/"
    r'|(?<!\w)[bc]?r(?P<hashes>#*)".*?"(?P=hashes)'
    r'|[bc]?"(?:\\.|[^"\\])*"'
    r"|(?<!\w)b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^'\\\n])'",
    re.DOTALL,
)
OPERATORS = {ast.LShift: operator.lshift, ast.BitOr: operator.or_, ast.Add: operator.add, ast.Mult: operator.mul}

# C, after comments are stripped and lines joined.
LITERAL_OR_COMMENT = re.compile(r'"(?:\\.|[^"\\\n])*"|\'(?:\\.|[^\'\\\n])*\'|/\*.*?\*/|//[^\n]*', re.DOTALL)
DEFINE = re.compile(r"^[ \t]*#[ \t]*define[ \t]+([A-Za-z_]\w*)", re.MULTILINE)
DIRECTIVE = re.compile(r"^[ \t]*#.*$", re.MULTILINE)
ENUM = re.compile(r"\benum\b[^;{}()]*\{([^{}]*)\}")
PARENTHESES = re.compile(r"\([^()]*\)")
ENUMERATOR = re.compile(r"\s*([A-Za-z_]\w*)")
# GCC's attributes, which may stand between `struct` and its tag, or in a typedef.
GNU_ATTRIBUTE = r"__attribute__\s*\(\((?:[^()]|\([^()]*\))*\)\)"
TAG_DEFINITION = re.compile(
    rf"\b({'|'.join(KEYWORDS)})\s+(?:(?:__packed\b|{GNU_ATTRIBUTE})\s*)*(?!__packed\b|__attribute__\b)({C_NAME})\s*\{{"
)
BRACE = re.compile(r"[{}]")
TYPEDEF = re.compile(r"\btypedef\b([^;]*);")
BRACKETS = re.compile(r"\[[^\]]*\]")
FUNCTION_POINTER = re.compile(rf"\(\s*\*\s*({C_NAME})")


def defined_names(text):
    """The names a header's own text defines, as macros or enumerators: not those of the headers it includes."""
    text = LITERAL_OR_COMMENT.sub(lambda m: m[0] if m[0][0] in "\"'" else " ", text.replace("\\\n", ""))
    names = set(DEFINE.findall(text))
    for body in ENUM.findall(DIRECTIVE.sub("", text)):
        # An enumerator's value may hold commas, inside parentheses.
        while PARENTHESES.search(body):
            body = PARENTHESES.sub("", body)
        names.update(m[1] for entry in body.split(",") if (m := ENUMERATOR.match(entry)))
    return frozenset(names)


def declarations(text):
    """A header's own text without its comments, literals and directives: the C its types are declared in."""
    return DIRECTIVE.sub("", LITERAL_OR_COMMENT.sub(" ", text.replace("\\\n", "")))


def defined_tags(code):
    """The structs and unions `code` defines with their body, as C names them: `struct NAME` or `union NAME`."""
    return frozenset(f"{keyword} {name}" for keyword, name in TAG_DEFINITION.findall(code))


def outside_braces(code):
    """`code` without what its braces enclose: struct bodies, enumerators, function bodies."""
    kept, depth, start = [], 0, 0
    for brace in BRACE.finditer(code):
        if depth == 0:
            kept.append(code[start : brace.start()])
        depth = depth + 1 if brace[0] == "{" else max(depth - 1, 0)
        start = brace.end()
    if depth == 0:
        kept.append(code[start:])
    return " ".join(kept)


def declarators(text):
    """A declaration's declarators: its text split at the commas outside parentheses."""
    parts, depth, start = [], 0, 0
    for i, char in enumerate(text):
        if char in "()":
            depth += 1 if char == "(" else -1
        elif char == "," and depth == 0:
            parts.append(text[start:i])
            start = i + 1
    return [*parts, text[start:]]


def declared_name(declarator):
    """The name a declarator declares: `name`, `*name`, `name[N]`, `(*name)(…)` or `name(…)`."""
    declarator = BRACKETS.sub(" ", declarator)
    if pointer := FUNCTION_POINTER.search(declarator):
        return pointer[1]
    names = [name for name in re.findall(C_NAME, declarator.split("(", 1)[0]) if name != "__packed"]
    return names[-1] if names else None


def typedef_names(code):
    """The names the typedefs at the top level of `code` declare: not those inside a function's body."""
    names = set()
    for typedef in TYPEDEF.finditer(outside_braces(code)):
        names.update(declared_name(d) for d in declarators(re.sub(GNU_ATTRIBUTE, " ", typedef[1])))
    return frozenset(names - {None})


@dataclass(frozen=True, eq=False)
class Header:
    """A configured header: its path in its own source tree, which a tag names; the file read; the directories searched
    first for its own `#include <…>`; and the prelude, of what it uses without including it. Its own text defines its
    names, the tags of its structs and unions, and its typedefs."""

    name: str
    path: str
    includes: list[str] = field(default_factory=list)
    prelude: str = ""
    defines: frozenset[str] = field(init=False)
    tags: frozenset[str] = field(init=False)
    typedefs: frozenset[str] = field(init=False)

    def __post_init__(self):
        if self.prelude not in PRELUDES:
            raise ValueError(f"{self.name}: unknown prelude {self.prelude!r}")
        text = Path(self.path).read_text(encoding="utf-8")
        code = declarations(text)
        object.__setattr__(self, "defines", defined_names(text))
        object.__setattr__(self, "tags", defined_tags(code))
        object.__setattr__(self, "typedefs", typedef_names(code))

    def is_named_by(self, tag):
        return self.name == tag or self.name.endswith(f"/{tag}")

    def source(self, numbers):
        """The C file of the numbers that cite this header."""
        return "\n".join(
            [
                (
                    "/* Generated by nix/checks/header-numbers/header-numbers.py: the numbers the crates cite from"
                    f" {self.name}. */"
                ),
                "#include <stddef.h>",
                PRELUDES[self.prelude],
                f'#include "{self.path}"',
                "",
                *(n.assertion(self) for n in numbers),
                "",
            ]
        )


@dataclass(frozen=True)
class Citation:
    """What a doc comment cites: a C name, a macro's or an enumerator's, or the size of a type or a member's offset in
    it (`type`: `struct NAME` or `union NAME`, or a typedef's NAME); and the header its tag names, if it has one."""

    cited: str
    tag: str | None
    type: str | None = None

    @classmethod
    def of(cls, doc):
        """The citation a doc comment's first line starts with, or None. A ValueError when it starts with `sizeof` or
        `offsetof` in any other form than theirs."""
        if name := CITED.match(doc):
            return cls(name["name"], name["tag"])
        if layout := LAYOUT.match(doc):
            if layout["operator"] == "sizeof" and layout["member"]:
                raise ValueError(f"cites {layout['cited']}, but sizeof takes a type, not a member: offsetof does")
            if layout["operator"] == "offsetof" and not layout["member"]:
                raise ValueError(f"cites {layout['cited']}, but offsetof needs a member: offsetof(T, member)")
            return cls(layout["cited"], layout["tag"], layout["type"])
        if LAYOUT_START.match(doc):
            raise ValueError(
                f"cites {CODE_SPAN.match(doc)[1]}, which is neither sizeof(T) nor offsetof(T, member.member), T being"
                " `struct NAME`, `union NAME` or a typedef's NAME"
            )
        return None

    @property
    def is_layout(self):
        return self.type is not None

    @property
    def keyword(self):
        """The keyword of a type named by its tag, `struct` or `union`; empty for a typedef or a name."""
        return (self.type or "").rpartition(" ")[0]

    @property
    def subject(self):
        """What a header defines for it, in a problem's words."""
        if not self.is_layout:
            return "it"
        return self.type if self.keyword else f"the typedef {self.type}"

    def is_defined_by(self, header):
        if not self.is_layout:
            return self.cited in header.defines
        return self.type in (header.tags if self.keyword else header.typedefs)


@dataclass(frozen=True)
class Number:
    citation: Citation
    rust: str
    value: int
    where: str

    @property
    def label(self):
        cited = self.citation.cited
        return cited if self.rust == cited else f"{cited} ({self.rust})"

    def assertion(self, header):
        message = f"{self.where}: {self.label} = {self.value} in Rust differs from {header.name}"
        return f'_Static_assert({self.citation.cited} == {self.value}, "{message}");'


def expression(text):
    try:
        return ast.parse(text, mode="eval").body
    except SyntaxError as error:
        raise ValueError(f"cannot read `{text.strip()}`") from error


def evaluate(node, constants, outer):
    """The value of a Rust integer expression of literals, `<<`, `|`, `+`, `*` and the names in `constants`, the
    file's one-line integer constants (each name's values), which Python spells the same; `outer`, the names being
    evaluated, which none may depend on."""
    match node:
        case ast.Constant(value=int() as value) if not isinstance(value, bool):
            return value
        case ast.UnaryOp(op=ast.USub(), operand=operand):
            return -evaluate(operand, constants, outer)
        case ast.BinOp(left=left, op=op, right=right) if type(op) in OPERATORS:
            return OPERATORS[type(op)](evaluate(left, constants, outer), evaluate(right, constants, outer))
        case ast.Name(id=name) if name in outer:
            raise ValueError(f"{name} depends on itself")
        case ast.Name(id=name):
            match constants.get(name, []):
                case [value]:
                    return evaluate(expression(value), constants, (*outer, name))
                case []:
                    raise ValueError(f"{name} is not a one-line integer constant of this file")
                case values:
                    raise ValueError(f"{name} names {len(values)} one-line integer constants of this file")
    raise ValueError(f"`{ast.unparse(node)}` is not a literal, a name, `<<`, `|`, `+` or `*`")


def cited_numbers(path, where, production):
    """The constants of a Rust file that cite a C name, size or offset, and the problems with those it cannot check; in
    a production file, with its typed numbers no header checks too."""
    citing, constants, problems = [], {}, []
    # The lines of its typed constants' statements, first and last, where a typed number is made as it must be.
    typed_statements = []
    # The first line of the doc comment above the current line, if there is one, and the depth of the brackets of an
    # attribute between them that spans lines.
    doc, attribute = None, 0
    lines = path.read_text(encoding="utf-8").splitlines()
    index = 0
    while index < len(lines):
        lineno, line = index + 1, lines[index]
        index += 1
        brackets = STRING.sub("", line)
        if attribute:
            attribute += brackets.count("[") - brackets.count("]")
            continue
        if doc_line := DOC.match(line):
            doc = doc_line.group(1) if doc is None else doc
            continue
        if ATTRIBUTE.match(line):
            attribute = brackets.count("[") - brackets.count("]")
            continue
        first, doc = doc or "", None
        typed = TYPED_DECLARATION.match(line)
        if typed:
            # rustfmt wraps a typed constant's value onto the next line when the statement is too long for one.
            while not STRING.sub("", line).split("//")[0].rstrip().endswith(";") and index < len(lines):
                line = f"{line} {lines[index].strip()}"
                index += 1
            typed_statements.append((lineno, index))
            # A typed number is no integer another constant can name, so it joins no `constants`.
            integer = TYPED_CONST.match(line)
        elif integer := INTEGER_CONST.match(line):
            constants.setdefault(integer["name"], []).append(integer["value"])
        if not ANY_CONST.match(line):
            continue
        try:
            citation = Citation.of(first)
        except ValueError as error:
            problems.append(f"{where}:{lineno}: {error}")
            continue
        if citation:
            citing.append((citation, integer, f"{where}:{lineno}"))
        elif typed and production:
            problems.append(
                f"{where}:{lineno}: {typed['name']} is a typed number ({typed['wrapper']}) whose doc comment cites no C"
                " name, so no header checks it"
            )
    if production:
        problems += unchecked_typed_numbers(path.read_text(encoding="utf-8"), where, typed_statements)

    numbers = []
    for citation, integer, at in citing:
        if not integer:
            problems.append(
                f"{at}: cites {citation.cited}, but is not a one-line integer constant or a typed one"
                ' (`AttributeType::new(N, "NAME")`)'
            )
            continue
        if citation.is_layout and integer["type"] != "usize":
            problems.append(
                f"{at}: cites {citation.cited}, a size or an offset, but is a {integer['type']}, not a usize"
            )
            continue
        if "c_name" in integer.groupdict() and not integer["name"] == integer["c_name"] == citation.cited:
            problems.append(
                f'{at}: {integer["name"]} cites {citation.cited}, but its C name is "{integer["c_name"]}": a typed'
                " constant's C name is its identifier and the name it cites"
            )
            continue
        try:
            value = evaluate(expression(integer["value"]), constants, (integer["name"],))
        except ValueError as error:
            problems.append(f"{at}: cites {citation.cited}, but its value is not one it can read: {error}")
            continue
        numbers.append(Number(citation, integer["name"], value, at))
    return numbers, problems


def arguments(code, start):
    """How many arguments the call whose `(` is at `start` in `code`, without comments and literals, has."""
    depth, commas, last = 0, 0, ""
    for char in code[start:]:
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
            if depth == 0:
                return 0 if last == "(" else commas + (last != ",")
        elif char == "," and depth == 1:
            commas += 1
        if not char.isspace():
            last = char
    return commas + 1


def as_code(match):
    """A comment as blank lines, a literal as one token, `_`: each keeps the lines it spans."""
    blank = re.sub(r"[^\n]", " ", match[0])
    return blank if match[0].startswith("/") else f"_{blank[1:]}"


def line_of(code, at):
    """The line of `code`'s character `at`, from 1."""
    return code.count("\n", 0, at) + 1


def unchecked_typed_numbers(text, where, typed_statements):
    """What of a production file makes typed numbers no header checks: outside its typed constants' statements, every
    `AttributeType::new` and a `Command::new` of two arguments (std's and tokio's take one); the wrapper's `new` as a
    function value (`Command`'s where the file imports genl's); a rename of a wrapper from genl; a type alias to one."""
    code = NOT_CODE.sub(as_code, text)
    uses = [(tree.start(), tree[0]) for tree in USE_TREE.finditer(code)]
    imports_command = "genl" in where.with_suffix("").parts or any(
        "genl" in tree and re.search(r"\bCommand\b", tree) for _, tree in uses
    )
    found = []
    for call in TYPED_CALL.finditer(code):
        lineno = line_of(code, call.start())
        if any(first <= lineno <= last for first, last in typed_statements):
            continue
        if call["wrapper"] == "Command" and arguments(code, call.end() - 1) < 2:
            continue
        found.append((call.start(), f"{call['wrapper']}::new outside a typed constant, a number no header checks"))
    for value in TYPED_VALUE.finditer(code):
        if value["wrapper"] == "AttributeType" or imports_command:
            found.append(
                (value.start(), f"{value['wrapper']}::new as a function value, whose numbers no header checks")
            )
    for start, tree in uses:
        if "genl" in tree:
            found += [
                (start + m.start(), f"genl's {m['wrapper']} renamed {m['alias']}, whose `new` the check cannot see")
                for m in RENAMED.finditer(tree)
            ]
    found += [
        (m.start(), f"{m['wrapper']} aliased as {m['alias']}, whose `new` the check cannot see")
        for m in TYPE_ALIAS.finditer(code)
    ]
    return [
        f"{where}:{line_of(code, at)}: {what}: make each typed number a constant whose doc comment cites its C name"
        for at, what in sorted(found)
    ]


def keyword_hint(citation, headers):
    """Where a type no header defines is one, but written without the keyword C names it with, or with one."""
    if not citation.is_layout:
        return ""
    name = citation.type.rpartition(" ")[2]
    if citation.keyword:
        found = [f"{h.name} defines {name} as a typedef" for h in headers if name in h.typedefs]
        advice = f"cite it without `{citation.keyword}`"
    else:
        found = [f"{h.name} defines {k} {name}" for h in headers for k in KEYWORDS if f"{k} {name}" in h.tags]
        advice = "cite it with its keyword"
    return f": {', '.join(found)}; {advice}, as C does" if found else ""


def resolve(number, headers):
    """The one header that defines what the number cites, or the problem."""
    citation = number.citation
    defining = [h for h in headers if citation.is_defined_by(h)]
    if not defining:
        return None, (
            f"{number.where}: cites {citation.cited}, but no pinned header defines {citation.subject}"
            f" (header-numbers/default.nix){keyword_hint(citation, headers)}"
        )
    if len(defining) > 1:
        names = ", ".join(h.name for h in defining)
        return None, (
            f"{number.where}: cites {citation.cited}, but {len(defining)} pinned headers define {citation.subject}:"
            f" {names}"
        )
    header = defining[0]
    if citation.tag and not header.is_named_by(citation.tag):
        return None, (
            f"{number.where}: cites {citation.cited} from {citation.tag}, but {header.name} defines {citation.subject}"
        )
    return header, None


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("root", type=Path, help="the repository, whose crates/ is searched")
    parser.add_argument("headers", type=Path, help="the configured headers (JSON)")
    parser.add_argument("test_only", type=Path, help="the names of test-only files and directories (JSON)")
    args = parser.parse_args()
    test_only = json.loads(args.test_only.read_text(encoding="utf-8"))
    headers = [Header(**h) for h in json.loads(args.headers.read_text(encoding="utf-8"))]
    duplicates = [name for name, count in Counter(h.name for h in headers).items() if count > 1]
    if duplicates:
        sys.exit(f"FAIL: headers configured twice: {', '.join(duplicates)}")

    numbers, problems = [], []
    for path in sorted(args.root.glob("crates/**/*.rs")):
        where = path.relative_to(args.root)
        production = where.name not in test_only["files"] and not set(where.parent.parts) & set(test_only["dirs"])
        found, wrong = cited_numbers(path, where, production)
        numbers += found
        problems += wrong

    cited = {h: [] for h in headers}
    for n in numbers:
        header, problem = resolve(n, headers)
        if header:
            cited[header].append(n)
        else:
            problems.append(problem)

    for h, mine in cited.items():
        print(f"{h.name}: {len(mine)} number{'' if len(mine) == 1 else 's'} ({h.path})")
        for n in mine:
            print(f"  {n.label} = {n.value}  {n.where}")
        if not mine:
            problems.append(f"{h.name}: no constant in crates/ cites it")
    if problems:
        print("\n".join(["FAIL", *problems]))
        sys.exit(1)

    cc = os.environ.get("CC", "cc")
    flags = ["-std=gnu11", "-fsyntax-only", "-Wall", "-Wextra", "-Werror"]
    differing = []
    for h, mine in cited.items():
        source = Path(h.name.replace("/", "_")).with_suffix(".c")
        source.write_text(h.source(mine), encoding="utf-8")
        sys.stdout.flush()
        includes = [f"-I{d}" for d in h.includes]
        if subprocess.run([cc, *flags, *includes, str(source)], check=False).returncode != 0:
            differing.append(h.name)
    if differing:
        print(
            f"FAIL: {', '.join(differing)}: the compiler's errors above name each constant that differs from the pinned"
            " header. Fix the Rust constant: a bump of the kernel, batman-adv or wmediumd can change a header's"
            " numbers."
        )
        sys.exit(1)
    print(f"ok: all {len(numbers)} numbers equal the {len(headers)} pinned headers")


if __name__ == "__main__":
    main()
