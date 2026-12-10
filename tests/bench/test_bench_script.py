"""The pure parts of `scripts/bench.py`, the ecosystem benchmark (Phase 4).

The script is loaded by path (it is not a package), inside a fixture, so each test fails on its
own when it is missing. Nothing here runs git, cargo, uv or hyperfine: the hyperfine output is a
recorded `--export-json` file under `fixtures/`, and the corpus files are written into `tmp_path`.
The tests that read TOML need `tomllib` (Python 3.11+) and skip on 3.10.
"""

from __future__ import annotations

import dataclasses
import importlib.util
import json
import sys
from datetime import date
from pathlib import Path

import pytest

TESTS_DIR = Path(__file__).resolve().parent
REPO_ROOT = TESTS_DIR.parent.parent
SCRIPT = REPO_ROOT / "scripts" / "bench.py"
FIXTURES = TESTS_DIR / "fixtures"
REAL_CORPUS = TESTS_DIR / "corpus.toml"
E2E_CORPUS = REPO_ROOT / "tests" / "e2e" / "corpus.toml"

CPYTHON_COMMIT = "28de0e370c679378fe11ef1de8aecc6df1329e99"
DJANGO_COMMIT = "839abf0081a919cce3b73c11830df1a3482f2443"
RUFF_LABEL = "ruff 0.17.6 (SIM114, SIM116, PLR1714)"
BASELINE_LABEL = "knar `origin/main` (`abc1234`)"


@pytest.fixture(scope="module")
def bench():
    """`scripts/bench.py`, imported by path under the name `knar_bench`."""
    spec = importlib.util.spec_from_file_location("knar_bench", SCRIPT)
    assert spec is not None and spec.loader is not None, f"{SCRIPT} is missing"
    module = importlib.util.module_from_spec(spec)
    # Registered before the body runs: `@dataclass` looks its module up in `sys.modules`.
    sys.modules["knar_bench"] = module
    try:
        spec.loader.exec_module(module)
        yield module
    finally:
        sys.modules.pop("knar_bench", None)


def write_corpus(path: Path, *projects: str) -> Path:
    """Write a corpus file made of the given `[[project]]` bodies."""
    path.write_text("".join(f"[[project]]\n{body}\n" for body in projects), encoding="utf-8")
    return path


def project_body(**overrides: str | None) -> str:
    """A valid project table body; a key given as `None` is left out."""
    values: dict[str, str | None] = {
        "name": "alpha",
        "url": "https://github.com/example/alpha",
        "tag": "v1.0",
        "commit": "a" * 40,
        "target_version": "py312",
    }
    values.update(overrides)
    return "\n".join(f'{key} = "{value}"' for key, value in values.items() if value is not None)


def hyperfine_fixture(name: str) -> dict:
    return json.loads((FIXTURES / name).read_text(encoding="utf-8"))


def make_corpus(bench, name="cpython", subdir="Lib"):
    if name == "django":
        return bench.Corpus(
            name="django",
            url="https://github.com/django/django",
            tag="6.1.4",
            commit=DJANGO_COMMIT,
            target_version="py312",
            subdir=subdir,
        )
    return bench.Corpus(
        name=name,
        url="https://github.com/python/cpython",
        tag="v3.14.11",
        commit=CPYTHON_COMMIT,
        target_version="py314",
        subdir=subdir,
    )


def result_from_fixture(bench, corpus):
    """A CorpusResult built from the recorded hyperfine file (knar, baseline, ruff)."""
    timings = bench.parse_hyperfine(hyperfine_fixture("hyperfine_three.json"))
    knar, baseline, ruff = timings
    return bench.CorpusResult(
        corpus=corpus,
        knar=bench.Row("knar (working tree)", 1234, 5, knar.mean, knar.stddev),
        baseline=bench.Row(
            bench.baseline_label("origin/main", "abc1234"), 1234, 5, baseline.mean, baseline.stddev
        ),
        ruff=bench.Row(RUFF_LABEL, 1234, 3, ruff.mean, ruff.stddev),
    )


def result_with_means(bench, name, knar_mean, baseline_mean):
    row = bench.Row("t", 10, 1, 1.0, 0.0)
    return bench.CorpusResult(
        corpus=make_corpus(bench, name),
        knar=bench.Row("knar (working tree)", 10, 1, knar_mean, 0.0),
        baseline=bench.Row("baseline", 10, 1, baseline_mean, 0.0),
        ruff=row,
    )


# ---------------------------------------------------------------- 12. the script file itself


def test_script_starts_with_uv_inline_metadata():
    lines = SCRIPT.read_text(encoding="utf-8").splitlines()
    start = lines.index("# /// script")
    assert start <= 1, "the metadata block follows the shebang at most"
    assert lines[start + 1 : start + 4] == [
        '# requires-python = ">=3.11"',
        "# dependencies = []",
        "# ///",
    ]


