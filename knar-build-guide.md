# knar — Build Guide

> **knar** *(n.)* — a knot or gnarl in wood.
> A fast Python linter, written in Rust, that finds tangled control flow and suggests (and auto-fixes) cleaner guards — starting with turning `if`/`elif` chains into `match` statements.

---

## 1. Vision and scope

**What knar is**
- A Rust-built CLI for the Python ecosystem, in the spirit of Ruff: fast, single binary, installable with `pip`/`uv`, configured from `pyproject.toml`.
- Focused on **control-flow and guard quality**: branching that should be a `match`, guards that should be early returns, patterns that should be structural.
- Every rule reports a diagnostic; rules that can be fixed **safely** also offer an auto-fix.

**What knar is not**
- Not a Ruff replacement or add-on. It shares Ruff's idea (a tool built in Rust so that Python projects work better) and borrows its parser crates, but it is a separate tool with its own rules. If Ruff already has a rule (e.g. `RET505` superfluous `else` after `return`), knar does not duplicate it. `SIM116` turns a chain of at least three `<name> == <literal>` arms that return values with no effect (no call, subscript or arithmetic) into a dict lookup: on Python 3.8 and 3.9 knar leaves exactly those chains to it, and covers the rest, such as arms that run code, returns with a call, `in` arms, attribute subjects and enum keys (KNR001 rewrites them into a dict dispatch).
- Not a formatter. Fixes produce valid code; users run `ruff format` afterwards if they want.
- No type inference in v1. Rules must be decidable from syntax alone.

**Design principles**
1. **Correctness over coverage.** A missed suggestion is fine; a fix that changes behaviour is a bug. When in doubt, report without a fix, or skip.
2. **Fast by default.** Parallel across files, one parse per file, no Python runtime needed.
3. **Familiar UX.** Same mental model as Ruff: `check`, `--fix`, `--diff`, `select`/`ignore`, `# noqa: KNR001`.

---

## 2. Tech stack

| Concern | Choice | Notes |
|---|---|---|
| Language | Rust (stable, edition 2024) | |
| Python parser / AST | `ruff_python_parser`, `ruff_python_ast`, `ruff_text_size`, `ruff_source_file` | Published by Astral on crates.io (0.0.23 at time of writing). They are labelled *internal component crates* — **pin exact versions** (`=0.0.23`) and upgrade deliberately. |
| Comment/trivia helpers | `ruff_python_trivia` | Detect comments inside a chain before fixing. |
| CLI | `clap` (derive) | |
| File discovery | `ignore` | Respects `.gitignore`, same as Ruff. |
| Parallelism | `rayon` | One file per task. |
| Config | `serde` + `toml` | Read `[tool.knar]` from `pyproject.toml`, or `knar.toml`. |
| Diagnostic rendering | `annotate-snippets` | Ruff-style code frames. |
| Diffs | `similar` | For `--diff`. |
| Errors | `anyhow` (bin), `thiserror` (libs) | |
| Tests | `insta` (snapshots) | Plus Python-side differential tests (see §8). |
| Packaging | `maturin` with `bindings = "bin"` | Ships the binary inside a PyPI wheel, like Ruff. |

**Fallback if the Ruff crates become painful:** `tree-sitter-python` (stable API, but a CST with less semantic structure). Keep the parser behind a thin internal module so a swap stays possible.

---

## 3. Repository layout

```
knar/
├── Cargo.toml                # workspace
├── pyproject.toml            # maturin packaging
├── .pre-commit-hooks.yaml
├── crates/
│   ├── knar/                 # binary: CLI, I/O, output, exit codes
│   ├── knar_linter/          # checker, rule registry, rules, fixes
│   │   ├── rule_docs/        # byte-identical copy of docs/rules/, embedded by Rule::docs()
│   │   └── src/rules/
│   │       ├── mod.rs
│   │       ├── if_chain_to_match.rs      # KNR001
│   │       ├── isinstance_chain.rs       # KNR002
│   │       └── ...
│   ├── knar_diagnostics/     # Diagnostic, Fix, Edit, Applicability
│   ├── knar_workspace/       # config loading, file discovery, settings
│   └── knar_python/          # re-exports of pinned ruff_* crates + helpers
├── resources/test/fixtures/  # Python input files per rule
└── docs/rules/               # one .md page per rule (canonical; copied to crates/knar_linter/rule_docs/)
```

Workspace `Cargo.toml` sketch:

