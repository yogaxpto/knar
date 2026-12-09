"""End-to-end correctness of KNR001 over Django, pinned in `corpus.toml` (brief check 18).

Skipped unless `KNAR_E2E=1`. Uses the release build of knar: `$KNAR_BIN`, else
`target/release/knar`. One module-scoped fixture runs knar over fresh copies of the corpus once;
each test asserts one check, so a failure names it:

    18.1 test_check_does_not_crash         18.5 test_only_fixable_files_change
    18.2 test_findings_match_snapshot      18.6 test_fix_is_stable
    18.3 test_diff_agrees_with_fix         18.7 test_django_suite_result_is_unchanged
    18.4 test_fixed_files_compile

`KNAR_E2E_UPDATE=1` rewrites `snapshots/<name>.txt` instead of comparing it. 18.7 runs Django's
full test suite twice (several minutes each); `-k 'not django_suite'` leaves it out.
"""

from __future__ import annotations

import difflib
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import warnings
from collections import Counter
from dataclasses import dataclass
from pathlib import Path

import e2e_corpus
import pytest
from knar_cli import REPO_ROOT

pytestmark = pytest.mark.skipif(
    os.environ.get("KNAR_E2E") != "1", reason="end-to-end test: set KNAR_E2E=1 to run it"
)

PROJECT_NAME = "django"
SNAPSHOT = Path(__file__).resolve().parent / "snapshots" / f"{PROJECT_NAME}.txt"
KNAR_TIMEOUT = 600  # seconds per knar run over the whole tree
SUITE_TIMEOUT = 20 * 60  # seconds per run of Django's test suite
# Django's runner hangs when a worker dies (16 workers ran out of memory in a 16 GB container), so
# the worker count is capped; `KNAR_E2E_DJANGO_PARALLEL` overrides it. The whole suite runs anyway.
SUITE_WORKERS = os.environ.get("KNAR_E2E_DJANGO_PARALLEL") or str(min(os.cpu_count() or 1, 8))
# Looked for on stderr only: stdout carries Django's own source (JSON edits, the diff).
CRASH_MARKERS = ("panic", "internal error", "RUST_BACKTRACE")

# Runs in the corpus's interpreters: `parse` or `compile` each path given, print the failures.
CPYTHON_SCRIPT = """
import ast, sys
mode, paths = sys.argv[1], sys.argv[2:]
failed = False
for path in paths:
    with open(path, "rb") as file:
        source = file.read()
    try:
        if mode == "parse":
            ast.parse(source, path)
        else:
            compile(source, path, "exec", dont_inherit=True)
    except (SyntaxError, ValueError) as error:
        failed = True
        print(f"{path}: {type(error).__name__}: {error}")
sys.exit(1 if failed else 0)
"""


# --------------------------------------------------------------------------------------------------
# Helpers


def knar_release_bin() -> Path:
    configured = os.environ.get("KNAR_BIN")
    path = Path(configured) if configured else Path("target/release/knar")
    if not path.is_absolute():
        path = REPO_ROOT / path
    if not path.is_file():
        pytest.fail(
            f"the knar binary {path} does not exist: build it with "
            "`cargo build --release -p knar`, or set KNAR_BIN to an existing binary"
        )
    return path


def interpreter(version: str) -> str:
    found = shutil.which(f"python{version}")
    if found is None:
        pytest.fail(f"python{version} is not on PATH: the e2e test compiles the fixes with it")
    return found


def run(args: list[str], cwd: Path, *, timeout: int = KNAR_TIMEOUT, **kwargs):
    return subprocess.run(
        args,
        cwd=cwd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=timeout,
        check=False,
        **kwargs,
    )


Entry = tuple  # ("dir", mode) | ("file", mode, sha256) | ("link", target)


