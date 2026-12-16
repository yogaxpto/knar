# knar

> **knar** *(n.)*: a knot or gnarl in wood.

A fast Python linter, written in Rust, that finds tangled control flow and suggests (and auto-fixes) cleaner guards, starting with turning `if`/`elif` chains into `match` statements.

```python
# before
if status == 200:
    handle_ok()
elif status == 404 or status == 410:
    handle_missing()
else:
    fail(status)

# after `knar check --fix`
match status:
    case 200:
        handle_ok()
    case 404 | 410:
        handle_missing()
    case _:
        fail(status)
```

knar follows the same idea as [Ruff](https://github.com/astral-sh/ruff): a tool built in Rust so that Python projects work better. It is fast, ships as a single binary installable with `pip` or `uv`, and is configured from `pyproject.toml` or `knar.toml`. It only applies a fix by default when the rewrite keeps the code's behaviour under the assumptions listed in [What Safe means](knar-build-guide.md#what-safe-means).

**Status:** early development. `knar check` finds the Python files under the given paths and reports findings and syntax errors as text, concise, JSON or GitHub Actions annotations (`--output-format text|concise|json|github`). It ships KNR001 (`if-chain-to-match`) and KNR002 (`isinstance-chain-to-match`) with `--fix`, `--unsafe-fixes` and `--diff`; their safe fixes are checked by a differential test harness. `knar rules` lists the rules and `knar rule KNR001` prints a rule's documentation. The published `0.0.0` releases are placeholders.

In CI, `knar check --output-format github` puts each finding inline on the pull request's diff and still exits `1` when there are findings:

```yaml
- run: knar check --output-format github
```

## Configuration

knar reads `[tool.knar]` in `pyproject.toml`, or a `knar.toml` with the same keys at the top level. For each file it uses the nearest directory, searching up from the file's own, that holds either file; nothing is merged from configs further up, and `knar.toml` wins when both are in one directory. Paths and patterns are relative to the config file.

```toml
# pyproject.toml
[tool.knar]
target-version = "py312"         # default: [project].requires-python, else py310
select = ["KNR001"]              # default: every rule; prefixes and ALL work
extend-exclude = ["migrations/"]

[tool.knar.rules.if-chain-to-match]
min-branches = 2                 # default 3

[tool.knar.per-file-ignores]
"tests/**" = ["KNR001"]
```

The same in `knar.toml`:

```toml
target-version = "py312"
select = ["KNR001"]
extend-exclude = ["migrations/"]

[rules.if-chain-to-match]
min-branches = 2

[per-file-ignores]
"tests/**" = ["KNR001"]
```

On the command line, `--target-version`, `--select`, `--ignore` and `--extend-select` override the config like Ruff's options of the same names, and `--force-exclude` skips files named on the command line that the config excludes (for pre-commit). Every key and the default exclude list are in [the build guide, section 7](knar-build-guide.md#7-cli-and-configuration).

### Suppressing findings

knar reads Ruff-style suppression comments. A suppressed finding is not reported, not counted and not fixed.

```python
if status == 200:  # noqa: KNR001
    ...
elif status == 404:
    ...
```

- `# noqa: KNR001, KNR002` goes on the line where the finding starts (for a chain, the `if` line). Other tools' codes may share the list, and a bare `# noqa` covers every rule on its line.
- `# knar: ignore[KNR001]` does the same.
- `# knar: noqa` on a line of its own silences the whole file; `# knar: noqa: KNR001` silences only that rule in the file.

Syntax errors are always reported.

## Performance

`uv run scripts/bench.py` times `knar check` with `hyperfine` on the corpora pinned in `tests/bench/corpus.toml`, against Ruff `0.17.6` on its closest rules (`SIM114`, `SIM116`, `PLR1714`) and against knar built from `--baseline-ref` (default `origin/main`), and writes a markdown table to `local/bench-<date>.md`. The manual `bench` workflow runs it on GitHub (see [the build guide, section 8](knar-build-guide.md#8-testing-strategy)). First numbers, on 2026-12-10, on a 16-core aarch64 Docker Desktop VM on an Apple silicon host (Debian 12; no CPU model in `/proc/cpuinfo`): CPython 3.14.11 `Lib/` (1876 files) in 120 ms ± 31 ms (Ruff 108 ms ± 22 ms), Django 6.1.4 (2922 files) in 92 ms ± 8 ms (Ruff 71 ms ± 16 ms).

## License

MIT
