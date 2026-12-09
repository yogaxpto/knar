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

knar follows the same idea as [Ruff](https://github.com/astral-sh/ruff): a tool built in Rust so that Python projects work better. It is fast, ships as a single binary installable with `pip` or `uv`, and is configured from `pyproject.toml`. It only offers a fix when the rewrite provably keeps the code's behaviour.

**Status:** early development. `knar check` finds the Python files under the given paths and reports syntax errors (text or JSON). It ships KNR001 (`if-chain-to-match`) and KNR002 (`isinstance-chain-to-match`) with `--fix`, `--unsafe-fixes` and `--diff`; their safe fixes are proved by a differential test harness. The published `0.0.0` releases are placeholders.

## License

MIT