def tree_state(root: Path) -> dict[str, Entry]:
    """Every path under `root` (relative, `/`-separated) with its kind, mode and content digest.

    A top-level `.git` (the cached checkout's) is left out.
    """
    state: dict[str, Entry] = {}
    for directory, dirnames, filenames in os.walk(root):
        if Path(directory) == root and ".git" in dirnames:
            dirnames.remove(".git")
        for name in dirnames + filenames:
            path = Path(directory, name)
            relative = path.relative_to(root).as_posix()
            info = path.lstat()
            if stat.S_ISLNK(info.st_mode):
                state[relative] = ("link", os.readlink(path))
            elif stat.S_ISDIR(info.st_mode):
                state[relative] = ("dir", stat.S_IMODE(info.st_mode))
            else:
                digest = hashlib.sha256(path.read_bytes()).hexdigest()
                state[relative] = ("file", stat.S_IMODE(info.st_mode), digest)
    return state


def differing(left: dict[str, Entry], right: dict[str, Entry]) -> set[str]:
    return {path for path in left.keys() | right.keys() if left.get(path) != right.get(path)}


def listing(paths, limit: int = 20) -> str:
    ordered = sorted(paths)
    shown = "\n".join(f"  {path}" for path in ordered[:limit])
    more = f"\n  ... and {len(ordered) - limit} more" if len(ordered) > limit else ""
    return shown + more


def applicability(finding: dict) -> str:
    return finding["fix"]["applicability"] if finding["fix"] else "none"


def line_endings(data: bytes) -> set[str]:
    kinds = set()
    crlf = data.count(b"\r\n")
    if crlf:
        kinds.add("crlf")
    if data.count(b"\n") > crlf:
        kinds.add("lf")
    if data.count(b"\r") > crlf:
        kinds.add("cr")
    return kinds


def cpython_failures(python: str, mode: str, root: Path, paths) -> str:
    """The `mode` (`parse` or `compile`) failures of `python` over `paths` (relative to `root`)."""
    paths = sorted(paths)
    if not paths:
        return ""
    result = run([python, "-I", "-c", CPYTHON_SCRIPT, mode, *paths], cwd=root)
    if result.returncode not in (0, 1):
        pytest.fail(f"{python} failed to run the {mode} check:\n{result.stderr}")
    return result.stdout


def knar_output(result: subprocess.CompletedProcess) -> str:
    return f"exit {result.returncode}\n--- stderr ---\n{result.stderr}"


# --------------------------------------------------------------------------------------------------
# The knar runs, once per module


@dataclass(repr=False)  # the tree states are far too long to print in a failure
class KnarRuns:
    project: e2e_corpus.Project
    checkout: Path
    corpus_state: dict[str, Entry]
    check: subprocess.CompletedProcess  # `check --output-format json .` on a fresh copy
    findings: list[dict]
    diff: subprocess.CompletedProcess  # `check --diff .` on the same copy
    after_diff_state: dict[str, Entry]
    applied: subprocess.CompletedProcess  # `git apply -p0` of the `--diff` output to that copy
    applied_state: dict[str, Entry]
    fix: subprocess.CompletedProcess  # `check --fix .` on a second fresh copy
    fixed_root: Path
    fixed_state: dict[str, Entry]
    post_check: subprocess.CompletedProcess  # `check --output-format json .` after the fix
    post_findings: list[dict]
    fix_again: subprocess.CompletedProcess  # a second `check --fix .`
    fixed_again_state: dict[str, Entry]

    @property
    def changed(self) -> set[str]:
        return differing(self.corpus_state, self.fixed_state)


def parse_findings(result: subprocess.CompletedProcess, what: str) -> list[dict]:
    try:
        return json.loads(result.stdout)
    except ValueError as error:
        pytest.fail(f"{what} printed no JSON ({error}):\n{knar_output(result)}")