```toml
[workspace]
members = ["crates/*"]
resolver = "3"

[workspace.package]
edition = "2024"
license = "MIT"

[workspace.dependencies]
ruff_python_parser = "=0.0.23"
ruff_python_ast    = "=0.0.23"
ruff_python_trivia = "=0.0.23"
ruff_text_size     = "=0.0.23"
ruff_source_file   = "=0.0.23"
clap       = { version = "4", features = ["derive"] }
ignore     = "0.4"
rayon      = "1"
serde      = { version = "1", features = ["derive"] }
toml       = "0.8"
annotate-snippets = "0.11"
similar    = "2"
anyhow     = "1"
thiserror  = "2"
insta      = "1"
```

> Check the latest versions with `cargo search <crate>` when you start; versions above are a starting point.

---

## 4. Architecture

```
files ──► discover (ignore) ──► rayon par_iter
                                   │
                                   ▼
                     read source ─► parse (ruff_python_parser)
                                   │
                                   ▼
                     Checker walks AST (ruff_python_ast::visitor)
                       └─ dispatches nodes to enabled rules
                          (select / ignore / per-file-ignores)
                                   │
                                   ▼
                     Vec<Diagnostic { code, range, message, fix: Option<Fix> }>
                                   │
                     filter by # noqa / # knar: ignore / # knar: noqa
                                   │
              ┌────────────────────┼─────────────────────┐
              ▼                    ▼                     ▼
          report              --diff                 --fix
     (text/json/github)   (similar unified diff)  (apply edits, re-parse,
                                                   loop until stable)
```

### Core types (`knar_diagnostics`)

```rust
pub struct Diagnostic {
    pub rule: Rule,              // e.g. Rule::IfChainToMatch
    pub range: TextRange,
    pub message: String,
    pub fix: Option<Fix>,
}

pub struct Fix {
    pub edits: Vec<Edit>,        // non-overlapping
    pub applicability: Applicability,
}

pub struct Edit {
    pub range: TextRange,
    pub content: String,
}

pub enum Applicability {
    Safe,        // applied by --fix
    Unsafe,      // applied only with --unsafe-fixes
    DisplayOnly, // shown, never applied
}
```

### Rule registry

- Each rule is a unit struct with metadata: `code`, `name`, `summary`, `fix_availability`, `min_python`.
- A `Rule` enum (generated by a small `macro_rules!`) lists all rules so `select`/`ignore` can be parsed and validated.
- The `Checker` holds the enabled-rule set and calls each rule's `check_<node>` hook only if enabled.

### Fix strategy: text edits, not AST regeneration

Regenerating code from the AST loses comments and formatting. Instead:
1. Build the new `match` header and `case` lines as strings.
2. **Reuse each branch body by slicing the original source** (`&source[body_range]`), re-indented by one level.
3. Emit one `Edit` replacing the whole `if` statement's range.
4. After applying, **re-parse the file**; if parsing fails, discard the fix and report an internal error (this guard should never fire, but it protects users).
5. Re-run checks and repeat until no fixes apply (cap at ~10 iterations, like Ruff).

---

## 5. Rule catalogue (initial)

Code prefix: **`KNR`**. Group by hundreds as the project grows.

| Code | Name | Fix | Summary |
|---|---|---|---|
| KNR001 | `if-chain-to-match` | Safe* on 3.10+ (Unsafe for an attribute subject, except `M.a`), Unsafe on 3.8/3.9 | `if`/`elif` chain comparing one subject with `==` to literals → `match`; on 3.8/3.9 → dict dispatch (`{...}.get(x, lambda: ...)()`) |
| KNR002 | `isinstance-chain-to-match` | Safe* (Unsafe for an attribute subject, except `M.a`, or a class that is not a safe name) | Chain of `isinstance(x, T)` → `case T():` class patterns |
| KNR003 | `membership-chain-to-match` | Safe* | `x in (1, 2)` branches → `case 1 \| 2:` (folded into KNR001 output) |
| KNR004 | `len-index-chain-to-match` | Unsafe | `len(x) == 2 and x[0] == "a"` → sequence patterns |
| KNR005 | `mapping-check-to-match` | Unsafe | `"type" in d and d["type"] == "x"` → mapping patterns |
| KNR101 | `nested-guard-to-early-return` | Unsafe | `if cond:` wrapping the whole function body → invert and return early |
| KNR102 | `duplicate-case-pattern` | None | Two `case` clauses with an identical pattern |
| KNR103 | `match-missing-default` | None | `match` with no `case _:` and no exhaustive structure (opt-in) |

