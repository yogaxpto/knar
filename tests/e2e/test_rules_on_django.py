"""End-to-end correctness of KNR001 and KNR002 over Django, pinned in `corpus.toml`.

Skipped unless `KNAR_E2E=1`. Uses the release build of knar: `$KNAR_BIN`, else
`target/release/knar`. One module-scoped fixture runs knar over fresh copies of the corpus once:
the safe-fixed tree (`--fix`) and the unsafe-fixed tree (`--fix --unsafe-fixes`), each with its
`--diff`, a check after the fix and a second fix. Each test asserts one check, so a failure names it:

    18.1 test_check_does_not_crash         18.5 test_only_fixable_files_change
    18.2 test_findings_match_snapshot      18.6 test_fix_is_stable
    18.3 test_diff_agrees_with_fix         18.7 test_django_suite_result_is_unchanged
    18.4 test_fixed_files_compile          18.7 test_django_suite_result_on_the_unsafe_fixed_tree

18.1 to 18.6 hold for both fixed trees. 18.7 runs Django's full test suite on the untouched tree
(once, shared by both tests) and on the safe-fixed tree, which must give the same result. The
unsafe-fixed tree may change behaviour (that is why a fix is Unsafe): a different result there is
an expected failure naming the differing tests, never a failed job. `KNAR_E2E_UPDATE=1` rewrites
`snapshots/<name>.txt` instead of comparing it. The suite runs take several minutes each;
`-k 'not django_suite'` leaves them out.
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

RULES = ("KNR001", "KNR002")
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
class FixRun:
    """`--diff` and `--fix` over fresh copies of the corpus, with the same fix flags."""

    flags: tuple[str, ...]  # `()` for the safe fixes, `("--unsafe-fixes",)` for all of them
    diff: subprocess.CompletedProcess  # `check --diff [flags] .` on a fresh copy
    after_diff_state: dict[str, Entry]
    applied: subprocess.CompletedProcess  # `git apply -p0` of the `--diff` output to that copy
    applied_state: dict[str, Entry]
    fix: subprocess.CompletedProcess  # `check --fix [flags] .` on a second fresh copy
    fixed_root: Path
    fixed_state: dict[str, Entry]
    changed: set[str]  # the files `--fix` changed, relative to the corpus
    post_check: subprocess.CompletedProcess  # `check --output-format json .` after the fix
    post_findings: list[dict]
    fix_again: subprocess.CompletedProcess  # a second `check --fix [flags] .`
    fixed_again_state: dict[str, Entry]

    def command(self, name: str) -> str:
        """`name` (`check --diff`, `check --fix`) with this run's flags, as it is typed."""
        return " ".join((name, *self.flags))


@dataclass(repr=False)
class KnarRuns:
    project: e2e_corpus.Project
    checkout: Path
    corpus_state: dict[str, Entry]
    check: subprocess.CompletedProcess  # `check --output-format json .` on a fresh copy
    findings: list[dict]
    safe: FixRun
    unsafe: FixRun

    @property
    def fix_runs(self) -> tuple[FixRun, FixRun]:
        return (self.safe, self.unsafe)


def parse_findings(result: subprocess.CompletedProcess, what: str) -> list[dict]:
    try:
        return json.loads(result.stdout)
    except ValueError as error:
        pytest.fail(f"{what} printed no JSON ({error}):\n{knar_output(result)}")