def test_script_has_a_main_guard():
    text = SCRIPT.read_text(encoding="utf-8")
    assert 'if __name__ == "__main__":' in text
    assert "raise SystemExit(main())" in text


def test_importing_the_script_exposes_the_constants(bench):
    assert bench.REPO_ROOT == REPO_ROOT
    assert bench.DEFAULT_CORPUS == REPO_ROOT / "tests" / "bench" / "corpus.toml"
    assert bench.RUFF_VERSION == "0.17.6"
    assert bench.RUFF_RULES == "SIM114,SIM116,PLR1714"


# ---------------------------------------------------------------- 1. load_corpus


def test_real_corpus_lists_cpython_then_django(bench):
    pytest.importorskip("tomllib")
    corpora = bench.load_corpus(REAL_CORPUS)
    assert [c.name for c in corpora] == ["cpython", "django"]
    cpython, django = corpora
    assert cpython.url == "https://github.com/python/cpython"
    assert cpython.subdir == "Lib"
    assert cpython.target_version == "py314"
    assert cpython.tag == "v3.14.11"
    assert cpython.commit == CPYTHON_COMMIT
    assert django.url == "https://github.com/django/django"
    assert django.subdir is None
    assert django.target_version == "py312"


def test_real_corpus_django_pin_matches_the_e2e_corpus(bench):
    tomllib = pytest.importorskip("tomllib")
    e2e = tomllib.loads(E2E_CORPUS.read_text(encoding="utf-8"))
    pin = next(p for p in e2e["project"] if p["name"] == "django")
    django = next(c for c in bench.load_corpus(REAL_CORPUS) if c.name == "django")
    assert django.tag == pin["tag"]
    assert django.commit == pin["commit"]


def test_load_corpus_keeps_file_order_and_defaults_subdir_to_none(bench, tmp_path):
    pytest.importorskip("tomllib")
    path = write_corpus(
        tmp_path / "corpus.toml",
        project_body(name="zeta"),
        project_body(name="alpha", subdir="src"),
        project_body(name="mid"),
    )
    corpora = bench.load_corpus(path)
    assert [c.name for c in corpora] == ["zeta", "alpha", "mid"]
    assert [c.subdir for c in corpora] == [None, "src", None]
    assert corpora[0] == bench.Corpus(
        name="zeta",
        url="https://github.com/example/alpha",
        tag="v1.0",
        commit="a" * 40,
        target_version="py312",
    )


def test_load_corpus_without_projects_is_an_error(bench, tmp_path):
    pytest.importorskip("tomllib")
    path = tmp_path / "corpus.toml"
    path.write_text("# no projects here\n", encoding="utf-8")
    with pytest.raises(ValueError, match="project"):
        bench.load_corpus(path)


@pytest.mark.parametrize("key", ["name", "url", "tag", "commit", "target_version"])
def test_load_corpus_missing_required_key_is_an_error(bench, tmp_path, key):
    pytest.importorskip("tomllib")
    path = write_corpus(tmp_path / "corpus.toml", project_body(**{key: None}))
    with pytest.raises(ValueError, match=key) as excinfo:
        bench.load_corpus(path)
    if key != "name":
        assert "alpha" in str(excinfo.value), "the message names the project when it is known"


@pytest.mark.parametrize(
    "commit",
    [
        pytest.param("a" * 39, id="too-short"),
        pytest.param("a" * 41, id="too-long"),
        pytest.param("A" * 40, id="uppercase"),
        pytest.param("g" * 40, id="not-hex"),
        pytest.param("", id="empty"),
    ],
)
def test_load_corpus_bad_commit_is_an_error(bench, tmp_path, commit):
    pytest.importorskip("tomllib")
    path = write_corpus(tmp_path / "corpus.toml", project_body(commit=commit))
    with pytest.raises(ValueError, match="commit"):
        bench.load_corpus(path)


def test_load_corpus_duplicate_name_is_an_error(bench, tmp_path):
    pytest.importorskip("tomllib")
    path = write_corpus(
        tmp_path / "corpus.toml", project_body(name="dup"), project_body(name="dup")
    )
    with pytest.raises(ValueError, match="dup"):
        bench.load_corpus(path)


# ---------------------------------------------------------------- 2. cache and tree paths


def test_cache_root_uses_the_environment_variable(bench, monkeypatch, tmp_path):
    monkeypatch.setenv("KNAR_BENCH_CACHE", str(tmp_path / "cache"))
    assert bench.cache_root() == tmp_path / "cache"


@pytest.mark.parametrize("value", [None, ""], ids=["unset", "empty"])
def test_cache_root_default(bench, monkeypatch, value):
    if value is None:
        monkeypatch.delenv("KNAR_BENCH_CACHE", raising=False)
    else:
        monkeypatch.setenv("KNAR_BENCH_CACHE", value)
    assert bench.cache_root() == Path.home() / ".cache" / "knar-bench"


