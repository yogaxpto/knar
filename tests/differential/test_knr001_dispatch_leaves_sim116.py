"""On Python 3.8 and 3.9 KNR001 leaves to Ruff's SIM116 exactly the chains SIM116 reports.

No rule duplicates a Ruff rule: a chain that SIM116 (`if` chain of literal returns -> dict lookup)
reports must not be a KNR001 diagnostic on a 3.8 or 3.9 target. Both tools report on the line of
the `if`. Skipped when `ruff` is not on PATH.
"""

import json
import shutil
import subprocess
from pathlib import Path

import pytest
from differential_harness import source_lines
from knar_cli import REPO_ROOT, run_knar

FIXTURES = REPO_ROOT / "resources/test/fixtures"
FILES = [FIXTURES / "KNR001_py39.py", FIXTURES / "KNR001.py"]
SIM116_MARKER = "# ok: SIM116"


def sim116_lines(path: Path) -> frozenset:
    ruff = shutil.which("ruff")
    if ruff is None:
        pytest.skip("ruff is not on PATH")
    result = subprocess.run(
        [
            ruff,
            "check",
            "--isolated",
            "--select",
            "SIM116",
            "--target-version",
            "py39",
            "--output-format",
            "json",
            str(path),
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    assert result.returncode in (0, 1), result.stderr
    return frozenset(
        d["location"]["row"] for d in json.loads(result.stdout) if d["code"] == "SIM116"
    )


def knar_lines(path: Path) -> frozenset:
    result = run_knar(
        "check", "--output-format", "json", "--target-version", "py39", path.name, cwd=path.parent
    )
    assert result.returncode in (0, 1), result.stderr
    return frozenset(
        d["location"]["row"] for d in json.loads(result.stdout) if d["code"] == "KNR001"
    )


@pytest.mark.parametrize("path", FILES, ids=lambda path: path.name)
def test_no_chain_is_reported_by_both_knar_and_sim116_on_py39(path):
    both = sim116_lines(path) & knar_lines(path)

    assert both == frozenset(), (
        f"{path.name}: reported by KNR001 and SIM116 on lines {sorted(both)}"
    )


def test_every_chain_marked_ok_sim116_in_the_dispatch_fixture_is_reported_by_sim116():
    lines = source_lines(FILES[0].read_text(encoding="utf-8"))
    marked = [
        number + 1
        for number, line in enumerate(lines, start=1)
        if line.lstrip().startswith(SIM116_MARKER)
    ]
    assert marked, f"{FILES[0].name} has no `{SIM116_MARKER}` marker above a chain"
    for line in marked:
        assert lines[line - 1].lstrip().startswith("if "), f"line {line}: {lines[line - 1]!r}"

    assert set(marked) - sim116_lines(FILES[0]) == set()