@pytest.fixture(scope="module")
def knar_runs(tmp_path_factory: pytest.TempPathFactory) -> KnarRuns:
    knar = str(knar_release_bin())
    project = e2e_corpus.project(PROJECT_NAME)
    checkout = e2e_corpus.ensure_checkout(project)
    corpus_state = tree_state(checkout)
    work = tmp_path_factory.mktemp("e2e")

    checked_root = e2e_corpus.fresh_copy(checkout, work / "checked")
    check = run([knar, "check", "--output-format", "json", "."], cwd=checked_root)
    findings = parse_findings(check, "`knar check --output-format json`")
    diff = run([knar, "check", "--diff", "."], cwd=checked_root)
    after_diff_state = tree_state(checked_root)
    # A ceiling keeps git from finding a repository above the copy: `git apply` acts on cwd only.
    applied = run(
        ["git", "apply", "-p0", "-"],
        cwd=checked_root,
        input=diff.stdout,
        env={**os.environ, "GIT_CEILING_DIRECTORIES": str(checked_root.parent)},
    )
    applied_state = tree_state(checked_root)

    fixed_root = e2e_corpus.fresh_copy(checkout, work / "fixed")
    fix = run([knar, "check", "--fix", "."], cwd=fixed_root)
    fixed_state = tree_state(fixed_root)
    post_check = run([knar, "check", "--output-format", "json", "."], cwd=fixed_root)
    post_findings = parse_findings(post_check, "`knar check --output-format json` after `--fix`")
    fix_again = run([knar, "check", "--fix", "."], cwd=fixed_root)
    fixed_again_state = tree_state(fixed_root)

    return KnarRuns(
        project=project,
        checkout=checkout,
        corpus_state=corpus_state,
        check=check,
        findings=findings,
        diff=diff,
        after_diff_state=after_diff_state,
        applied=applied,
        applied_state=applied_state,
        fix=fix,
        fixed_root=fixed_root,
        fixed_state=fixed_state,
        post_check=post_check,
        post_findings=post_findings,
        fix_again=fix_again,
        fixed_again_state=fixed_again_state,
    )


# --------------------------------------------------------------------------------------------------
# 18.1 to 18.6


def test_check_does_not_crash(knar_runs: KnarRuns) -> None:
    """18.1: exit 0 or 1, no panic or internal error, no syntax error on a file CPython parses."""
    runs = {
        "check": knar_runs.check,
        "check --diff": knar_runs.diff,
        "check --fix": knar_runs.fix,
        "check after --fix": knar_runs.post_check,
        "second check --fix": knar_runs.fix_again,
    }
    for name, result in runs.items():
        assert result.returncode in (0, 1), f"`knar {name}` crashed:\n{knar_output(result)}"
        markers = [marker for marker in CRASH_MARKERS if marker in result.stderr]
        assert not markers, f"`knar {name}` printed {markers}:\n{knar_output(result)}"

    syntax_errors = {f["filename"]: f for f in knar_runs.findings if f["code"] is None}
    project = knar_runs.project
    for version in (project.requires_python, "3.14"):
        rejected = cpython_failures(
            interpreter(version), "parse", knar_runs.checkout, syntax_errors
        )
        parsed = [path for path in syntax_errors if f"{path}:" not in rejected]
        assert not parsed, (
            f"knar reports a syntax error on files python{version} parses:\n"
            + "\n".join(
                f"  {path}:{syntax_errors[path]['location']['row']}:"
                f"{syntax_errors[path]['location']['column']}: {syntax_errors[path]['message']}"
                for path in parsed
            )
        )


def snapshot_text(runs: KnarRuns) -> tuple[str, int]:
    findings = sorted(
        (f["filename"], f["location"]["row"], f["location"]["column"], applicability(f))
        for f in runs.findings
        if f["code"] == "KNR001"
    )
    project = runs.project
    header = (
        f"# KNR001 findings on {project.name} {project.tag} ({project.url}) at {project.commit}\n"
        "# path:row:column applicability; rewrite with KNAR_E2E=1 KNAR_E2E_UPDATE=1\n"
    )
    body = "".join(f"{path}:{row}:{column} {kind}\n" for path, row, column, kind in findings)
    return header + body, len(findings)