def test_checkout_path_is_the_commit_under_the_cache(bench, monkeypatch, tmp_path):
    monkeypatch.setenv("KNAR_BENCH_CACHE", str(tmp_path))
    assert bench.checkout_path(make_corpus(bench)) == tmp_path / CPYTHON_COMMIT


def test_tree_path_with_and_without_subdir(bench, tmp_path):
    checkout = tmp_path / "checkout"
    assert bench.tree_path(make_corpus(bench, subdir="Lib"), checkout) == checkout / "Lib"
    assert bench.tree_path(make_corpus(bench, "django", subdir=None), checkout) == checkout


# ---------------------------------------------------------------- 3. parse_hyperfine


def test_parse_hyperfine_keeps_order_names_and_values(bench):
    timings = bench.parse_hyperfine(hyperfine_fixture("hyperfine_three.json"))
    assert [t.command for t in timings] == [
        "knar (working tree)",
        BASELINE_LABEL,
        RUFF_LABEL,
    ]
    assert [t.mean for t in timings] == [0.1234, 0.2468, 0.0617]
    assert [t.stddev for t in timings] == [0.0028, 0.0056, 0.0014]
    assert all(isinstance(t, bench.Timing) for t in timings)


def test_parse_hyperfine_null_stddev_becomes_zero(bench):
    timings = bench.parse_hyperfine(hyperfine_fixture("hyperfine_null_stddev.json"))
    assert [t.command for t in timings] == ["knar (working tree)", RUFF_LABEL]
    assert [t.mean for t in timings] == [0.1311, 0.0652]
    assert [t.stddev for t in timings] == [0.0, 0.0]
    assert all(isinstance(t.stddev, float) for t in timings)


@pytest.mark.parametrize("data", [{}, {"result": []}, {"results": None}], ids=str)
def test_parse_hyperfine_without_results_is_an_error(bench, data):
    with pytest.raises(ValueError):
        bench.parse_hyperfine(data)


# ---------------------------------------------------------------- 3b. parse_hyperfine, schemas


def hyperfine2_result(**overrides):
    """One 2.x result with a summary and two measurements; keys given as `None` are dropped."""
    result = {
        "command": "/cache/knar check /cache/Lib",
        "name": "knar (working tree)",
        "measurements": [
            {"time_wall_clock": {"value": 0.12, "unit": "second"}, "exit_code": 1},
            {"time_wall_clock": {"value": 0.13, "unit": "second"}, "exit_code": 0},
        ],
        "summary": {
            "time_wall_clock": {
                "unit": "second",
                "count": 2,
                "mean": 0.125,
                "stddev": 0.007,
                "median": 0.125,
                "min": 0.12,
                "max": 0.13,
            }
        },
    }
    result.update(overrides)
    return {key: value for key, value in result.items() if value is not None}


def hyperfine2(*results):
    return {
        "schema_version": 2,
        "metadata": {"hyperfine_version": "2.0.0"},
        "primary_metric": "time_wall_clock",
        "results": list(results),
    }


def test_timing_exit_codes_default_to_an_empty_tuple(bench):
    timing = bench.Timing("knar", 0.1, 0.01)
    assert timing.exit_codes == ()
    assert bench.Timing("knar", 0.1, 0.01, (1, 1)).exit_codes == (1, 1)


def test_parse_hyperfine_2x_names_means_and_stddevs_from_the_summary(bench):
    timings = bench.parse_hyperfine(hyperfine_fixture("hyperfine2_three.json"))
    assert [t.command for t in timings] == [
        "knar (working tree)",
        BASELINE_LABEL,
        RUFF_LABEL,
    ], "the -n name, not the raw command line"
    assert [t.mean for t in timings] == [0.1234, 0.2468, 0.0617]
    assert [t.stddev for t in timings] == [0.0028, 0.0056, 0.0014]
    assert all(isinstance(t, bench.Timing) for t in timings)


def test_parse_hyperfine_2x_exit_codes_come_from_the_measurements(bench):
    timings = bench.parse_hyperfine(hyperfine_fixture("hyperfine2_three.json"))
    assert [t.exit_codes for t in timings] == [(1, 1, 1)] * 3


def test_parse_hyperfine_2x_exit_codes_keep_measurement_order(bench):
    result = hyperfine2_result(
        measurements=[
            {"exit_code": 1},
            {"exit_code": 0},
            {"exit_code": 127},
            {"exit_code": 1},
        ]
    )
    (timing,) = bench.parse_hyperfine(hyperfine2(result))
    assert timing.exit_codes == (1, 0, 127, 1)
    assert isinstance(timing.exit_codes, tuple)


