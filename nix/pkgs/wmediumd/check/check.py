# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Unit test of Skein's wmediumd rate model (S2.19, ADR-087): the C code (rates-check, linked with the patched
rates.o and per.o) must give the vectors of tools/wifi-rates-reference. Durations and receive rates exactly, error
probabilities to rounding.

Usage: check.py RATES_CHECK VECTORS_JSON
"""

import json
import math
import subprocess
import sys

REL_TOL = 1e-9
ABS_TOL = 1e-12


def describe(case):
    return f"idx {case['idx']} flags {case['flags']:#x} freq {case['freq']} len {case['len']} snr {case['snr']}"


def main(binary, vectors_file):
    with open(vectors_file) as f:
        vectors = json.load(f)
    stdin = "".join(f"{c['idx']} {c['flags']} {c['freq']} {c['len']} {c['snr']!r}\n" for c in vectors)
    lines = subprocess.run([binary], input=stdin, capture_output=True, text=True, check=True).stdout.splitlines()
    assert len(lines) == len(vectors), f"{len(lines)} results for {len(vectors)} cases"

    failures = []
    for case, line in zip(vectors, lines, strict=True):
        fields = line.split()
        if (fields[0] == "1") != case["valid"]:
            failures.append(f"{describe(case)}: valid {fields[0]}, expected {case['valid']}")
            continue
        if not case["valid"]:
            continue
        duration, rx_index, error_prob = int(fields[1]), int(fields[2]), float(fields[3])
        if duration != case["duration"]:
            failures.append(f"{describe(case)}: duration {duration} us, expected {case['duration']}")
        if rx_index != case["rx_index"]:
            failures.append(f"{describe(case)}: rx index {rx_index}, expected {case['rx_index']}")
        if not math.isclose(error_prob, case["error_prob"], rel_tol=REL_TOL, abs_tol=ABS_TOL):
            failures.append(f"{describe(case)}: error prob {error_prob!r}, expected {case['error_prob']!r}")

    valid = sum(c["valid"] for c in vectors)
    print(f"rates-check: {len(vectors)} cases ({valid} valid rates), {len(failures)} failures")
    for failure in failures[:40]:
        print(f"FAIL {failure}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
