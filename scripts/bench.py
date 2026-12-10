#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Ecosystem benchmark: time knar against Ruff and a baseline knar build on pinned corpora.

    uv run scripts/bench.py [--baseline-ref REF] [--max-ratio X] [--out FILE] [--only NAME]

The corpora are pinned in `tests/bench/corpus.toml` and cached under `$KNAR_BENCH_CACHE` (by
default `~/.cache/knar-bench`). Each corpus is timed with hyperfine: the knar build of the working
tree, knar built from the baseline ref (its source exported with `git archive` into the cache), and Ruff 0.17.6 on the rules knar
overlaps. The result is a markdown report; exit code 1 means `--max-ratio` was exceeded, 2 a setup
error.
"""

from __future__ import annotations

import argparse
import datetime
import json
import math
import os
import platform
import re
import shlex
import shutil
import subprocess
import sys
import tarfile
import tempfile
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CORPUS = REPO_ROOT / "tests" / "bench" / "corpus.toml"
RUFF_VERSION = "0.17.6"
RUFF_RULES = "SIM114,SIM116,PLR1714"
GIT_TIMEOUT = 600  # seconds; the shallow fetch of a large project
COMMIT_PATTERN = re.compile(r"[0-9a-f]{40}")
REQUIRED_KEYS = ("name", "url", "tag", "commit", "target_version")


class BenchError(Exception):
    """A setup or process failure: reported as one line, exit code 2."""


@dataclass(frozen=True)
class Corpus:
    name: str
    url: str
    tag: str
    commit: str
    target_version: str
    subdir: str | None = None


@dataclass(frozen=True)
class Timing:
    command: str
    mean: float
    stddev: float
    exit_codes: tuple[int, ...] = ()


@dataclass(frozen=True)
class Row:
    tool: str
    files: int
    findings: int
    mean: float
    stddev: float


@dataclass(frozen=True)
class CorpusResult:
    corpus: Corpus
    knar: Row
    baseline: Row
    ruff: Row


# ---------------------------------------------------------------- corpus and paths


def load_corpus(path: Path) -> list[Corpus]:
    """Every `[[project]]` of the corpus file, in file order."""
    import tomllib  # Python 3.11+; imported here so the module still imports on 3.10

    with path.open("rb") as file:
        entries = tomllib.load(file).get("project", [])
    if not entries:
        raise ValueError(f"{path}: no [[project]] tables")
    corpora: list[Corpus] = []
    for index, entry in enumerate(entries, start=1):
        who = f"project {entry['name']!r}" if "name" in entry else f"project #{index}"
        missing = [key for key in REQUIRED_KEYS if not isinstance(entry.get(key), str)]
        if missing:
            raise ValueError(f"{who}: missing key {missing[0]!r}")
        if not COMMIT_PATTERN.fullmatch(entry["commit"]):
            raise ValueError(f"{who}: commit must be 40 lowercase hex characters")
        if any(c.name == entry["name"] for c in corpora):
            raise ValueError(f"{who}: duplicate project name {entry['name']!r}")
        corpora.append(
            Corpus(**{key: entry[key] for key in REQUIRED_KEYS}, subdir=entry.get("subdir"))
        )
    return corpora


def cache_root() -> Path:
    """`$KNAR_BENCH_CACHE`, else `~/.cache/knar-bench`."""
    configured = os.environ.get("KNAR_BENCH_CACHE")
    return Path(configured) if configured else Path.home() / ".cache" / "knar-bench"


def checkout_path(corpus: Corpus) -> Path:
    return cache_root() / corpus.commit


def tree_path(corpus: Corpus, checkout: Path) -> Path:
    """The tree to lint inside the checkout."""
    return checkout / corpus.subdir if corpus.subdir else checkout


def count_python_files(tree: Path) -> int:
    """`.py` and `.pyi` files under `tree`, skipping hidden directories."""
    total = 0
    for _, dirs, files in os.walk(tree):
        dirs[:] = [d for d in dirs if not d.startswith(".")]
        total += sum(name.endswith((".py", ".pyi")) for name in files)
    return total


# ---------------------------------------------------------------- results and report


def parse_hyperfine(data: dict) -> list[Timing]:
    """The timings of a `hyperfine --export-json` file (1.x or 2.x), in command order."""
    try:
        results = list(data["results"])
    except (KeyError, TypeError) as error:
        raise ValueError("hyperfine output has no 'results' list") from error
    parse = _parse_result_v2 if "schema_version" in data else _parse_result_v1
    timings = []
    for result in results:
        try:
            timings.append(parse(result))
        except (KeyError, TypeError, AttributeError) as error:
            raise ValueError(
                f"unexpected hyperfine result ({type(error).__name__}: {error})"
            ) from error
    return timings


def _parse_result_v1(result: dict) -> Timing:
    """A 1.x result: the numbers are top-level keys and `command` holds the `-n` name."""
    codes = tuple(result.get("exit_codes") or ())
    return Timing(result["command"], float(result["mean"]), float(result["stddev"] or 0.0), codes)


def _parse_result_v2(result: dict) -> Timing:
    """A 2.x result: the numbers are in `summary.time_wall_clock`, exit codes per measurement."""
    wall = (result.get("summary") or {}).get("time_wall_clock")
    if not isinstance(wall, dict) or wall.get("mean") is None:
        raise ValueError("hyperfine result has no summary.time_wall_clock.mean")
    codes = tuple(
        m["exit_code"] for m in result.get("measurements") or () if m.get("exit_code") is not None
    )
    name = result.get("name") or result["command"]
    return Timing(name, float(wall["mean"]), float(wall.get("stddev") or 0.0), codes)


def count_findings(json_text: str) -> int:
    """Entries in the JSON array printed by `--output-format json`; blank text is none."""
    if not json_text.strip():
        return 0
    data = json.loads(json_text)
    if isinstance(data, list):
        return len(data)
    raise ValueError("expected a JSON array of findings")


def ratio(mean: float, baseline_mean: float) -> float:
    if baseline_mean <= 0:
        raise ValueError(f"baseline mean must be positive, got {baseline_mean}")
    return mean / baseline_mean


def format_time(mean: float, stddev: float) -> str:
    return f"{mean * 1000:.1f} ms ± {stddev * 1000:.1f} ms"


def baseline_label(ref: str, short_hash: str) -> str:
    return f"knar `{ref}` (`{short_hash}`)"


def ruff_label() -> str:
    return f"ruff {RUFF_VERSION} ({RUFF_RULES.replace(',', ', ')})"


def render_section(result: CorpusResult, baseline_ref: str, baseline_hash: str) -> str:
    """The markdown section of one corpus: heading, pin and three-row table."""
    corpus = result.corpus
    heading = f"### {corpus.name} {corpus.tag}"
    if corpus.subdir:
        heading += f" (`{corpus.subdir}`)"
    lines = [
        heading,
        "",
        f"Commit `{corpus.commit[:12]}`. Baseline: {baseline_label(baseline_ref, baseline_hash)}.",
        "",
        "| tool | files | findings | mean ± σ | ratio to baseline |",
        "| --- | ---: | ---: | ---: | ---: |",
    ]
    for row in (result.knar, result.baseline, result.ruff):
        times = format_time(row.mean, row.stddev)
        relative = ratio(row.mean, result.baseline.mean)
        lines.append(f"| {row.tool} | {row.files} | {row.findings} | {times} | {relative:.2f}x |")
    return "\n".join(lines) + "\n"


def render_report(
    results: list[CorpusResult],
    baseline_ref: str,
    baseline_hash: str,
    machine: str,
    when: str,
    *,
    warmup: int = 2,
    min_runs: int = 10,
) -> str:
    """The whole markdown report: title, machine, settings and one section per corpus."""
    settings = (
        f"Timed with hyperfine ({warmup} warm-up runs, at least {min_runs} timed runs). "
        f"Ruff {RUFF_VERSION} runs only `--select {RUFF_RULES}`."
    )
    sections = [render_section(r, baseline_ref, baseline_hash) for r in results]
    return f"# knar ecosystem benchmark\n\n{when}, {machine}.\n\n{settings}\n\n" + "\n".join(
        sections
    )


def over_max_ratio(results: list[CorpusResult], max_ratio: float | None) -> list[str]:
    """Names of the corpora where knar is slower than `max_ratio` times the baseline."""
    if max_ratio is None:
        return []
    return [r.corpus.name for r in results if r.knar.mean > max_ratio * r.baseline.mean]


def default_out(today: datetime.date, root: Path = REPO_ROOT) -> Path:
    return root / "local" / f"bench-{today.isoformat()}.md"


def machine_description() -> str:
    """`<n> cores, <cpu model>, <os>` for the report header."""
    cpu = ""
    try:
        for line in Path("/proc/cpuinfo").read_text(encoding="utf-8").splitlines():
            if line.startswith("model name"):
                cpu = line.partition(":")[2].strip()
                break
    except OSError:
        pass
    if not cpu:
        try:
            info = subprocess.run(["lscpu"], capture_output=True, text=True, check=False).stdout
            fields = dict(line.split(":", 1) for line in info.splitlines() if ":" in line)
            names = (fields.get("Model name", "").strip(), fields.get("Vendor ID", "").strip())
            cpu = next((n for n in names if n and n != "-"), "")
        except OSError:
            pass
    system = platform.platform()
    try:
        for line in Path("/etc/os-release").read_text(encoding="utf-8").splitlines():
            if line.startswith("PRETTY_NAME="):
                system = line.partition("=")[2].strip().strip('"')
                break
    except OSError:
        pass
    return f"{os.cpu_count()} cores, {cpu or platform.machine()}, {system}"


# ---------------------------------------------------------------- arguments


def _positive_float(text: str) -> float:
    try:
        value = float(text)
    except ValueError:
        raise argparse.ArgumentTypeError(f"not a number: {text!r}") from None
    if not math.isfinite(value) or value <= 0:
        raise argparse.ArgumentTypeError(f"must be a positive number, got {text!r}")
    return value


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=(__doc__ or "").strip().splitlines()[0])
    parser.add_argument("--baseline-ref", default="origin/main", help="git ref of the baseline")
    parser.add_argument(
        "--max-ratio",
        type=_positive_float,
        help="exit 1 when knar's mean exceeds this multiple of the baseline's on any corpus",
    )
    parser.add_argument("--out", type=Path, help="report file (default local/bench-<date>.md)")
    parser.add_argument("--corpus", type=Path, default=DEFAULT_CORPUS, help="corpus TOML file")
    parser.add_argument(
        "--only", action="append", metavar="NAME", help="time only this corpus (repeatable)"
    )
    parser.add_argument("--warmup", type=int, default=2, help="hyperfine warm-up runs")
    parser.add_argument("--min-runs", type=int, default=10, help="hyperfine minimum timed runs")
    parser.add_argument(
        "--knar-bin", type=Path, help="knar binary to time (default: build target/release/knar)"
    )
    return parser.parse_args(argv)


# ---------------------------------------------------------------- processes


def log(message: str) -> None:
    print(f"bench: {message}", file=sys.stderr, flush=True)


def run(
    cmd: list[str],
    *,
    cwd: Path | None = None,
    env: dict[str, str] | None = None,
    ok: tuple[int, ...] = (0,),
    stream: bool = False,
    timeout: float | None = None,
) -> str:
    """Run `cmd` and return its stdout; any exit code outside `ok` is a `BenchError`.

    With `stream`, the child's output goes to our stderr (cargo and hyperfine progress).
    """
    shown = " ".join(cmd[:3])
    try:
        proc = subprocess.run(
            cmd,
            cwd=cwd,
            env=env,
            text=True,
            stdout=sys.stderr if stream else subprocess.PIPE,
            stderr=sys.stderr if stream else subprocess.PIPE,
            timeout=timeout,
            check=False,
        )
    except FileNotFoundError:
        raise BenchError(f"`{cmd[0]}` not found on PATH") from None
    except subprocess.TimeoutExpired:
        raise BenchError(f"`{shown}` timed out") from None
    if proc.returncode not in ok:
        detail = ""
        if not stream and proc.stderr.strip():
            detail = ": " + proc.stderr.strip().splitlines()[-1]
        raise BenchError(f"`{shown}` failed (exit {proc.returncode}){detail}")
    return proc.stdout or ""


def git(*args: str, cwd: Path) -> str:
    return run(["git", *args], cwd=cwd, timeout=GIT_TIMEOUT).strip()


def is_valid_checkout(path: Path, commit: str) -> bool:
    """A clean checkout of `commit`."""
    if not (path / ".git").exists():
        return False
    try:
        return (
            git("rev-parse", "HEAD", cwd=path) == commit
            and git("status", "--porcelain", cwd=path) == ""
        )
    except BenchError:
        return False


def ensure_checkout(corpus: Corpus) -> Path:
    """A clean checkout of the pinned commit, fetching that commit only when needed."""
    final = checkout_path(corpus)
    if is_valid_checkout(final, corpus.commit):
        return final
    log(f"fetching {corpus.name} {corpus.tag} ({corpus.commit[:12]})")
    final.parent.mkdir(parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=f".{corpus.commit}.", dir=final.parent))
    try:
        # GitHub serves SHA-1 objects whatever this repository's own object format is.
        git("init", "-q", "--object-format=sha1", cwd=staging)
        git("fetch", "-q", "--depth", "1", corpus.url, corpus.commit, cwd=staging)
        git(
            "-c",
            "advice.detachedHead=false",
            "checkout",
            "-q",
            "--detach",
            "FETCH_HEAD",
            cwd=staging,
        )
        head = git("rev-parse", "HEAD", cwd=staging)
        if head != corpus.commit:
            raise BenchError(f"fetched {head} from {corpus.url}, expected {corpus.commit}")
        if final.exists() or final.is_symlink():
            shutil.rmtree(final)
        os.replace(staging, final)
    finally:
        if staging.exists():
            shutil.rmtree(staging)
    return final


def ensure_ruff() -> Path:
    """The pinned Ruff binary, installed once with uv into the cache."""
    target = cache_root() / f"ruff-{RUFF_VERSION}"
    binary = target / "bin" / "ruff"
    try:
        if RUFF_VERSION in run([str(binary), "--version"]):
            return binary
    except BenchError:
        pass
    log(f"installing ruff {RUFF_VERSION}")
    run(
        ["uv", "pip", "install", "-q", "--target", str(target), f"ruff=={RUFF_VERSION}"],
        stream=True,
    )
    if RUFF_VERSION not in run([str(binary), "--version"]):
        raise BenchError(f"{binary} is not ruff {RUFF_VERSION}")
    return binary


def cargo_build(cwd: Path, env: dict[str, str] | None = None) -> None:
    run(["cargo", "build", "--release", "--locked", "-p", "knar"], cwd=cwd, env=env, stream=True)


def working_tree_knar(knar_bin: Path | None) -> Path:
    """`--knar-bin`, or the release binary built from the working tree."""
    if knar_bin is not None:
        if not knar_bin.is_file():
            raise BenchError(f"--knar-bin {knar_bin} is not a file")
        return knar_bin.resolve()
    log("building knar (release, working tree)")
    cargo_build(REPO_ROOT)
    target = Path(os.environ.get("CARGO_TARGET_DIR") or "target")
    return REPO_ROOT / target / "release" / "knar"


def resolve_baseline(ref: str) -> tuple[str, str]:
    """The full and the short hash of `ref`."""
    try:
        full = git("rev-parse", "--verify", f"{ref}^{{commit}}", cwd=REPO_ROOT)
    except BenchError:
        raise BenchError(f"cannot resolve the baseline ref {ref!r}") from None
    return full, git("rev-parse", "--short", full, cwd=REPO_ROOT)


SOURCE_MARKER = ".knar-bench-source"


def _remove_folder(folder: Path) -> None:
    if folder.is_symlink() or folder.is_file():
        folder.unlink()
    elif folder.exists():
        shutil.rmtree(folder)


def export_baseline(repo: Path, full_hash: str, folder: Path) -> Path:
    """The source of `full_hash` exported into `folder`, with no git worktree registered.

    A folder left as a worktree by an earlier version of this script is unregistered first.
    A folder whose marker file holds `full_hash` is reused as is; any other is refilled from
    `git archive`, the marker written last so an interrupted export is redone.
    """
    if (folder / ".git").exists() or (folder / ".git").is_symlink():
        try:
            git("worktree", "remove", "--force", str(folder), cwd=repo)
        except BenchError:
            _remove_folder(folder)
        git("worktree", "prune", cwd=repo)
    marker = folder / SOURCE_MARKER
    try:
        if marker.is_file() and marker.read_text(encoding="utf-8").strip() == full_hash:
            return folder
    except OSError:
        pass
    _remove_folder(folder)
    folder.mkdir(parents=True)
    with tempfile.TemporaryFile() as archive:
        try:
            proc = subprocess.run(
                ["git", "archive", "--format=tar", full_hash],
                cwd=repo,
                stdout=archive,
                stderr=subprocess.PIPE,
                timeout=GIT_TIMEOUT,
                check=False,
            )
        except FileNotFoundError:
            raise BenchError("`git` not found on PATH") from None
        except subprocess.TimeoutExpired:
            raise BenchError("`git archive` timed out") from None
        if proc.returncode != 0:
            detail = proc.stderr.decode(errors="replace").strip().splitlines()[-1:] or [""]
            raise BenchError(f"`git archive {full_hash[:12]}` failed: {detail[0]}")
        archive.seek(0)
        with tarfile.open(fileobj=archive, mode="r:") as tar:
            if hasattr(tarfile, "data_filter"):
                tar.extractall(folder, filter="data")
            else:
                tar.extractall(folder)  # our own repository's archive, before Python 3.11.4
    marker.write_text(full_hash + "\n", encoding="utf-8")
    return folder


def build_baseline(full_hash: str) -> Path:
    """The release binary of knar built from the baseline commit."""
    source = export_baseline(REPO_ROOT, full_hash, cache_root() / "baseline" / full_hash)
    target = cache_root() / "baseline-target"
    log(f"building the baseline knar ({full_hash[:7]})")
    cargo_build(source, env={**os.environ, "CARGO_TARGET_DIR": str(target)})
    return target / "release" / "knar"


def time_commands(
    hyperfine: str,
    commands: list[tuple[str, list[str]]],
    warmup: int,
    min_runs: int,
) -> list[Timing]:
    """One hyperfine run over `commands` (label, argv); exit codes 0 and 1 are accepted.

    Any other exit code of a timed run is a `BenchError`.
    """
    with tempfile.TemporaryDirectory() as tmp:
        export = Path(tmp) / "hyperfine.json"
        cmd = [hyperfine, "--warmup", str(warmup), "--min-runs", str(min_runs), "-i"]
        cmd += ["--shell=none", "--export-json", str(export)]
        for label, argv in commands:
            cmd += ["-n", label, shlex.join(argv)]
        run(cmd, stream=True)
        data = json.loads(export.read_text(encoding="utf-8"))
    timings = parse_hyperfine(data)
    for timing in timings:
        if any(code not in (0, 1) for code in timing.exit_codes):
            raise BenchError(f"`{timing.command}` exited with an error while being timed")
    return timings


def lint_once(label: str, argv: list[str]) -> int:
    """Run a linter once, untimed, and return its findings; exit codes 0 and 1 are accepted."""
    try:
        proc = subprocess.run(argv, text=True, capture_output=True, check=False)
    except FileNotFoundError:
        raise BenchError(f"`{argv[0]}` not found on PATH") from None
    if proc.returncode not in (0, 1):
        detail = proc.stderr.strip().splitlines()[-1:] or [""]
        raise BenchError(f"`{label}` failed (exit {proc.returncode}): {detail[0]}")
    try:
        return count_findings(proc.stdout)
    except ValueError as error:
        raise BenchError(f"`{label}` printed no JSON array: {error}") from None


def measure(
    corpus: Corpus,
    tools: dict[str, tuple[str, list[str]]],
    ruff_findings_argv: list[str],
    files: int,
    args: argparse.Namespace,
    hyperfine: str,
) -> CorpusResult:
    """Time and count one corpus; `tools` maps knar, baseline and ruff to (label, argv)."""
    log(f"counting findings in {corpus.name}")
    names = ("knar", "baseline", "ruff")
    counted = {
        "knar": lint_once(*tools["knar"]),
        "baseline": lint_once(*tools["baseline"]),
        "ruff": lint_once(tools["ruff"][0], ruff_findings_argv),
    }
    log(f"timing {corpus.name}")
    timings = time_commands(hyperfine, [tools[n] for n in names], args.warmup, args.min_runs)
    rows = {
        name: Row(tools[name][0], files, counted[name], t.mean, t.stddev)
        for name, t in zip(names, timings, strict=True)
    }
    return CorpusResult(corpus, rows["knar"], rows["baseline"], rows["ruff"])


def benchmark(args: argparse.Namespace) -> int:
    corpora = load_corpus(args.corpus)
    if args.only:
        known = {c.name for c in corpora}
        unknown = [name for name in args.only if name not in known]
        if unknown:
            raise BenchError(f"unknown corpus {unknown[0]!r} (known: {', '.join(sorted(known))})")
        corpora = [c for c in corpora if c.name in args.only]
    hyperfine = shutil.which("hyperfine")
    if hyperfine is None:
        raise BenchError("`hyperfine` not found on PATH")
    baseline_hash, short_hash = resolve_baseline(args.baseline_ref)
    knar = working_tree_knar(args.knar_bin)
    baseline = build_baseline(baseline_hash)
    ruff = ensure_ruff()

    results = []
    for corpus in corpora:
        tree = tree_path(corpus, ensure_checkout(corpus))
        knar_args = ["check", "--output-format", "json", "--target-version", corpus.target_version]
        ruff_args = ["check", "--select", RUFF_RULES, "--no-cache", str(tree)]
        tools = {
            "knar": ("knar (working tree)", [str(knar), *knar_args, str(tree)]),
            "baseline": (
                baseline_label(args.baseline_ref, short_hash),
                [str(baseline), *knar_args, str(tree)],
            ),
            "ruff": (ruff_label(), [str(ruff), *ruff_args]),
        }
        ruff_json = [str(ruff), *ruff_args[:-1], "--output-format", "json", str(tree)]
        files = count_python_files(tree)
        results.append(measure(corpus, tools, ruff_json, files, args, hyperfine))

    report = render_report(
        results,
        args.baseline_ref,
        short_hash,
        machine_description(),
        datetime.datetime.now().strftime("%Y-%m-%d %H:%M"),
        warmup=args.warmup,
        min_runs=args.min_runs,
    )
    out = args.out or default_out(datetime.date.today())
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(report, encoding="utf-8")
    print(report)
    log(f"report written to {out}")

    over = over_max_ratio(results, args.max_ratio)
    for result in results:
        if result.corpus.name in over:
            observed = ratio(result.knar.mean, result.baseline.mean)
            print(
                f"bench: {result.corpus.name}: knar is {observed:.2f}x the baseline, "
                f"over --max-ratio {args.max_ratio}",
                file=sys.stderr,
            )
    return 1 if over else 0


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    try:
        return benchmark(args)
    except (BenchError, ValueError, OSError) as error:
        print(f"bench: error: {' '.join(str(error).split())}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