def test_parse_hyperfine_2x_skips_a_measurement_without_an_exit_code(bench):
    result = hyperfine2_result(measurements=[{"exit_code": 1}, {}, {"exit_code": 0}])
    (timing,) = bench.parse_hyperfine(hyperfine2(result))
    assert timing.exit_codes == (1, 0)


def test_parse_hyperfine_2x_without_measurements_has_no_exit_codes(bench):
    (timing,) = bench.parse_hyperfine(hyperfine2(hyperfine2_result(measurements=None)))
    assert timing.exit_codes == ()
    assert timing.mean == 0.125


def test_parse_hyperfine_2x_reads_the_wall_clock_summary_not_cpu_time(bench):
    result = hyperfine2_result()
    result["summary"]["time_cpu"] = {"unit": "second", "count": 2, "mean": 9.0, "stddev": 8.0}
    result["summary"]["time_user"] = {"unit": "second", "count": 2, "mean": 7.0, "stddev": 6.0}
    (timing,) = bench.parse_hyperfine(hyperfine2(result))
    assert (timing.mean, timing.stddev) == (0.125, 0.007)


def test_parse_hyperfine_2x_without_a_name_falls_back_to_the_command(bench):
    unnamed = hyperfine2_result(name=None, command="./knar check src")
    named = hyperfine2_result(name="Ruff", command="./ruff check src")
    first, second = bench.parse_hyperfine(hyperfine2(unnamed, named))
    assert first.command == "./knar check src"
    assert second.command == "Ruff"


@pytest.mark.parametrize(
    "stddev",
    [pytest.param("null", id="null"), pytest.param("missing", id="missing")],
)
def test_parse_hyperfine_2x_null_or_missing_stddev_becomes_zero(bench, stddev):
    result = hyperfine2_result()
    if stddev == "null":
        result["summary"]["time_wall_clock"]["stddev"] = None
    else:
        del result["summary"]["time_wall_clock"]["stddev"]
    (timing,) = bench.parse_hyperfine(hyperfine2(result))
    assert timing.stddev == 0.0
    assert isinstance(timing.stddev, float)
    assert timing.mean == 0.125


@pytest.mark.parametrize(
    "summary",
    [
        pytest.param(None, id="no-summary"),
        pytest.param({}, id="empty-summary"),
        pytest.param({"time_cpu": {"mean": 0.1, "stddev": 0.0}}, id="no-wall-clock"),
        pytest.param({"time_wall_clock": {"stddev": 0.1}}, id="no-mean"),
        pytest.param({"time_wall_clock": {"mean": None, "stddev": 0.1}}, id="null-mean"),
    ],
)
def test_parse_hyperfine_2x_without_a_wall_clock_mean_is_an_error(bench, summary):
    with pytest.raises(ValueError):
        bench.parse_hyperfine(hyperfine2(hyperfine2_result(summary=summary)))


@pytest.mark.parametrize("data", [{"schema_version": 2}, {"schema_version": 2, "results": None}])
def test_parse_hyperfine_2x_without_results_is_an_error(bench, data):
    with pytest.raises(ValueError):
        bench.parse_hyperfine(data)


def test_parse_hyperfine_1x_exit_codes_come_from_the_exit_codes_key(bench):
    timings = bench.parse_hyperfine(hyperfine_fixture("hyperfine_three.json"))
    assert [t.exit_codes for t in timings] == [(1,) * 10] * 3
    assert all(isinstance(t.exit_codes, tuple) for t in timings)


def test_parse_hyperfine_1x_without_exit_codes_has_an_empty_tuple(bench):
    data = hyperfine_fixture("hyperfine_three.json")
    for result in data["results"]:
        del result["exit_codes"]
    timings = bench.parse_hyperfine(data)
    assert [t.exit_codes for t in timings] == [()] * 3
    assert [t.mean for t in timings] == [0.1234, 0.2468, 0.0617]


def test_parse_hyperfine_1x_reads_the_command_not_a_name(bench):
    data = {
        "results": [
            {"command": "label", "name": "ignored", "mean": 0.5, "stddev": 0.1, "exit_codes": [0]}
        ]
    }
    (timing,) = bench.parse_hyperfine(data)
    assert (timing.command, timing.mean, timing.stddev, timing.exit_codes) == (
        "label",
        0.5,
        0.1,
        (0,),
    )


def test_parse_hyperfine_2x_fixture_renders_the_same_section_as_the_1x_one(bench):
    timings = bench.parse_hyperfine(hyperfine_fixture("hyperfine2_three.json"))
    knar, baseline, ruff = timings
    result = bench.CorpusResult(
        corpus=make_corpus(bench),
        knar=bench.Row("knar (working tree)", 1234, 5, knar.mean, knar.stddev),
        baseline=bench.Row(BASELINE_LABEL, 1234, 5, baseline.mean, baseline.stddev),
        ruff=bench.Row(RUFF_LABEL, 1234, 3, ruff.mean, ruff.stddev),
    )
    assert bench.render_section(result, "origin/main", "abc1234") == EXPECTED_CPYTHON_SECTION