def fix_run(
    knar: str, checkout: Path, corpus_state: dict[str, Entry], work: Path, flags: tuple[str, ...]
) -> FixRun:
    name = "unsafe" if flags else "safe"
    diff_root = e2e_corpus.fresh_copy(checkout, work / f"{name}-diff")
    diff = run([knar, "check", "--diff", *flags, "."], cwd=diff_root)
    after_diff_state = tree_state(diff_root)
    # A ceiling keeps git from finding a repository above the copy: `git apply` acts on cwd only.
    applied = run(
        ["git", "apply", "-p0", "-"],
        cwd=diff_root,
        input=diff.stdout,
        env={**os.environ, "GIT_CEILING_DIRECTORIES": str(diff_root.parent)},
    )
    applied_state = tree_state(diff_root)

    fixed_root = e2e_corpus.fresh_copy(checkout, work / f"{name}-fixed")
    fix = run([knar, "check", "--fix", *flags, "."], cwd=fixed_root)
    fixed_state = tree_state(fixed_root)
    post_check = run([knar, "check", "--output-format", "json", "."], cwd=fixed_root)
    post_findings = parse_findings(
        post_check, f"`knar check --output-format json` after `--fix {' '.join(flags)}`"
    )
    fix_again = run([knar, "check", "--fix", *flags, "."], cwd=fixed_root)
    fixed_again_state = tree_state(fixed_root)

    return FixRun(
        flags=flags,
        diff=diff,
        after_diff_state=after_diff_state,
        applied=applied,
        applied_state=applied_state,
        fix=fix,
        fixed_root=fixed_root,
        fixed_state=fixed_state,
        changed=differing(corpus_state, fixed_state),
        post_check=post_check,
        post_findings=post_findings,
        fix_again=fix_again,
        fixed_again_state=fixed_again_state,
    )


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

    return KnarRuns(
        project=project,
        checkout=checkout,
        corpus_state=corpus_state,
        check=check,
        findings=findings,
        safe=fix_run(knar, checkout, corpus_state, work, ()),
        unsafe=fix_run(knar, checkout, corpus_state, work, ("--unsafe-fixes",)),
    )


# --------------------------------------------------------------------------------------------------
# 18.1 to 18.6


def test_check_does_not_crash(knar_runs: KnarRuns) -> None:
    """18.1: exit 0 or 1, no panic or internal error, no syntax error on a file CPython parses."""
    runs = {"check": knar_runs.check}
    for fixes in knar_runs.fix_runs:
        runs |= {
            fixes.command("check --diff"): fixes.diff,
            fixes.command("check --fix"): fixes.fix,
            f"check after {fixes.command('--fix')}": fixes.post_check,
            f"second {fixes.command('check --fix')}": fixes.fix_again,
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


def snapshot_text(runs: KnarRuns) -> tuple[str, Counter]:
    findings = sorted(
        (f["filename"], f["location"]["row"], f["location"]["column"], f["code"], applicability(f))
        for f in runs.findings
        if f["code"] in RULES
    )
    project = runs.project
    header = (
        f"# knar findings ({', '.join(RULES)}) on {project.name} {project.tag} ({project.url}) "
        f"at {project.commit}\n"
        "# path:row:column code applicability; rewrite with KNAR_E2E=1 KNAR_E2E_UPDATE=1\n"
    )
    body = "".join(
        f"{path}:{row}:{column} {code} {kind}\n" for path, row, column, code, kind in findings
    )
    return header + body, Counter(code for _, _, _, code, _ in findings)


def test_findings_match_snapshot(knar_runs: KnarRuns) -> None:
    """18.2: the sorted KNR001 and KNR002 findings match the committed snapshot, none empty."""
    actual, counts = snapshot_text(knar_runs)
    for code in RULES:
        assert counts[code] > 0, (
            f"{code} finds nothing on the corpus: it does not exercise the rule"
        )
    count = sum(counts.values())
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
            f"the {' and '.join(RULES)} findings differ from the snapshot "
            "(review, then accept with KNAR_E2E_UPDATE=1):\n" + "".join(diff),
            pytrace=False,
        )


def test_diff_agrees_with_fix(knar_runs: KnarRuns) -> None:
    """18.3: `--diff` writes nothing, and its diff applied to the corpus gives the `--fix` tree.

    Both with the safe fixes only and with `--unsafe-fixes`.
    """
    for fixes in knar_runs.fix_runs:
        command = fixes.command("check --diff")
        diff = fixes.diff
        assert diff.returncode != 2 and "error:" not in diff.stderr, knar_output(diff)

        written = differing(knar_runs.corpus_state, fixes.after_diff_state)
        assert not written, f"`knar {command}` wrote files:\n{listing(written)}"

        headers = {line[4:] for line in diff.stdout.splitlines() if line.startswith("+++ ")}
        old_headers = {line[4:] for line in diff.stdout.splitlines() if line.startswith("--- ")}
        assert headers == old_headers, (
            f"`knar {command}`: the `---` and `+++` headers of the diff name different files"
        )
        changed = fixes.changed
        assert headers, f"`knar {command}` printed no diff"
        assert headers == changed, (
            f"`knar {command}`: named in the diff but not changed by "
            f"--fix:\n{listing(headers - changed)}\n"
            f"changed by --fix but not in the diff:\n{listing(changed - headers)}"
        )

        applied = fixes.applied
        assert applied.returncode == 0, f"the `{command}` output does not apply:\n{applied.stderr}"
        mismatched = differing(fixes.applied_state, fixes.fixed_state)
        assert not mismatched, (
            f"the `{command}` output applied to the corpus differs from the "
            f"`{fixes.command('check --fix')}` tree:\n{listing(mismatched)}"
        )