def test_findings_match_snapshot(knar_runs: KnarRuns) -> None:
    """18.2: the sorted KNR001 findings match the committed, non-empty snapshot."""
    actual, count = snapshot_text(knar_runs)
    assert count > 0, "KNR001 finds nothing on the corpus: it does not exercise the rule"
    if os.environ.get("KNAR_E2E_UPDATE") == "1":
        SNAPSHOT.parent.mkdir(parents=True, exist_ok=True)
        SNAPSHOT.write_text(actual, encoding="utf-8", newline="\n")
        warnings.warn(
            f"KNAR_E2E_UPDATE=1: rewrote {SNAPSHOT} ({count} findings); review it", stacklevel=1
        )
        return
    if not SNAPSHOT.is_file():
        pytest.fail(f"{SNAPSHOT} is missing: create it with KNAR_E2E=1 KNAR_E2E_UPDATE=1")
    expected = SNAPSHOT.read_text(encoding="utf-8")
    if actual != expected:
        diff = difflib.unified_diff(
            expected.splitlines(keepends=True),
            actual.splitlines(keepends=True),
            fromfile=f"{SNAPSHOT.name} (committed)",
            tofile=f"{SNAPSHOT.name} (knar now)",
        )
        pytest.fail(
            "the KNR001 findings differ from the snapshot "
            "(review, then accept with KNAR_E2E_UPDATE=1):\n" + "".join(diff),
            pytrace=False,
        )


def test_diff_agrees_with_fix(knar_runs: KnarRuns) -> None:
    """18.3: `--diff` writes nothing, and its diff applied to the corpus gives the `--fix` tree."""
    diff = knar_runs.diff
    assert diff.returncode != 2 and "error:" not in diff.stderr, knar_output(diff)

    written = differing(knar_runs.corpus_state, knar_runs.after_diff_state)
    assert not written, f"`knar check --diff` wrote files:\n{listing(written)}"

    headers = {line[4:] for line in diff.stdout.splitlines() if line.startswith("+++ ")}
    old_headers = {line[4:] for line in diff.stdout.splitlines() if line.startswith("--- ")}
    assert headers == old_headers, "the `---` and `+++` headers of the diff name different files"
    changed = knar_runs.changed
    assert headers, "`knar check --diff` printed no diff"
    assert headers == changed, (
        f"named in the diff but not changed by --fix:\n{listing(headers - changed)}\n"
        f"changed by --fix but not in the diff:\n{listing(changed - headers)}"
    )

    applied = knar_runs.applied
    assert applied.returncode == 0, f"the --diff output does not apply:\n{applied.stderr}"
    mismatched = differing(knar_runs.applied_state, knar_runs.fixed_state)
    assert not mismatched, (
        f"the --diff output applied to the corpus differs from the --fix tree:\n"
        f"{listing(mismatched)}"
    )


def test_fixed_files_compile(knar_runs: KnarRuns) -> None:
    """18.4: every file `--fix` changed compiles on the minimum Python and on 3.14."""
    fix = knar_runs.fix
    assert fix.returncode != 2, knar_output(fix)
    assert "error:" not in fix.stderr, knar_output(fix)
    changed = knar_runs.changed
    assert changed, "`knar check --fix` changed nothing"
    for version in (knar_runs.project.requires_python, "3.14"):
        failures = cpython_failures(interpreter(version), "compile", knar_runs.fixed_root, changed)
        assert not failures, f"fixed files python{version} does not compile:\n{failures}"


def test_only_fixable_files_change(knar_runs: KnarRuns) -> None:
    """18.5: only files with a safe fix change; modes and line endings are kept."""
    fixable = {
        f["filename"] for f in knar_runs.findings if f["code"] and applicability(f) == "safe"
    }
    changed = knar_runs.changed
    unexpected = changed - fixable
    assert not unexpected, f"--fix changed files without a fixable finding:\n{listing(unexpected)}"

    for path in sorted(changed):
        before, after = knar_runs.corpus_state[path], knar_runs.fixed_state[path]
        assert after[:2] == before[:2], f"{path}: kind or mode changed from {before} to {after}"
        original = (knar_runs.checkout / path).read_bytes()
        fixed = (knar_runs.fixed_root / path).read_bytes()
        added = line_endings(fixed) - line_endings(original)
        assert not added, f"{path}: --fix introduced {added} line endings"