# ---------------------------------------------------------------- 4. count_findings

KNAR_JSON = """[
  {
    "code": "KNR001",
    "message": "Convert `if`/`elif` chain on `status` to a dict dispatch",
    "filename": "resources/test/fixtures/KNR001.py",
    "location": {"row": 51, "column": 5},
    "end_location": {"row": 51, "column": 22},
    "fix": {
      "applicability": "unsafe",
      "message": "Convert to a dict dispatch",
      "edits": [{"content": "{503: lambda: retry()}", "location": {"row": 51, "column": 5}}]
    }
  },
  {
    "code": "KNR002",
    "message": "Use a dict lookup",
    "filename": "resources/test/fixtures/KNR002.py",
    "location": {"row": 3, "column": 1},
    "end_location": {"row": 3, "column": 9},
    "fix": null
  }
]
"""

RUFF_JSON = """[
  {
    "cell": null,
    "code": "SIM116",
    "end_location": {"column": 14, "row": 20},
    "filename": "/cache/Lib/example.py",
    "fix": null,
    "location": {"column": 5, "row": 12},
    "message": "Use a dictionary instead of consecutive `if` statements",
    "noqa_row": 12,
    "url": "https://docs.astral.sh/ruff/rules/if-else-block-instead-of-dict-lookup"
  },
  {
    "cell": null,
    "code": "PLR1714",
    "end_location": {"column": 30, "row": 40},
    "filename": "/cache/Lib/other.py",
    "fix": {"applicability": "unsafe", "edits": [], "message": "Merge into a single comparison"},
    "location": {"column": 8, "row": 40},
    "message": "Consider merging multiple comparisons",
    "noqa_row": 40,
    "url": "https://docs.astral.sh/ruff/rules/repeated-equality-comparison"
  },
  {
    "cell": null,
    "code": "SIM114",
    "end_location": {"column": 10, "row": 7},
    "filename": "/cache/Lib/third.py",
    "fix": null,
    "location": {"column": 1, "row": 5},
    "message": "Combine `if` branches using logical `or` operator",
    "noqa_row": 5,
    "url": "https://docs.astral.sh/ruff/rules/if-with-same-arms"
  }
]
"""


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        pytest.param(KNAR_JSON, 2, id="knar"),
        pytest.param(RUFF_JSON, 3, id="ruff"),
        pytest.param("[]", 0, id="empty-array"),
        pytest.param("[]\n", 0, id="empty-array-newline"),
        pytest.param("", 0, id="empty-text"),
        pytest.param("  \n\t\n", 0, id="whitespace"),
    ],
)
def test_count_findings(bench, text, expected):
    assert bench.count_findings(text) == expected


@pytest.mark.parametrize(
    "text",
    ['{"code": "KNR001"}', "{}", "not json at all", "42", '"text"', "[1, 2"],
    ids=["object", "empty-object", "garbage", "number", "string", "truncated"],
)
def test_count_findings_rejects_anything_but_an_array(bench, text):
    with pytest.raises(ValueError):
        bench.count_findings(text)


# ---------------------------------------------------------------- 5. count_python_files


def test_count_python_files_skips_hidden_directories_and_other_suffixes(bench, tmp_path):
    files = [
        "a.py",
        "b.pyi",
        "c.txt",
        "d.pyc",
        "notes.py.txt",
        "pkg/__init__.py",
        "pkg/sub/module.py",
        "pkg/sub/README.md",
        ".git/hooks.py",
        ".hidden/inside.py",
        "pkg/.cache/deep.py",
    ]
    for name in files:
        path = tmp_path / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("x = 1\n", encoding="utf-8")
    assert bench.count_python_files(tmp_path) == 4


def test_count_python_files_of_an_empty_tree(bench, tmp_path):
    assert bench.count_python_files(tmp_path) == 0


# ---------------------------------------------------------------- 6. ratio, format_time, label


@pytest.mark.parametrize(
    ("mean", "baseline", "expected"),
    [(0.5, 2.0, 0.25), (3.0, 1.5, 2.0), (1.0, 1.0, 1.0), (0.0, 1.0, 0.0)],
)
def test_ratio(bench, mean, baseline, expected):
    assert bench.ratio(mean, baseline) == pytest.approx(expected)


@pytest.mark.parametrize("baseline", [0.0, -1.0])
def test_ratio_needs_a_positive_baseline(bench, baseline):
    with pytest.raises(ValueError):
        bench.ratio(1.0, baseline)