def test_fixed_files_compile(knar_runs: KnarRuns) -> None:
    """18.4: every file `--fix` changed compiles on the minimum Python and on 3.14.

    Both with the safe fixes only and with `--unsafe-fixes`.
    """
    for fixes in knar_runs.fix_runs:
        command = fixes.command("check --fix")
        assert fixes.fix.returncode != 2, knar_output(fixes.fix)
        assert "error:" not in fixes.fix.stderr, knar_output(fixes.fix)
        assert fixes.changed, f"`knar {command}` changed nothing"
        for version in (knar_runs.project.requires_python, "3.14"):
            failures = cpython_failures(
                interpreter(version), "compile", fixes.fixed_root, fixes.changed
            )
            assert not failures, (
                f"files fixed by `knar {command}` that python{version} does not compile:\n"
                f"{failures}"
            )


def test_only_fixable_files_change(knar_runs: KnarRuns) -> None:
    """18.5: only files with a fix of the run's kind change; modes and line endings are kept.

    `--fix` changes the files with a safe fix, `--fix --unsafe-fixes` those with a safe or unsafe
    one.
    """
    for fixes, kinds in ((knar_runs.safe, {"safe"}), (knar_runs.unsafe, {"safe", "unsafe"})):
        command = fixes.command("check --fix")
        fixable = {
            f["filename"] for f in knar_runs.findings if f["code"] and applicability(f) in kinds
        }
        changed = fixes.changed
        unexpected = changed - fixable
        assert not unexpected, (
            f"`knar {command}` changed files without a fixable finding:\n{listing(unexpected)}"
        )

        for path in sorted(changed):
            before, after = knar_runs.corpus_state[path], fixes.fixed_state[path]
            assert after[:2] == before[:2], f"{path}: kind or mode changed from {before} to {after}"
            original = (knar_runs.checkout / path).read_bytes()
            fixed = (fixes.fixed_root / path).read_bytes()
            added = line_endings(fixed) - line_endings(original)
            assert not added, f"{path}: `knar {command}` introduced {added} line endings"


def test_fix_is_stable(knar_runs: KnarRuns) -> None:
    """18.6: a second `--fix` changes nothing; a check after the fix reports the unfixed findings.

    After `--fix` those are the findings without a safe fix; after `--fix --unsafe-fixes` no safe
    or unsafe fix remains.
    """
    for fixes in knar_runs.fix_runs:
        command = fixes.command("check --fix")
        again = fixes.fix_again
        assert again.returncode != 2, knar_output(again)
        moved = differing(fixes.fixed_state, fixes.fixed_again_state)
        assert not moved, f"a second `knar {command}` changed files:\n{listing(moved)}"

    def key(f: dict) -> tuple:
        return (f["filename"], f["code"], f["message"], applicability(f))

    expected = Counter(key(f) for f in knar_runs.findings if applicability(f) != "safe")
    actual = Counter(key(f) for f in knar_runs.safe.post_findings)
    assert actual == expected, (
        f"after --fix, missing: {sorted((expected - actual).elements())}\n"
        f"after --fix, new: {sorted((actual - expected).elements())}"
    )

    left = [
        key(f) for f in knar_runs.unsafe.post_findings if applicability(f) in ("safe", "unsafe")
    ]
    assert not left, f"after --fix --unsafe-fixes, fixable findings remain:\n{sorted(left)}"


# --------------------------------------------------------------------------------------------------
# KNR001 on Python 3.8 and 3.9: the dict dispatch fix


PY39_FLAGS = ("--unsafe-fixes", "--target-version", "py39")


@pytest.fixture(scope="module")
def py39_run(knar_runs: KnarRuns, tmp_path_factory: pytest.TempPathFactory) -> FixRun:
    """`--diff` and `--fix` with `--unsafe-fixes --target-version py39` over fresh copies.

    Django's own minimum is above 3.10, so its chains get the `match` fix in the runs above; this
    run asks for the dict dispatch instead. Django's test suite is not run on this tree.
    """
    return fix_run(
        str(knar_release_bin()),
        knar_runs.checkout,
        knar_runs.corpus_state,
        tmp_path_factory.mktemp("e2e-py39"),
        PY39_FLAGS,
    )


