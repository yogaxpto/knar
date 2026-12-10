"""The workspace crates can be published to crates.io, in dependency order.

`cargo publish` refuses a path dependency without a `version`, so every internal dependency is
declared once in the root `[workspace.dependencies]` with its path and the workspace version, and
members inherit it with `<name>.workspace = true`. Dev-dependencies are exempt: cargo strips a
path-only dev-dependency when it packages a crate. The `publish-crates` job of
`.github/workflows/release.yml` publishes every crate in one shell loop, each after the crates it
depends on, skipping a version that is already on crates.io.

Reads TOML with `tomllib`, so the module skips below Python 3.11. Nothing here runs cargo or
touches the network: the manifests and the workflow are read as text.
"""

from __future__ import annotations

import re
from collections import Counter
from pathlib import Path

import pytest

tomllib = pytest.importorskip("tomllib")

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
ROOT_MANIFEST = REPO_ROOT / "Cargo.toml"
RELEASE_WORKFLOW = REPO_ROOT / ".github" / "workflows" / "release.yml"

# Sections whose dependencies are part of the published crate (dev-dependencies are not).
NORMAL_SECTIONS = ("dependencies", "build-dependencies")


def _load(path: Path) -> dict:
    return tomllib.loads(path.read_text(encoding="utf-8"))


ROOT = _load(ROOT_MANIFEST)
WORKSPACE_VERSION = ROOT["workspace"]["package"]["version"]
WORKSPACE_DEPENDENCIES = ROOT["workspace"].get("dependencies", {})

# Package name -> (crate directory, parsed manifest), for every `crates/*/Cargo.toml`.
MEMBERS: dict[str, tuple[Path, dict]] = {}
for _manifest in sorted((REPO_ROOT / "crates").glob("*/Cargo.toml")):
    _parsed = _load(_manifest)
    MEMBERS[_parsed["package"]["name"]] = (_manifest.parent, _parsed)

CRATE_NAMES = sorted(MEMBERS)


def _as_table(spec: str | dict) -> dict:
    return {"version": spec} if isinstance(spec, str) else dict(spec)


def _resolved(name: str, spec: str | dict) -> dict:
    """A member's dependency spec with `workspace = true` replaced by the root declaration."""
    table = _as_table(spec)
    if table.pop("workspace", False) is True:
        inherited = _as_table(WORKSPACE_DEPENDENCIES.get(name, {}))
        inherited.update(table)
        return inherited
    return table


def _normal_dependencies(crate: str) -> dict[str, tuple[str, str | dict]]:
    """Dependency name -> (section, raw spec) over the non-dev sections of a member."""
    _, manifest = MEMBERS[crate]
    found = {}
    for section in NORMAL_SECTIONS:
        for name, spec in manifest.get(section, {}).items():
            found[name] = (section, spec)
    return found


def _internal_dependencies(crate: str) -> list[str]:
    """The workspace crates a member depends on outside its dev-dependencies."""
    return [name for name in _normal_dependencies(crate) if name in MEMBERS]


# Workspace crates another member depends on (normal or build): the ones to declare at the root.
DEPENDED_ON = sorted({dep for crate in CRATE_NAMES for dep in _internal_dependencies(crate)})


def _publish_crates_job() -> str:
    """The text of the `publish-crates` job of the release workflow ('' when it is missing)."""
    lines = RELEASE_WORKFLOW.read_text(encoding="utf-8").splitlines()
    job: list[str] = []
    inside = False
    for line in lines:
        if re.match(r"^  publish-crates:\s*$", line):
            inside = True
            job.append(line)
            continue
        if inside:
            if re.match(r"^  \S", line):
                break
            job.append(line)
    return "\n".join(job)


LOOP_HEADER = re.compile(r"^\s*for crate in ([\w\- ]+?); do\s*$", re.MULTILINE)


def _publish_loop() -> tuple[list[str], str] | None:
    """The crate names of the publish loop and its body, or None when the job has no such loop."""
    job = _publish_crates_job()
    header = LOOP_HEADER.search(job)
    if header is None:
        return None
    rest = job[header.end() :]
    done = re.search(r"^\s*done\b", rest, re.MULTILINE)
    body = rest if done is None else rest[: done.start()]
    return header.group(1).split(), body


def _require_loop() -> tuple[list[str], str]:
    loop = _publish_loop()
    assert loop is not None, (
        "the publish-crates job of .github/workflows/release.yml has no line "
        f"`for crate in <names>; do` (expected each of {', '.join(CRATE_NAMES)} once, "
        "each after the crates it depends on)"
    )
    return loop