\*Safe only when every condition in §6 holds and the assumption of [What Safe means](#what-safe-means) is accepted; an attribute subject other than the `M.a` of that section gets Unsafe, and a chain that fails a condition is reported with `DisplayOnly`.

Ship **KNR001 + KNR002** in v0.1. Everything else comes later.

---

## 6. KNR001 and KNR002 semantics — when the conversion is equivalent

This is the heart of the project. Get it right and document it on the rule page.

**Trigger:** an `if` with at least `min-branches` (default 3) arms, counting `elif`s and an optional `else`, where every condition fits a supported shape against the *same* subject. On 3.10+ a chain whose first `k` arms fit and whose arm `k + 1` does not is reported too, when `k >= 1` and `k + 1 >= min-branches` (the `case _:` that holds the rest counts as an arm): see bail-out 8.

**Supported condition shapes**

| Condition | Case pattern | Notes |
|---|---|---|
| `x == 1`, `x == "a"`, `x == -2.5`, `x == b"x"` | `case 1:` etc. | Literal value patterns compare with `==`. |
| `x == Color.RED` | `case Color.RED:` | Dotted names are value patterns (`==`). |
| `x is None` / `x is True` / `x is False` | `case None:` / `case True:` / `case False:` | These singletons compare with `is`. |
| `x in (1, 2, 3)` / `x in {...}` / `x in [...]` with literal items | `case 1 \| 2 \| 3:` | |
| `x == 1 or x == 2` | `case 1 \| 2:` | |
| `isinstance(x, int)` | `case int():` | KNR002. Tuple of types → `case int() \| str():`. |
| `else:` | `case _:` | |

**Bail out (no fix, or don't report) when:** (each of 2 to 6 and 8 ends the *prefix* of a partial chain instead of silencing the chain, when one qualifies; see 8)
1. **Target version < 3.8** (no report). Read `target-version` from config, falling back to `requires-python`. On 3.8 and 3.9 KNR001 does not write a `match`: it reports the chain with an Unsafe dict-dispatch fix (see `docs/rules/KNR001.md`), and bails out of the chains the dispatch cannot express (arms of more than one statement or of mixed kinds, return chains without a returning else, chains Ruff's SIM116 reports left to it, `lambda`-scope hazards, keys equal as dict keys, comments). KNR002 stays at 3.10. There is no partial conversion below 3.10, and the dict dispatch is all or nothing.
2. **Subject is not a plain name or attribute chain** (`x`, `self.kind`). A call like `get()` is evaluated once by `match` but once *per branch* by the chain, so the behaviour can differ. An attribute chain is reported, but its fix is **Unsafe** unless it is the one-attribute module subset of [What Safe means](#what-safe-means) (`sys.platform`): a property or descriptor can return a different value on each read, and `match` reads once where the chain reads once per arm.
3. **Subjects differ** between branches, or the subject is on the right side in some branches and you can't normalise it (`1 == x` is fine to flip, but only for int, str and bytes literals; a float, complex or dotted name on the left gets no safe fix. Anything else, bail).
4. **The compared value is a bare name** (`x == LIMIT`). `case LIMIT:` is a *capture pattern* and would always match. This is the most dangerous trap. Only literals and dotted names are allowed.
5. **`x == True` / `x == False` / `x == None`.** Converting to `case True:` changes `==` to `is` (`1 == True`, but `1` does not match `case True:`). Report without a fix (a late arm of this kind ends a prefix instead, see 8).
6. **Walrus or other side effects** in any condition.
7. **Comments** sit between the `if`/`elif` keywords and their colons (they would be lost). Comments *inside* bodies are fine, because bodies are sliced verbatim.
8. **The chain mixes supported and unsupported conditions: convert the supported prefix and nest the rest under `case _:`.** Always on, no option, same codes and messages. The fix is a `case` per prefix arm, then `case _:` holding the rest of the chain verbatim (the `elif` of arm `k + 1` becomes an `if`), indented two levels deeper than the original `if`. It is equivalent because the prefix patterns run first, in order, as the prefix conditions did, and the remainder conditions are the original text, evaluated only when no prefix arm matched; every equivalence condition applies to the prefix only. Applicability is the prefix's verdict: a comment in a prefix header or a multi-line string anywhere gives no fix, a duplicate value (see 9) or a continuation or header-line body anywhere gives display-only. Any arm the rule does not support ends the prefix, and so does an arm whose own shape would make the whole chain display-only or fix-less (`== True/False/None`, a singleton or float/complex item in `in`, a set, a float, complex or dotted literal on the left), so `x == 1 / x == 2 / x == True` gets a Safe fix with `if x == True:` under `case _:`. With no qualifying prefix the old behaviour holds. Details on `docs/rules/KNR001.md`.
9. **Duplicate literals** across branches: the chain silently picks the first, and `match` does too, but flag it because it's almost certainly a bug. In a partial chain the check reads the whole chain: a value compared in the prefix and again in any remainder arm that is a supported comparison on the same subject (even one that would end a prefix, even after an unsupported arm) counts; a remainder arm that does not compare the subject (`y == 1`, `x == LIMIT`) never does.
10. **`x in {set}`.** A set hashes the subject, so an unhashable or oddly hashed subject behaves differently from `case 1 | 2:`. Report with a display-only fix.
11. **Float or complex items in an `in` collection.** Python compares `item == x`, and the `__eq__` of float and complex answers int subclasses itself, while `case` runs `x == item`. Report with a display-only fix.

**Example**

```python
# before
if status == 200:
    handle_ok()
elif status == 404 or status == 410:
    handle_missing()
elif status in (500, 502, 503):
    retry()
else:
    fail(status)

# after (KNR001 fix)
match status:
    case 200:
        handle_ok()
    case 404 | 410:
        handle_missing()
    case 500 | 502 | 503:
        retry()
    case _:
        fail(status)
```

**KNR002 trigger:** an `if` with at least `min-branches` (default 3) arms, counting `elif`s and the `else`, where every condition is `isinstance(x, C)` on the *same* subject, with `C` a class name, a dotted name or a literal tuple of them (or an `or` of these), and an optional `else`. The fix is a `match` with `case C():` patterns. On 3.10+ a chain whose first `k` arms fit and whose arm `k + 1` does not is converted as a partial chain (same rule as KNR001 bail-out 8, the applicability being the prefix's verdict; classes in the remainder don't matter). Its full conditions are on `docs/rules/KNR002.md`.

**KNR002: bail out (don't report) when:**
1. **Target version < 3.10.**
2. **Fewer than `min-branches` arms** (default 3; `[tool.knar.rules.isinstance-chain-to-match] min-branches`).
3. **Subject is not a plain name or attribute chain**, or differs between branches. An attribute subject gets an Unsafe fix for the reason given under KNR001 bail-out 2, unless it is the module subset of [What Safe means](#what-safe-means).
4. **`isinstance` is called another way:** an attribute (`builtins.isinstance`), keyword arguments, `*args`, or not exactly two arguments.
5. **The second argument is not a class name or a non-empty tuple of them:** a call, a subscript, a starred item, a nested tuple, the empty tuple, or a union (`int | str`).
6. **`not` or `and` in a condition**, or `isinstance` arms mixed with KNR001 comparisons in a way no prefix covers. Such an arm ends the prefix: `isinstance` arms then a comparison are a KNR002 partial chain, comparisons then an `isinstance` arm are a KNR001 partial chain, and a chain that starts with one arm of the other kind, or whose prefix plus `case _:` is below `min-branches`, is reported by neither rule.

**KNR002: report without a safe fix when:**
7. **The subject is an attribute chain** other than the module subset of [What Safe means](#what-safe-means). Unsafe, applied only by `--unsafe-fixes`. The same applies to a partial chain's prefix.
8. **A class is not a safe name** (Unsafe, applied only by `--unsafe-fixes`). `case C():` raises `TypeError` when `C` is not a class, and `isinstance` also accepts a tuple, a union or a `typing` alias (`NUMBERS = (int, float)`), so only two kinds are accepted as safe: a builtin type name not bound in the module, and a class bound once at module scope with no decorator and no keywords. Imported and dotted names, constants, aliases, any class after the first item of a tuple (the chain looks up every item, `case A() | B():` stops early), and every name in a module with a star import are unsafe.
9. **The module binds `isinstance`.** The chain calls that binding, `case` runs the built-in. Display-only, never applied.
10. **A body on its header's line, or a backslash continuation in a body.** Display-only.
11. **The rewrite cannot be built exactly:** a comment before a colon, a multi-line string in a body, a class written across lines, indentation that does not extend the `if`'s (tabs, form feeds). No fix.

### What Safe means

A Safe fix is applied by `--fix` with no flag, so its meaning is written down. No fix can be proved equivalent from the syntax alone, so knar does not claim that. A Safe fix keeps the code's behaviour **assuming the comparisons and `isinstance` checks of the chain do not rebind the subject**, through `global`, `nonlocal` or a frame's `f_locals` (which writes through from Python 3.13, PEP 667). The chain reads the subject once per arm, so it sees the new binding; `match` reads it once, so it does not:

```python
class Flip(int):
    def __eq__(self, other):  # rebinds the subject, then answers "no"
        global s
        s = "second"
        return False


s = Flip(0)
if s == "first":
    result = "first"
elif s == "second":  # reads `s` again: the chain picks "second"
    result = "second"
else:
    result = "other"  # `match s:` reads `s` once: it picks "other"
```

Code that rebinds a variable in the middle of its own comparison is rare, and knar assumes it does not happen. That is the same kind of assumption Ruff makes when it calls a fix safe. This holds for a name subject at every scope: knar does not look for `global`, `nonlocal` or module-level subjects. The differential tests that show the difference are named after this contract (see §8).

The same level of risk covers the one attribute shape that stays Safe: `M.a`, exactly one attribute on a name `M` that every binding in the module, at any scope, binds by a plain `import` statement (`import M`, `import M.sub`, `import X as M`, `import X.Y as M`). There is no star import, no `global M`, no `del M` and no other binding of `M` anywhere, so `M` is not a parameter or a local of the chain's function, and `from ... import M` does not count. A module attribute is a plain lookup in the module's `__dict__`. The risks accepted are these: a module `__getattr__` (PEP 562) runs on every read of a missing name, so a lazy loader or deprecation shim would run once per arm in the chain and once in the `match`; `import M` may bind an object that replaced its module in `sys.modules` and has properties; a `__class__` swap on the module; another thread rebinding the attribute between two reads.

Every other attribute subject gets an **Unsafe** fix, applied only by `--fix --unsafe-fixes`, for a full chain and for the prefix of a partial chain:

- `self.kind`, `obj.kind`: a property or descriptor can return a different value on each read, a model field's first read can run a query, and `self` may be a subclass that adds one.
- `from django.db import connection` then `connection.vendor`: `connection` is a proxy with `__getattr__`. A `from` import never counts as a plain `import`.
- `sys.flags.optimize`: the second attribute reads an object of unknown type.

There is no option to make these Safe. A user who wants them applied runs `--fix --unsafe-fixes`, which also enables the other unsafe fixes (KNR002's imported classes, the 3.8 and 3.9 dict dispatch). Ruff's closest rules, PLR1714 and SIM109, are always unsafe for the same reason.

---

## 7. CLI and configuration

### Commands

```bash
knar check [PATHS]...            # default: current directory
knar check --fix                 # apply safe fixes
knar check --fix --unsafe-fixes  # also apply unsafe fixes
knar check --diff                # show fixes as a unified diff, write nothing
knar check --output-format json  # text | json | github | concise
knar check --target-version py39 # beats the config and requires-python
knar check --select KNR001       # replaces the config's select (comma-separated, repeatable)
knar check --ignore KNR002       # adds to the config's ignore
knar check --extend-select KNR002  # adds to the config's select
knar check --force-exclude a.py  # skip named files that discovery would skip
knar rule KNR001                 # print the rule's documentation (a code or a name)
knar rules                       # list all rules: code, name, fix, minimum Python
```

`knar rule` prints `docs/rules/<CODE>.md` as compiled into the binary, so the two cannot drift: the page is canonical, `knar_linter` embeds its byte-identical copy `crates/knar_linter/rule_docs/<CODE>.md` (a packaged crate cannot reach files outside its folder), and `crates/knar_linter/tests/rule_docs.rs` fails until the copy matches; it takes a code (`KNR001`) or a name (`if-chain-to-match`), and an unknown one exits `2`. Both commands accept `--output-format text|json`: `knar rule --output-format json` prints `{code, name, summary, fix, min_python, docs}` with `fix` one of `none`, `sometimes`, `always` and `min_python` like `"3.10"`; `knar rules --output-format json` prints an array of the same objects without `docs`.

**Output formats of `knar check`:**

- `text` (default): `path:row:col: CODE [*] message` per finding, `[*]` when `--fix` would apply its fix under the current flags, then `Found N errors.` and the fix hints.
- `concise`: the same one-line-per-finding report and summary (text prints no code frame yet, so the two are identical today).
- `json`: an array of `{code, message, filename, location, end_location, fix}`; a syntax error has `code: null`.
- `github`: one GitHub Actions workflow command per finding, so CI puts the findings inline on the PR diff; no summary, same exit codes. Values are escaped as Actions requires (`%`, `\r`, `\n`, and `:` / `,` in properties); a syntax error is titled `knar (syntax error)`.

```text
$ knar check --output-format github
::error title=knar (KNR002),file=app.py,line=2,col=5,endLine=2,endColumn=27::app.py:2:5: KNR002 Convert `isinstance` chain on `x` to `match`
```

`--select`, `--ignore` and `--extend-select` work like Ruff's: `--select` replaces the config's `select`, `--ignore` and `--extend-select` add to it. `--force-exclude` is for pre-commit, which passes files by name: a named file that discovery would skip (by `exclude`, `.gitignore` / `.ignore`, or because it is hidden) is not checked. When every named file is excluded, the run passes quietly.

**Exit codes** (same as Ruff): `0` = no violations, `1` = violations found, `2` = config/IO/internal error. A Python file that is not valid UTF-8 is reported as a finding with no rule code at 1:1 (like a syntax error, as Ruff does), so it counts toward exit `1`, not an I/O error; `--fix` and `--diff` leave it untouched. A missing or unreadable file stays exit `2`.

### Configuration (`pyproject.toml` or `knar.toml`)

For each file, knar walks up from the file's directory (that directory first) to the first directory holding a `knar.toml` or a `pyproject.toml`. That file configures it; nothing is merged from configs further up. When both are in one directory, `knar.toml` wins, and `requires-python` is still read from the `pyproject.toml` beside it. A `pyproject.toml` without `[tool.knar]` means the defaults. Paths and patterns are relative to the config file's directory.

```toml
# pyproject.toml
[tool.knar]
target-version = "py312"     # falls back to [project].requires-python
select = ["KNR0"]            # prefix matching, like Ruff
ignore = ["KNR002"]
extend-exclude = ["migrations/"]

[tool.knar.rules.if-chain-to-match]
min-branches = 3

[tool.knar.per-file-ignores]
"tests/**" = ["KNR002"]
```

A `knar.toml` takes the same keys at the top level, with no `[tool.knar]` header:

```toml
# knar.toml
target-version = "py312"
select = ["KNR0"]
ignore = ["KNR002"]
extend-exclude = ["migrations/"]

[rules.if-chain-to-match]
min-branches = 3

[per-file-ignores]
"tests/**" = ["KNR002"]
```

**Keys**

- `target-version`: `py37` to `py314`. Precedence: `--target-version`, then `target-version`, then the lower bound of `[project].requires-python`, then `py310`.
- `select`: the rules to run, by code prefix or `ALL`. Default: every rule.
- `ignore`: the rules to skip. At equal specificity `ignore` wins; otherwise the more specific selector wins (`select = ["KNR001"]` with `ignore = ["KNR0"]` keeps KNR001). An unknown selector is an error.
- `exclude`: gitignore-style patterns of paths to skip. It replaces the default list: `__pypackages__`, `_build`, `buck-out`, `build`, `dist`, `node_modules`, `site-packages`, `venv`.
- `extend-exclude`: patterns added to `exclude` (or to the default list).
- `per-file-ignores`: a table of gitignore-style pattern to the selectors that matching files skip.
- `rules.if-chain-to-match.min-branches` and `rules.isinstance-chain-to-match.min-branches`: the fewest arms a chain needs to be reported, counting the `if`, every `elif` and the `else`. An integer, at least 2; default 3.

Hidden files and directories, and paths listed in `.gitignore` / `.ignore`, are always skipped. A file named on the command line is still checked unless `--force-exclude` is given. Unknown keys, wrong types and unknown rule names are errors: exit 2 with `` error: <file>: `<key path>`: <message> ``.

**Suppression comments** use Ruff's syntax:

- `# noqa: KNR001` on the line where a finding starts (for a chain, the `if` line) suppresses that finding and its fix. Several codes are separated by commas or spaces (`# noqa: KNR001, KNR002`, `# noqa:KNR001,KNR002`), `noqa` may be in any case, and the comment may follow other text (`# type: ignore  # noqa: KNR001`). Codes are matched exactly, so `# noqa: KNR0` suppresses nothing, and other tools' codes in the list (`# noqa: E501, KNR001`) are ignored.
- A bare `# noqa` suppresses every rule on its line.
- `# knar: ignore[KNR001]` (or `[KNR001, KNR002]`) works like `# noqa: KNR001`.
- `# knar: noqa` on a line of its own suppresses every rule in the file; `# knar: noqa: KNR001` suppresses only the listed rules.

Only real comments count, never text inside a string. Syntax errors are never suppressed. Suppressed findings are not printed, not counted and do not change the exit code. A malformed directive (`# noqa:` with no code, `# knar: ignore` without brackets) suppresses nothing.

---

## 8. Testing strategy

1. **Snapshot tests (`insta`)**: one fixture file per rule in `resources/test/fixtures/KNR001.py` holding positive *and* negative cases. A snapshot captures diagnostics plus the fixed output.
2. **Round-trip parse test**: every fixed output must parse cleanly.
3. **Idempotence test**: running `--fix` on already-fixed output produces no further changes.
4. **Differential (behaviour) tests**: the most important layer.
   - A Python harness (`pytest` + `hypothesis`) wraps each fixture chain in a function, runs the original and the knar-fixed version on generated inputs (ints, bools, floats, strings, `None`, enum members, subclasses), and asserts identical results.
   - This catches the `True == 1` and capture-pattern class of bugs automatically.
   - The harness lives in `tests/differential/` and runs on Python 3.10 to 3.14 in CI. The KNR001 dict dispatch tests (`knr001_dispatch_harness.py`, `test_knr001_dispatch_*.py`) also run on 3.8 and 3.9, so the shared code stays importable there. It covers KNR001 and KNR002: `differential_harness.py` holds the shared code, and `knr001_harness.py` and `knr002_harness.py` bind it to each rule's fixture and input strategies. Partial chains (the `partial_*` cases of each fixture) have their own checks in `test_knr001_partial.py` and `test_knr002_partial.py`, with `partial_harness.py` reading each case's fix shape: the prefix becomes `case` arms, the rest stays verbatim under `case _:`, and the fixed function behaves the same on inputs that reach the remainder arms.
   - Attribute subjects other than the module subset get an Unsafe fix, and the bail-out tests show why: a property that returns a different value on each read makes the naive `match` differ. The `sys.platform` case stays in the "fix keeps behaviour" set. The rebinding `__eq__` cases are tests named after the contract in [What Safe means](#what-safe-means): they show the behaviour differs and that the fix is still Safe, by decision.
   - KNR002's Safe and Unsafe fixes must keep behaviour on generated inputs. The two Unsafe cases that change it by design (`NUMBERS = (int, float)` and `IntOrStr = int | str`) are the bail-out regressions, with a `typing` alias and a shadowed `isinstance`.
5. **Ecosystem run**: before each release, run `knar check` over a handful of large open-source repos (e.g. Django, CPython's `Lib/`) and review the diff and the timings.
   - The timings are scripted: `uv run scripts/bench.py` fetches the corpora pinned in `tests/bench/corpus.toml` (CPython `Lib/`, and Django at the same commit as `tests/e2e/corpus.toml`) into `$KNAR_BENCH_CACHE` (default `~/.cache/knar-bench`) and times, with `hyperfine` (2 warm-ups, at least 10 runs), `knar check --output-format json` from the release build against two baselines: Ruff `0.17.6` with the closest rules (`--select SIM114,SIM116,PLR1714 --no-cache`) as the speed reference, and knar built from `--baseline-ref` (default `origin/main`; the previous release tag once one exists) exported with `git archive` into the cache (no git worktree) as the regression guard.
   - It writes one markdown table per corpus (tool, files, findings, mean ± σ, ratio to the knar baseline, with the baseline ref and its short hash in the header) to `local/bench-<date>.md`, or to `--out`. `--max-ratio <x>` exits 1 when knar's mean is more than `x` times the baseline's on any corpus.
   - `.github/workflows/bench.yml` runs it by hand only (`workflow_dispatch`, inputs `baseline-ref` and `max-ratio`) and uploads the table as an artifact.
6. **End-to-end test**: KNR001 and KNR002 over Django at the commit pinned in `tests/e2e/corpus.toml`.
   - It lives in `tests/e2e/` (`test_rules_on_django.py`) and runs locally with `KNAR_E2E=1 pytest tests/e2e` against the release build (`cargo build --release -p knar`, or point `KNAR_BIN` at a binary). In CI it is split in two. The knar checks (everything except Django's suite, `-k 'not django_suite'`) run on every PR and push to `main` (`ci.yml`, job `e2e`). Django's full suite before and after the fix (`-k django_suite`, `e2e-django-suite.yml`) runs on every push to `main`, and on a PR only when it changes a crate's source, the dependency pins, the corpus or the e2e tests.
   - It checks that `knar check` neither crashes nor reports a syntax error CPython accepts, that the findings match the snapshot in `tests/e2e/snapshots/`, that `--diff` equals `--fix`, that every fixed file compiles on the corpus's minimum Python and on 3.14, that only files with a fixable finding change, that a second `--fix` is a no-op, and that Django's full test suite gives the same result before and after the fix.
   - It also runs `--fix --unsafe-fixes` on a second copy with the same checks. The safe-fixed tree must keep Django's suite result; the unsafe-fixed tree's result is reported, never failing the job. The attribute-subject fixes (`self.*`, `t.token_type`) are in the unsafe-fixed tree only.
   - Re-accept the snapshot with `KNAR_E2E_UPDATE=1`. To bump the corpus, edit the commit in `corpus.toml`, re-accept, and review the snapshot diff.
   - It differs from the ecosystem run: the e2e test is a pass/fail correctness test on one pinned project, run in CI; the ecosystem run is a manual review of diffs and timings over several repositories before a release.

---

## 9. Packaging and distribution

**`pyproject.toml`** (repo root):

```toml
[build-system]
requires = ["maturin>=1.16,<2"]
build-backend = "maturin"

[project]
name = "knar"
description = "A fast Python linter for cleaner control flow, written in Rust."
requires-python = ">=3.8"
license = "MIT"
classifiers = ["Programming Language :: Rust", "Topic :: Software Development :: Quality Assurance"]

[tool.maturin]
bindings = "bin"
manifest-path = "crates/knar/Cargo.toml"
```

> `requires-python` is about *installing* the wheel. Linted code can target any version, since knar checks `target-version` before suggesting `match`.

- **CI:** generate a release workflow with `maturin generate-ci github`. It builds wheels for Linux (manylinux + musl), macOS (x86_64 + arm64), and Windows.
- **Installs:** `pip install knar`, `uv tool install knar`, `uvx knar check`, `cargo install knar`.

**pre-commit** (`.pre-commit-hooks.yaml`):

```yaml
- id: knar
  name: knar
  entry: knar check --force-exclude
  language: python
  types_or: [python, pyi]
  require_serial: true
- id: knar-fix
  name: knar (fix)
  entry: knar check --fix --force-exclude
  language: python
  types_or: [python, pyi]
  require_serial: true
```

---

## 10. Roadmap

**M0: Setup (day 1)**
- [x] Reserve the name: publish placeholder `0.0.0` on PyPI, and create the GitHub repo.
- [x] Workspace skeleton, CI (fmt, clippy `-D warnings`, test), MIT license.

**M1: Parse and walk**
- [x] `knar check` discovers files, parses them in parallel, and reports syntax errors cleanly.
- [x] `Checker` + visitor + an empty rule registry; `--output-format text|json`.

**M2: First rule (v0.1.0)**
- [x] KNR001 diagnostics only, all bail-out conditions from §6.
- [x] KNR001 fix with text edits, re-parse guard, `--fix` / `--diff`.
- [x] Differential test harness.
- [x] KNR002 (isinstance chains).

**M3: Config and polish (v0.2)**
- [x] `pyproject.toml` config, `select`/`ignore`, per-file ignores, `# noqa`.
- [x] `knar rule <CODE>` docs, `github` output format.
- [x] Ecosystem benchmark versus a baseline (e.g. time to lint CPython `Lib/`).

**M4: Structural patterns (v0.3+)**
- [ ] KNR004 sequence patterns, KNR005 mapping patterns (unsafe fixes).
- [x] Partial-chain conversion (supported prefix plus `case _:` remainder).
- [ ] KNR101 early-return guards.

**Later**
- [ ] LSP server (`knar server`) for editor integration.
- [ ] Optional type-aware rules (exhaustiveness over `Enum`/`Literal`).
- [ ] Release via maturin and add the pre-commit hook.

---

## 11. First commands

```bash
cargo new --vcs git knar && cd knar
# convert to a workspace, then:
cargo new --lib crates/knar_linter
cargo new --lib crates/knar_diagnostics
cargo new --lib crates/knar_workspace
cargo new --lib crates/knar_python
cargo new crates/knar

cargo add -p knar_python ruff_python_parser@=0.0.23 ruff_python_ast@=0.0.23 \
  ruff_text_size@=0.0.23 ruff_source_file@=0.0.23 ruff_python_trivia@=0.0.23
cargo add -p knar clap --features derive
cargo add -p knar ignore rayon anyhow

uv tool install maturin
maturin develop      # builds and installs into the current venv
knar check examples/
```

---

## 12. References

- Ruff source (architecture to borrow from): https://github.com/astral-sh/ruff
- PEP 634 (match spec), PEP 636 (tutorial): https://peps.python.org/pep-0634/ · https://peps.python.org/pep-0636/
- maturin user guide: https://www.maturin.rs
- Prior art in Python: `matchify` (LibCST-based if→match converter) on PyPI