def test_py39_dispatch_does_not_crash(py39_run: FixRun) -> None:
    """KNR001 dispatch: `--diff` and `--fix` exit 0 or 1, no panic or internal error."""
    runs = {
        py39_run.command("check --diff"): py39_run.diff,
        py39_run.command("check --fix"): py39_run.fix,
        f"second {py39_run.command('check --fix')}": py39_run.fix_again,
    }
    for name, result in runs.items():
        assert result.returncode in (0, 1), f"`knar {name}` crashed:\n{knar_output(result)}"
        assert "error:" not in result.stderr, f"`knar {name}` failed:\n{knar_output(result)}"
        markers = [marker for marker in CRASH_MARKERS if marker in result.stderr]
        assert not markers, f"`knar {name}` printed {markers}:\n{knar_output(result)}"


def test_py39_dispatch_fixed_files_compile(knar_runs: KnarRuns, py39_run: FixRun) -> None:
    """KNR001 dispatch: every file the py39 `--fix --unsafe-fixes` changed compiles."""
    command = py39_run.command("check --fix")
    assert py39_run.changed, f"`knar {command}` changed nothing: the run proves nothing"
    for version in (knar_runs.project.requires_python, "3.14"):
        failures = cpython_failures(
            interpreter(version), "compile", py39_run.fixed_root, py39_run.changed
        )
        assert not failures, (
            f"files fixed by `knar {command}` that python{version} does not compile:\n{failures}"
        )


def test_py39_dispatch_fix_is_stable(py39_run: FixRun) -> None:
    """KNR001 dispatch: a second py39 `--fix --unsafe-fixes` changes nothing."""
    command = py39_run.command("check --fix")
    moved = differing(py39_run.fixed_state, py39_run.fixed_again_state)
    assert not moved, f"a second `knar {command}` changed files:\n{listing(moved)}"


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


@pytest.fixture(scope="module")
def untouched_suite(
    knar_runs: KnarRuns, tmp_path_factory: pytest.TempPathFactory
) -> tuple[SuiteResult, str]:
    """Django's suite on the untouched tree: run once, compared with by both 18.7 tests."""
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
    return run_django_suite(untouched)


def assert_meaningful(before: SuiteResult, before_output: str) -> None:
    assert before.ran is not None and before.ran > 10_000, (
        f"the untouched suite ran {before.ran} tests, too few for the comparison to mean "
        f"anything:\n{before_output[-3000:]}"
    )


def test_django_suite_result_is_unchanged(
    knar_runs: KnarRuns, untouched_suite: tuple[SuiteResult, str]
) -> None:
    """18.7: Django's full suite gives the same result on the fixed tree as on the untouched one."""
    before, before_output = untouched_suite
    assert_meaningful(before, before_output)
    after, after_output = run_django_suite(knar_runs.safe.fixed_root)

    assert after == before, (
        f"Django's suite differs after --fix.\nuntouched: {before}\nfixed:     {after}\n"
        f"--- fixed tree output (tail) ---\n{after_output[-5000:]}"
    )


def test_django_suite_result_on_the_unsafe_fixed_tree(
    knar_runs: KnarRuns, untouched_suite: tuple[SuiteResult, str]
) -> None:
    """18.7: the suite on the `--unsafe-fixes` tree; a different result is an xfail, not a failure.

    An Unsafe fix may change behaviour, so a difference is reported (naming the tests) but never
    fails the job; an identical result passes.
    """
    before, before_output = untouched_suite
    assert_meaningful(before, before_output)
    after, _ = run_django_suite(knar_runs.unsafe.fixed_root)

    if after != before:
        broken = sorted(set(after.problems) - set(before.problems))
        fixed = sorted(set(before.problems) - set(after.problems))
        pytest.xfail(
            f"Django's suite differs after --fix --unsafe-fixes (an Unsafe fix may change "
            f"behaviour).\nuntouched: {before.ran} tests, {before.status}, "
            f"exit {before.returncode}\nunsafe-fixed: {after.ran} tests, {after.status}, "
            f"exit {after.returncode}\nnew failures:\n{listing(broken)}\n"
            f"no longer failing:\n{listing(fixed)}"
        )