def test_the_workspace_has_the_expected_crates():
    # Guards the parametrization below: an empty glob would make every test vacuous.
    assert {"knar", "knar_python", "knar_diagnostics", "knar_linter", "knar_workspace"} <= set(
        CRATE_NAMES
    )


@pytest.mark.parametrize("crate", CRATE_NAMES)
def test_path_dependencies_carry_the_workspace_version(crate):
    problems = []
    for name, (section, spec) in _normal_dependencies(crate).items():
        table = _resolved(name, spec)
        if "path" not in table:
            continue
        version = table.get("version")
        if version != WORKSPACE_VERSION:
            problems.append(
                f"[{section}] {name}: version {version!r}, expected {WORKSPACE_VERSION!r} "
                "(workspace.package.version)"
            )
    assert not problems, f"crates/{MEMBERS[crate][0].name}/Cargo.toml: " + "; ".join(problems)


@pytest.mark.parametrize("crate", DEPENDED_ON)
def test_internal_crate_is_declared_in_workspace_dependencies(crate):
    declared = WORKSPACE_DEPENDENCIES.get(crate)
    expected_path = MEMBERS[crate][0].relative_to(REPO_ROOT).as_posix()
    expected = f'{crate} = {{ path = "{expected_path}", version = "{WORKSPACE_VERSION}" }}'
    assert isinstance(declared, dict), (
        f"root Cargo.toml [workspace.dependencies] does not declare {crate}: add `{expected}`"
    )
    assert declared.get("path") == expected_path, (
        f"[workspace.dependencies] {crate}: path {declared.get('path')!r}, expected "
        f"{expected_path!r}"
    )
    assert declared.get("version") == WORKSPACE_VERSION, (
        f"[workspace.dependencies] {crate}: version {declared.get('version')!r}, expected "
        f"{WORKSPACE_VERSION!r}"
    )


@pytest.mark.parametrize("crate", CRATE_NAMES)
def test_members_inherit_internal_crates_from_the_workspace(crate):
    problems = []
    for name, (section, spec) in _normal_dependencies(crate).items():
        if name not in MEMBERS:
            continue
        table = _as_table(spec)
        if table.get("workspace") is not True or "path" in table or "version" in table:
            problems.append(f"[{section}] {name} = {spec!r}: use `{name}.workspace = true`")
    assert not problems, f"crates/{MEMBERS[crate][0].name}/Cargo.toml: " + "; ".join(problems)


def test_publish_loop_lists_every_workspace_crate_exactly_once():
    names, _ = _require_loop()
    counts = Counter(names)
    repeated = sorted(name for name, count in counts.items() if count > 1)
    missing = sorted(set(CRATE_NAMES) - set(names))
    unknown = sorted(set(names) - set(CRATE_NAMES))
    assert not (repeated or missing or unknown), (
        f"publish loop `{' '.join(names)}`: repeated {repeated}, missing {missing}, "
        f"not a workspace crate {unknown}"
    )


@pytest.mark.parametrize("crate", CRATE_NAMES)
def test_publish_loop_publishes_a_crate_after_its_dependencies(crate):
    names, _ = _require_loop()
    assert crate in names, f"the publish loop `{' '.join(names)}` does not publish {crate}"
    position = names.index(crate)
    missing = [dep for dep in _internal_dependencies(crate) if dep not in names]
    assert not missing, f"{crate} depends on {missing}, which the publish loop does not publish"
    late = [dep for dep in _internal_dependencies(crate) if names.index(dep) > position]
    assert not late, (
        f"the publish loop `{' '.join(names)}` publishes {crate} before its dependencies {late}"
    )


def test_publish_loop_publishes_each_crate_locked():
    _, body = _require_loop()
    assert re.search(r'cargo publish\s+-p\s+"\$crate"\s+--locked', body), (
        'the publish loop body does not run `cargo publish -p "$crate" --locked`:\n' + body
    )


def test_publish_loop_checks_crates_io_for_each_crate():
    _, body = _require_loop()
    assert re.search(r"https://crates\.io/api/v1/crates/(\$crate|\$\{crate\})/", body), (
        "the publish loop body does not check crates.io for the version of `$crate` "
        "(expected a URL https://crates.io/api/v1/crates/$crate/<version>):\n" + body
    )
