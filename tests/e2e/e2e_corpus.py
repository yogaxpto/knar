"""The real-world corpus of the end-to-end tests: loading `corpus.toml`, fetching and copying it.

Stdlib only, so CI can run it as a script before anything is installed:

    python tests/e2e/e2e_corpus.py fetch [name]          # print the checkout path (fetch if needed)
    python tests/e2e/e2e_corpus.py requirements [name]   # print the test requirement lines to install
    python tests/e2e/e2e_corpus.py github-output [name]  # print commit=, python=, path= lines

The checkout lives at `$KNAR_E2E_CACHE/<commit>`, by default `~/.cache/knar-e2e/<commit>`.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

CORPUS_TOML = Path(__file__).resolve().parent / "corpus.toml"
DEFAULT_PROJECT = "django"
GIT_TIMEOUT = 600  # seconds; the shallow fetch of a large project


@dataclass(frozen=True)
class Project:
    name: str
    url: str
    tag: str
    commit: str
    requires_python: str
    test_requirements: str
    skip_requirements: tuple[str, ...] = ()


def load_corpus() -> list[Project]:
    """Every project of `corpus.toml`."""
    import tomllib  # Python 3.11+; imported here so the module still imports on 3.10

    with CORPUS_TOML.open("rb") as file:
        data = tomllib.load(file)
    return [
        Project(
            name=entry["name"],
            url=entry["url"],
            tag=entry["tag"],
            commit=entry["commit"],
            requires_python=entry["requires_python"],
            test_requirements=entry["test_requirements"],
            skip_requirements=tuple(entry.get("skip_requirements", ())),
        )
        for entry in data["project"]
    ]


def project(name: str) -> Project:
    """The project called `name` in `corpus.toml`."""
    for candidate in load_corpus():
        if candidate.name == name:
            return candidate
    raise KeyError(f"no project {name!r} in {CORPUS_TOML}")


def cache_root() -> Path:
    """`$KNAR_E2E_CACHE`, else `~/.cache/knar-e2e`."""
    configured = os.environ.get("KNAR_E2E_CACHE")
    return Path(configured) if configured else Path.home() / ".cache" / "knar-e2e"


def checkout_path(project: Project) -> Path:
    return cache_root() / project.commit


def _git(*args: str, cwd: Path) -> str:
    result = subprocess.run(
        ["git", *args],
        cwd=cwd,
        capture_output=True,
        text=True,
        timeout=GIT_TIMEOUT,
        check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"`git {' '.join(args)}` failed in {cwd} (exit {result.returncode}):\n{result.stderr}"
        )
    return result.stdout


def _is_valid_checkout(path: Path, commit: str) -> bool:
    if not (path / ".git").exists():
        return False
    try:
        head = _git("rev-parse", "HEAD", cwd=path).strip()
        dirty = _git("status", "--porcelain", cwd=path)
    except (RuntimeError, OSError, subprocess.TimeoutExpired):
        return False
    return head == commit and dirty == ""


def ensure_checkout(project: Project) -> Path:
    """Return a clean checkout of `project.commit`, fetching it (that commit only) when needed.

    An existing checkout is reused when HEAD is the pinned commit and the tree is clean; otherwise
    the commit is fetched into a temporary directory beside it, which then replaces it.
    """
    final = checkout_path(project)
    if _is_valid_checkout(final, project.commit):
        return final
    final.parent.mkdir(parents=True, exist_ok=True)
    object_format = "sha1" if len(project.commit) == 40 else "sha256"
    staging = Path(tempfile.mkdtemp(prefix=f".{project.commit}.", dir=final.parent))
    try:
        _git("init", "-q", f"--object-format={object_format}", cwd=staging)
        _git("fetch", "-q", "--depth", "1", project.url, project.commit, cwd=staging)
        _git("-c", "advice.detachedHead=false", "checkout", "-q", "FETCH_HEAD", cwd=staging)
        head = _git("rev-parse", "HEAD", cwd=staging).strip()
        if head != project.commit:
            raise RuntimeError(f"fetched {head} from {project.url}, expected {project.commit}")
        if final.exists() or final.is_symlink():
            if _is_valid_checkout(final, project.commit):  # another process won the race
                return final
            shutil.rmtree(final)
        os.replace(staging, final)
    finally:
        if staging.exists():
            shutil.rmtree(staging)
    return final


def fresh_copy(src: Path, dst: Path) -> Path:
    """Copy the checkout `src` to `dst` without its top-level `.git`, keeping symlinks and modes."""

    def ignore(directory: str, names: list[str]) -> set[str]:
        return {".git"} if Path(directory) == src else set()

    shutil.copytree(src, dst, symlinks=True, ignore=ignore)
    return dst


_REQUIREMENT_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*")


def _normalized(name: str) -> str:
    return re.sub(r"[-_.]+", "-", name).lower()


def test_requirements(project: Project, checkout: Path) -> list[str]:
    """The project's test requirement lines, without comments, blanks and `skip_requirements`."""
    skipped = {_normalized(name) for name in project.skip_requirements}
    lines = []
    for raw in (checkout / project.test_requirements).read_text(encoding="utf-8").splitlines():
        line = raw.split(" #", 1)[0].strip()  # pip's inline comments follow whitespace
        if not line or line.startswith("#"):
            continue
        match = _REQUIREMENT_NAME.match(line)
        if match and _normalized(match.group()) in skipped:
            continue
        lines.append(line)
    return lines


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("command", choices=["fetch", "requirements", "github-output"])
    parser.add_argument("name", nargs="?", default=DEFAULT_PROJECT)
    args = parser.parse_args(argv)
    chosen = project(args.name)
    if args.command == "fetch":
        print(ensure_checkout(chosen))
    elif args.command == "requirements":
        print("\n".join(test_requirements(chosen, ensure_checkout(chosen))))
    else:
        print(f"commit={chosen.commit}")
        print(f"python={chosen.requires_python}")
        print(f"path={checkout_path(chosen)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
