# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check public-api-foreign (#976): no foreign type in a crate's public API but those its allow-list names.

A crate's public API is what its rustdoc JSON (`cargo rustdoc -p CRATE --lib -- -Z unstable-options --output-format
json`) makes reachable from its root: public modules and re-exports, the items they hold, structs' public fields,
enums' variants and their fields, traits with their items and implementations, and every impl of a reachable type
that is neither synthetic (auto traits) nor blanket. A type or trait is foreign when its crate is neither std's
(`std`, `core`, `alloc`, `proc_macro`, `test`), the crate itself nor Skein's (`skein_*`); a re-export of a foreign
item is foreign too.

An item is named by its public path without the crate (`batman::INACTIVE`, `Connection::handle`), a variant's fields
by the variant (`NetlinkError::Refused`), a trait impl as a whole, by its trait's and its type's last segments
(`impl From for NetlinkError`). A foreign path is where rustdoc says the type is defined (`nix::errno::consts::Errno`).

A trait's supertrait or where-clause that names an ID rustdoc describes nowhere is a private local trait rustdoc
stripped (a seal): `paths` holds every external item the JSON refers to. The report lists each. The check fails on:
- a rustdoc JSON format it does not read (FORMAT_VERSIONS; the toolchain pins one, ADR-074);
- such an ID anywhere else;
- an item that names a foreign path its allow-list does not allow there;
- an allow-list entry that allows nothing, so the list never outgrows the API.

Usage: public-api-foreign.py <name> <rustdoc.json> <allowed.json>: the name its report starts with, the JSON rustdoc
wrote, and the allow-list, a list of {type, items?, reason} (allowed.nix): the foreign path, and the items it is
allowed at, or every item when it has none.
"""

import argparse
import json
import sys
from pathlib import Path

# The rustdoc JSON formats the walker reads (rustdoc-types' FORMAT_VERSION). A toolchain that writes another fails the
# check until the walk below is checked against the format's changelog and the version added.
FORMAT_VERSIONS = {61}
STD = {"std", "core", "alloc", "proc_macro", "test"}
# An item's own visibility, or an impl's or a trait's item's, which has none of its own.
PUBLIC = {"public", "default"}


def join(prefix, name):
    return f"{prefix}::{name}" if prefix else name


class Api:
    """The foreign paths a crate's public API names, by item, from its rustdoc JSON."""

    def __init__(self, doc):
        self.index, self.paths, self.externals = doc["index"], doc["paths"], doc["external_crates"]
        self.found = {}
        # The bounds whose trait rustdoc stripped, a private one (a seal), by item; and the IDs it describes nowhere.
        self.stripped = {}
        self.problems = []
        self.seen = set()
        self.members(self.index[str(doc["root"])]["inner"]["module"], "")

    def foreign(self, id_, written, label, bound):
        """The path of the item `id_`, written `written` in `label`, if its crate is foreign, else None. An ID in
        neither of rustdoc's maps is a private local trait rustdoc stripped if it is a trait's bound (`bound`), where a
        seal sits: `paths` holds every external item the JSON refers to. Anywhere else it is a problem."""
        summary = self.paths.get(str(id_))
        item = self.index.get(str(id_))
        if summary is None and item is None:
            if bound:
                self.stripped.setdefault(label, set()).add(written)
            else:
                self.problems.append(f"{label} names an item rustdoc does not describe, written {written}")
            return None
        crate = summary["crate_id"] if summary else item["crate_id"]
        if crate == 0:
            return None
        name = self.externals[str(crate)]["name"]
        if name in STD or name.startswith("skein_"):
            return None
        return "::".join(summary["path"]) if summary else f"{name}::{written}"

    def refs(self, node, label, bound=False):
        """Every foreign path `node`, a type, a bound, a signature or an impl, names, as `label`'s; `bound` if it is a
        trait's supertraits or where-clauses."""
        if isinstance(node, dict):
            if {"id", "path", "args"} <= node.keys() and (path := self.foreign(node["id"], node["path"], label, bound)):
                self.found.setdefault(label, set()).add(path)
            for value in node.values():
                self.refs(value, label, bound)
        elif isinstance(node, list):
            for value in node:
                self.refs(value, label, bound)

    def members(self, module, prefix):
        """A module's public items, or a glob re-export's, under `prefix`."""
        for child in module["items"]:
            item = self.index.get(str(child))
            if item is None:
                continue
            if "use" in item["inner"]:
                if item["visibility"] == "public":
                    self.reexport(item["inner"]["use"], prefix)
            else:
                self.visit(child, join(prefix, item["name"]))

    def reexport(self, use, prefix):
        target = use["id"]
        if target is None:
            return
        label = join(prefix, use["name"])
        if path := self.foreign(target, use["source"], label, bound=False):
            self.found.setdefault(label, set()).add(path)
        elif use["is_glob"]:
            self.members(self.index[str(target)]["inner"]["module"], prefix)
        else:
            self.visit(target, join(prefix, use["name"]))

    def visit(self, id_, label):
        key = str(id_)
        item = self.index.get(key)
        if key in self.seen or item is None or item["crate_id"] != 0:
            return
        # A restricted visibility is an object (with --document-private-items), not a string.
        if not isinstance(item["visibility"], str) or item["visibility"] not in PUBLIC:
            return
        self.seen.add(key)
        ((kind, inner),) = item["inner"].items()
        match kind:
            case "module":
                self.members(inner, label)
            case "struct" | "union" | "enum":
                for field in fields(inner.get("kind")) + inner.get("fields", []):
                    self.visit(field, join(label, self.index[str(field)]["name"]))
                for variant in inner.get("variants", []):
                    self.visit(variant, join(label, self.index[str(variant)]["name"]))
                self.refs(inner["generics"], label)
                for impl in inner["impls"]:
                    self.impl(impl, label)
            case "variant":
                for field in fields(inner["kind"]):
                    self.refs(self.index[str(field)]["inner"], label)
            case "trait":
                self.refs(inner["generics"]["params"], label)
                self.refs([inner["bounds"], inner["generics"]["where_predicates"]], label, bound=True)
                for member in inner["items"]:
                    self.refs(self.index[str(member)]["inner"], join(label, self.index[str(member)]["name"]))
                for impl in inner["implementations"]:
                    self.impl(impl, label)
            case _:
                self.refs(inner, label)

    def impl(self, id_, owner):
        """An impl of the type or trait `owner`: an inherent one's public items each on its own, a trait impl whole."""
        key = str(id_)
        if key in self.seen or key not in self.index:
            return
        self.seen.add(key)
        impl = self.index[key]["inner"]["impl"]
        if impl["is_synthetic"] or impl["blanket_impl"] is not None:
            return
        members = [self.index[str(member)] for member in impl["items"]]
        if impl["trait"] is None:
            self.refs(impl["generics"], owner)
            for member in members:
                if member["visibility"] == "public":
                    self.refs(member["inner"], join(owner, member["name"]))
            return
        label = f"impl {last(impl['trait']['path'])} for {written(impl['for'])}"
        self.refs([impl["trait"], impl["generics"], impl["for"], *(member["inner"] for member in members)], label)


def fields(kind):
    """The field IDs of a struct's or a variant's kind: none of a unit one, a tuple's that rustdoc kept."""
    if not isinstance(kind, dict):
        return []
    if "tuple" in kind:
        return [field for field in kind["tuple"] if field is not None]
    return (kind.get("plain") or kind.get("struct") or {"fields": []})["fields"]


def last(path):
    return path.rsplit("::", 1)[-1]


def written(type_):
    """A type as an impl's label writes it: a path's last segment, a generic's or a primitive's name."""
    match type_:
        case {"resolved_path": {"path": path}}:
            return last(path)
        case {"generic": name} | {"primitive": name}:
            return name
        case {"borrowed_ref": {"type": inner}}:
            return f"&{written(inner)}"
    return "…"


def check(name, api, allowed):
    """The problems of `api` against `allowed`; prints every foreign path it names, allowed or not, and every bound
    whose trait it took for a stripped local one."""
    used = set()
    problems = [f"{name}: {problem}" for problem in api.problems]
    for label, written in sorted((label, written) for label, bounds in api.stripped.items() for written in bounds):
        print(f"  {label}: {written}, a stripped local bound")
    for label, path in sorted((label, path) for label, paths in api.found.items() for path in paths):
        entries = [
            (i, label if "items" in entry else None)
            for i, entry in enumerate(allowed)
            if entry["type"] == path and ("items" not in entry or label in entry["items"])
        ]
        print(f"  {label}: {path}{'' if entries else '  NOT ALLOWED'}")
        used.update(entries)
        if not entries:
            problems.append(f"{name}: {label} names {path}, which its allow-list does not allow there (allowed.nix)")
    for i, entry in enumerate(allowed):
        for item in entry.get("items", [None]):
            if (i, item) not in used:
                at = f" at {item}" if item else ""
                problems.append(
                    f"{name}: its allow-list allows {entry['type']}{at}, which no public item names: drop it"
                )
    return problems


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("name", help="what the report names: the crate and its features")
    parser.add_argument("rustdoc", type=Path, help="the crate's rustdoc JSON")
    parser.add_argument("allowed", type=Path, help="the crate's allow-list (JSON)")
    args = parser.parse_args()
    doc = json.loads(args.rustdoc.read_text(encoding="utf-8"))
    if doc["format_version"] not in FORMAT_VERSIONS:
        sys.exit(
            f"FAIL: {args.name}: rustdoc JSON format {doc['format_version']}, which this check does not read (it reads"
            f" {sorted(FORMAT_VERSIONS)}): check the walk against rustdoc-types' changelog, then add it"
        )
    print(f"{args.name}: the foreign paths its public API names")
    problems = check(args.name, Api(doc), json.loads(args.allowed.read_text(encoding="utf-8")))
    if problems:
        print("\n".join(["FAIL", *problems]))
        sys.exit(1)
    print(f"ok: {args.name} names no foreign path but its allow-list's")


if __name__ == "__main__":
    main()
