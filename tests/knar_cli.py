"""Helpers shared by every test that drives the `knar` binary."""

from __future__ import annotations

import os
import pathlib
import subprocess

REPO_ROOT: pathlib.Path = pathlib.Path(__file__).resolve().parents[1]


def knar_bin() -> pathlib.Path:
    """Return the knar binary under test.

    `$KNAR_BIN` (a relative path resolves against `REPO_ROOT`), else `REPO_ROOT/target/debug/knar`.
    A missing file raises `RuntimeError` naming the path and the build command
    (`cargo build -p knar`, or set `KNAR_BIN`).
    """
    configured = os.environ.get("KNAR_BIN")
    if configured:
        path = pathlib.Path(configured)
        if not path.is_absolute():
            path = REPO_ROOT / path
    else:
        path = REPO_ROOT / "target/debug/knar"
    if not path.is_file():
        raise RuntimeError(
            f"the knar binary {path} does not exist: build it with `cargo build -p knar`, "
            "or set KNAR_BIN to an existing binary"
        )
    return path


def run_knar(
    *args: str | os.PathLike[str], cwd: str | os.PathLike[str] | None = None
) -> subprocess.CompletedProcess[str]:
    """Run `knar *args` (text mode, output captured) and never raise on a non-zero exit code."""
    return subprocess.run(
        [str(knar_bin()), *(os.fspath(arg) for arg in args)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        cwd=cwd,
        check=False,
    )