@pytest.mark.parametrize(
    ("mean", "stddev", "expected"),
    [
        (0.1234, 0.00567, "123.4 ms ± 5.7 ms"),
        (1.5, 0.25, "1500.0 ms ± 250.0 ms"),
        (0.0421, 0.0003, "42.1 ms ± 0.3 ms"),
        (0.0, 0.0, "0.0 ms ± 0.0 ms"),
    ],
)
def test_format_time(bench, mean, stddev, expected):
    assert bench.format_time(mean, stddev) == expected


@pytest.mark.parametrize(
    ("ref", "short_hash", "expected"),
    [
        ("origin/main", "abc1234", "knar `origin/main` (`abc1234`)"),
        ("v0.1.0", "deadbee", "knar `v0.1.0` (`deadbee`)"),
    ],
)
def test_baseline_label(bench, ref, short_hash, expected):
    assert bench.baseline_label(ref, short_hash) == expected


# ---------------------------------------------------------------- 7. render_section

EXPECTED_CPYTHON_SECTION = """\
### cpython v3.14.11 (`Lib`)

Commit `28de0e370c67`. Baseline: knar `origin/main` (`abc1234`).

| tool | files | findings | mean ± σ | ratio to baseline |
| --- | ---: | ---: | ---: | ---: |
| knar (working tree) | 1234 | 5 | 123.4 ms ± 2.8 ms | 0.50x |
| knar `origin/main` (`abc1234`) | 1234 | 5 | 246.8 ms ± 5.6 ms | 1.00x |
| ruff 0.17.6 (SIM114, SIM116, PLR1714) | 1234 | 3 | 61.7 ms ± 1.4 ms | 0.25x |
"""


def test_render_section_with_subdir_is_exact(bench):
    result = result_from_fixture(bench, make_corpus(bench))
    assert bench.render_section(result, "origin/main", "abc1234") == EXPECTED_CPYTHON_SECTION


def test_render_section_without_subdir_has_a_plain_heading(bench):
    result = result_from_fixture(bench, make_corpus(bench, "django", subdir=None))
    section = bench.render_section(result, "origin/main", "abc1234")
    lines = section.splitlines()
    assert lines[0] == "### django 6.1.4"
    assert lines[1] == ""
    assert lines[2] == "Commit `839abf0081a9`. Baseline: knar `origin/main` (`abc1234`)."
    assert section.endswith("\n")
    assert section.count("\n| ") == 5, "a header, a separator and three rows"


def test_render_section_names_the_baseline_ref_and_hash_it_is_given(bench):
    result = result_from_fixture(bench, make_corpus(bench))
    section = bench.render_section(result, "v0.1.0", "deadbee")
    assert "Baseline: knar `v0.1.0` (`deadbee`)." in section.splitlines()[2]


def test_render_section_rows_in_order_with_ratios_to_the_baseline(bench):
    corpus = make_corpus(bench)
    result = bench.CorpusResult(
        corpus=corpus,
        knar=bench.Row("K", 10, 1, 3.0, 0.1),
        baseline=bench.Row("B", 10, 1, 2.0, 0.1),
        ruff=bench.Row("R", 10, 1, 0.5, 0.1),
    )
    rows = bench.render_section(result, "origin/main", "abc1234").splitlines()[-3:]
    assert [row.split(" | ")[0] for row in rows] == ["| K", "| B", "| R"]
    assert [row.rsplit(" | ", 1)[1] for row in rows] == ["1.50x |", "1.00x |", "0.25x |"]


# ---------------------------------------------------------------- 7b. read errors (Amendment 2)

EXPECTED_CPYTHON_SECTION_WITH_ERRORS = (
    EXPECTED_CPYTHON_SECTION
    + "\n"
    + "- knar (working tree) could not read 3 files (exit 2); "
    + "the other files are timed and counted.\n"
    + "- knar `origin/main` (`abc1234`) could not read 3 files (exit 2); "
    + "the other files are timed and counted.\n"
)


def with_errors(result, **errors):
    """`result` with `errors` set on the named rows (`knar`, `baseline`, `ruff`)."""
    return dataclasses.replace(
        result,
        **{
            name: dataclasses.replace(getattr(result, name), errors=n) for name, n in errors.items()
        },
    )


def test_row_errors_default_to_zero(bench):
    row = bench.Row("tool", 10, 2, 0.5, 0.1)
    assert row.errors == 0
    assert bench.Row("tool", 10, 2, 0.5, 0.1, 3).errors == 3
    assert bench.Row("tool", 10, 2, 0.5, 0.1, errors=4).errors == 4


def test_row_without_errors_equals_one_with_zero_errors(bench):
    assert bench.Row("tool", 10, 2, 0.5, 0.1) == bench.Row("tool", 10, 2, 0.5, 0.1, errors=0)