def test_fix_is_stable(knar_runs: KnarRuns) -> None:
    """18.6: a second `--fix` changes nothing; a check after the fix reports the unfixed findings."""
    again = knar_runs.fix_again
    assert again.returncode != 2, knar_output(again)
    moved = differing(knar_runs.fixed_state, knar_runs.fixed_again_state)
    assert not moved, f"a second --fix changed files:\n{listing(moved)}"

    def key(f: dict) -> tuple:
        return (f["filename"], f["code"], f["message"], applicability(f))

    expected = Counter(key(f) for f in knar_runs.findings if applicability(f) != "safe")
    actual = Counter(key(f) for f in knar_runs.post_findings)
    assert actual == expected, (
        f"after --fix, missing: {sorted((expected - actual).elements())}\n"
        f"after --fix, new: {sorted((actual - expected).elements())}"
    )


# --------------------------------------------------------------------------------------------------
# 18.7


@dataclass(frozen=True)
class SuiteResult:
    returncode: int
    ran: int | None
    status: str | None
    problems: tuple[str, ...]


def run_django_suite(tree: Path) -> tuple[SuiteResult, str]:
    env = {**os.environ, "PYTHONPATH": str(tree), "PYTHONDONTWRITEBYTECODE": "1"}
    try:
        result = run(
            [sys.executable, "runtests.py", "--parallel", SUITE_WORKERS, "--noinput"],
            cwd=tree / "tests",
            timeout=SUITE_TIMEOUT,
            env=env,
        )
    except subprocess.TimeoutExpired:
        pytest.fail(f"Django's test suite in {tree} ran past {SUITE_TIMEOUT} s")
    output = result.stdout + result.stderr
    ran = re.findall(r"^Ran (\d+) tests? in ", output, re.MULTILINE)
    statuses = re.findall(r"^(?:OK|FAILED)(?: \(.*\))?$", output, re.MULTILINE)
    problems = re.findall(r"^(?:FAIL|ERROR|UNEXPECTED SUCCESS): .*$", output, re.MULTILINE)
    return (
        SuiteResult(
            returncode=result.returncode,
            ran=int(ran[-1]) if ran else None,
            status=statuses[-1] if statuses else None,
            problems=tuple(sorted(problems)),
        ),
        output,
    )


def test_django_suite_result_is_unchanged(
    knar_runs: KnarRuns, tmp_path_factory: pytest.TempPathFactory
) -> None:
    """18.7: Django's full suite gives the same result on the fixed tree as on the untouched one."""
    probe = run([sys.executable, "-c", "import asgiref, sqlparse"], cwd=REPO_ROOT)
    if probe.returncode != 0:
        pytest.fail(
            f"Django's test requirements are not installed for {sys.executable}: run\n"
            f"  python tests/e2e/e2e_corpus.py requirements | "
            f"{sys.executable} -m pip install -r /dev/stdin"
        )
    untouched = e2e_corpus.fresh_copy(
        knar_runs.checkout, tmp_path_factory.mktemp("suite") / "untouched"
    )
    before, before_output = run_django_suite(untouched)
    after, after_output = run_django_suite(knar_runs.fixed_root)

    assert before.ran is not None and before.ran > 10_000, (
        f"the untouched suite ran {before.ran} tests, too few for the comparison to mean "
        f"anything:\n{before_output[-3000:]}"
    )
    assert after == before, (
        f"Django's suite differs after --fix.\nuntouched: {before}\nfixed:     {after}\n"
        f"--- fixed tree output (tail) ---\n{after_output[-5000:]}"
    )