def test_count_read_errors_of_the_real_cpython_stderr(bench):
    text = (FIXTURES / "knar_read_errors.stderr").read_text(encoding="utf-8")
    assert bench.count_read_errors(text) == 3


@pytest.mark.parametrize("text", ["", "\n", "   \n\t\n  "], ids=["empty", "newline", "whitespace"])
def test_count_read_errors_of_blank_text_is_zero(bench, text):
    assert bench.count_read_errors(text) == 0


@pytest.mark.parametrize(
    "text",
    [
        "error: unknown rule `KNR999`\n",
        "warning: Failed to read /cache/Lib/a.py: stream did not contain valid UTF-8\n",
        "  error: Failed to read /cache/Lib/a.py: stream did not contain valid UTF-8\n",
        "knar: error: Failed to read /cache/Lib/a.py: stream did not contain valid UTF-8\n",
        "note: error: Failed to read /cache/Lib/a.py: boom\n",
        "error: failed to read /cache/Lib/a.py: boom\n",
    ],
    ids=["other-error", "warning", "indented", "prefixed", "mid-line", "lower-case"],
)
def test_count_read_errors_ignores_lines_that_are_not_knars_read_error(bench, text):
    assert bench.count_read_errors(text) == 0


def test_count_read_errors_counts_only_the_matching_lines_of_a_mix(bench):
    text = (
        "warning: something odd\n"
        "error: Failed to read /cache/Lib/a.py: stream did not contain valid UTF-8\n"
        "error: unknown rule `KNR999`\n"
        "\n"
        "see: error: Failed to read /cache/Lib/b.py: not at line start\n"
        "error: Failed to read /cache/Lib/c.py: stream did not contain valid UTF-8\n"
    )
    assert bench.count_read_errors(text) == 2


def test_count_read_errors_counts_a_last_line_without_a_newline(bench):
    assert bench.count_read_errors("error: Failed to read /cache/a.py: boom") == 1


def test_render_section_with_zero_errors_everywhere_is_unchanged(bench):
    result = with_errors(result_from_fixture(bench, make_corpus(bench)), knar=0, ruff=0)
    assert bench.render_section(result, "origin/main", "abc1234") == EXPECTED_CPYTHON_SECTION


def test_render_section_with_read_errors_on_knar_and_baseline_is_exact(bench):
    result = with_errors(result_from_fixture(bench, make_corpus(bench)), knar=3, baseline=3)
    section = bench.render_section(result, "origin/main", "abc1234")
    assert section == EXPECTED_CPYTHON_SECTION_WITH_ERRORS
    assert section.endswith("\n")


def test_render_section_note_is_singular_for_one_file(bench):
    result = with_errors(result_from_fixture(bench, make_corpus(bench)), knar=1)
    assert bench.render_section(result, "origin/main", "abc1234") == (
        EXPECTED_CPYTHON_SECTION
        + "\n"
        + "- knar (working tree) could not read 1 file (exit 2); "
        + "the other files are timed and counted.\n"
    )


def test_render_section_note_is_plural_for_two_files(bench):
    result = with_errors(result_from_fixture(bench, make_corpus(bench)), baseline=2)
    section = bench.render_section(result, "origin/main", "abc1234")
    assert section.endswith(
        "\n- knar `origin/main` (`abc1234`) could not read 2 files (exit 2); "
        "the other files are timed and counted.\n"
    )


@pytest.mark.parametrize(
    ("row", "tool"),
    [
        pytest.param("knar", "knar (working tree)", id="knar"),
        pytest.param("baseline", "knar `origin/main` (`abc1234`)", id="baseline"),
        pytest.param("ruff", RUFF_LABEL, id="ruff"),
    ],
)
def test_render_section_has_a_note_only_for_the_row_with_errors(bench, row, tool):
    result = with_errors(result_from_fixture(bench, make_corpus(bench)), **{row: 3})
    section = bench.render_section(result, "origin/main", "abc1234")
    assert section == (
        EXPECTED_CPYTHON_SECTION
        + f"\n- {tool} could not read 3 files (exit 2); the other files are timed and counted.\n"
    )
    assert section.count("could not read") == 1


def test_render_section_notes_follow_row_order_after_one_blank_line(bench):
    result = with_errors(result_from_fixture(bench, make_corpus(bench)), ruff=2, baseline=1, knar=3)
    section = bench.render_section(result, "origin/main", "abc1234")
    table, _, notes = section.partition("\n\n- ")
    assert table + "\n" == EXPECTED_CPYTHON_SECTION.rstrip("\n") + "\n"
    note_lines = ("- " + notes).splitlines()
    assert [line.split(" could not")[0] for line in note_lines] == [
        "- knar (working tree)",
        "- knar `origin/main` (`abc1234`)",
        f"- {RUFF_LABEL}",
    ]
    assert [line.split("read ")[1].split(" (")[0] for line in note_lines] == [
        "3 files",
        "1 file",
        "2 files",
    ]
    assert section.endswith("\n") and not section.endswith("\n\n")


# ---------------------------------------------------------------- 8. render_report


def test_render_report_header_settings_and_sections(bench):
    results = [
        result_from_fixture(bench, make_corpus(bench)),
        result_from_fixture(bench, make_corpus(bench, "django", subdir=None)),
    ]
    report = bench.render_report(
        results, "origin/main", "abc1234", "16 cores, Example CPU, Debian", "2026-12-10 09:30"
    )
    assert report.startswith(
        "# knar ecosystem benchmark\n\n2026-12-10 09:30, 16 cores, Example CPU, Debian.\n\n"
    )
    settings = report.split("\n\n")[2]
    assert "hyperfine" in settings
    assert bench.RUFF_VERSION in settings
    assert bench.RUFF_RULES.replace(",", ", ") in settings or bench.RUFF_RULES in settings
    sections = [bench.render_section(r, "origin/main", "abc1234") for r in results]
    assert report.endswith("\n".join(sections))
    positions = [report.index(section) for section in sections]
    assert positions == sorted(positions)
    assert report.index("### cpython") < report.index("### django")


def test_render_report_of_one_result_ends_with_its_section(bench):
    result = result_from_fixture(bench, make_corpus(bench))
    report = bench.render_report([result], "origin/main", "abc1234", "machine", "now")
    assert report.endswith(EXPECTED_CPYTHON_SECTION)
    assert "now, machine.\n\n" in report


# ---------------------------------------------------------------- 9. over_max_ratio


def test_over_max_ratio_without_a_limit_is_empty(bench):
    results = [result_with_means(bench, "cpython", 100.0, 1.0)]
    assert bench.over_max_ratio(results, None) == []


def test_over_max_ratio_names_the_corpus_that_is_over(bench):
    results = [
        result_with_means(bench, "cpython", 1.0, 1.0),
        result_with_means(bench, "django", 1.5, 1.0),
    ]
    assert bench.over_max_ratio(results, 1.2) == ["django"]


def test_over_max_ratio_equal_is_not_over(bench):
    results = [result_with_means(bench, "cpython", 2.0, 1.0)]
    assert bench.over_max_ratio(results, 2.0) == []


def test_over_max_ratio_lists_several_corpora_in_order(bench):
    results = [
        result_with_means(bench, "cpython", 3.0, 1.0),
        result_with_means(bench, "mid", 0.5, 1.0),
        result_with_means(bench, "django", 2.5, 1.0),
    ]
    assert bench.over_max_ratio(results, 2.0) == ["cpython", "django"]


# ---------------------------------------------------------------- 10. default_out


def test_default_out_under_the_given_root(bench, tmp_path):
    assert bench.default_out(date(2026, 12, 10), tmp_path) == (
        tmp_path / "local" / "bench-2026-12-10.md"
    )


def test_default_out_root_is_the_repository(bench):
    assert bench.default_out(date(2026, 1, 2)) == REPO_ROOT / "local" / "bench-2026-01-02.md"


# ---------------------------------------------------------------- 11. parse_args


def test_parse_args_defaults(bench):
    args = bench.parse_args([])
    assert args.baseline_ref == "origin/main"
    assert args.max_ratio is None
    assert args.out is None
    assert args.corpus == bench.DEFAULT_CORPUS
    assert args.only is None
    assert args.warmup == 2
    assert args.min_runs == 10
    assert args.knar_bin is None


def test_parse_args_values(bench, tmp_path):
    args = bench.parse_args(
        [
            "--baseline-ref",
            "v0.1.0",
            "--max-ratio",
            "1.25",
            "--out",
            str(tmp_path / "out.md"),
            "--corpus",
            str(tmp_path / "c.toml"),
            "--warmup",
            "1",
            "--min-runs",
            "3",
            "--knar-bin",
            str(tmp_path / "knar"),
        ]
    )
    assert args.baseline_ref == "v0.1.0"
    assert args.max_ratio == 1.25
    assert args.out == tmp_path / "out.md"
    assert args.corpus == tmp_path / "c.toml"
    assert args.warmup == 1
    assert args.min_runs == 3
    assert args.knar_bin == tmp_path / "knar"


def test_parse_args_only_is_repeatable(bench):
    assert bench.parse_args(["--only", "django", "--only", "cpython"]).only == [
        "django",
        "cpython",
    ]
    assert bench.parse_args(["--only", "django"]).only == ["django"]


@pytest.mark.parametrize("value", ["0", "-1", "abc"])
def test_parse_args_rejects_a_bad_max_ratio(bench, value):
    with pytest.raises(SystemExit) as excinfo:
        bench.parse_args(["--max-ratio", value])
    assert excinfo.value.code == 2
