//! `knar check --fix`, `--unsafe-fixes` and `--diff`: the fixed file, the summary, the
//! diff, the exit codes and the I/O errors.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

/// The §6 example inside a function: four arms, the last an `else`.
const SECTION_6: &str = "\
def handle(status):
    if status == 200:
        handle_ok()
    elif status == 404 or status == 410:
        handle_missing()
    elif status in (500, 502, 503):
        retry()
    else:
        fail(status)
";

const SECTION_6_FIXED: &str = "\
def handle(status):
    match status:
        case 200:
            handle_ok()
        case 404 | 410:
            handle_missing()
        case 500 | 502 | 503:
            retry()
        case _:
            fail(status)
";

/// `SECTION_6` rewritten to a dict dispatch (a target below 3.10): the keys run from the
/// last compared value to the first.
const SECTION_6_DISPATCH: &str = "\
def handle(status):
    {
        503: lambda: retry(),
        502: lambda: retry(),
        500: lambda: retry(),
        410: lambda: handle_missing(),
        404: lambda: handle_missing(),
        200: lambda: handle_ok(),
    }.get(status, lambda: fail(status))()
";

/// The line printed when the only fixes are unsafe.
const NO_FIXES: &str = "No fixes available \
    (1 hidden fix can be enabled with the `--unsafe-fixes` option).\n";

const DISPATCH_MESSAGE: &str = "Convert `if`/`elif` chain on `status` to a dict dispatch";

/// Three call arms without an `else`, in a function: the default is `lambda: None`.
const CALLS_WITHOUT_ELSE: &str = "\
def handle(status):
    if status == 200:
        handle_ok()
    elif status == 404:
        handle_missing()
    elif status == 500:
        retry()
";

const CALLS_WITHOUT_ELSE_DISPATCH: &str = "\
def handle(status):
    {
        500: lambda: retry(),
        404: lambda: handle_missing(),
        200: lambda: handle_ok(),
    }.get(status, lambda: None)()
";

/// Arms that `return` calls and an `else` that returns: the dispatch is returned.
const RETURNED_CALLS: &str = "\
def handle(status):
    if status == 200:
        return ok()
    elif status == 404:
        return missing()
    else:
        return fail(status)
";

const RETURNED_CALLS_DISPATCH: &str = "\
def handle(status):
    return {
        404: lambda: missing(),
        200: lambda: ok(),
    }.get(status, lambda: fail(status))()
";

/// Three arms at the top level, all `pass`.
const CHAIN: &str = "\
if status == 200:
    pass
elif status == 404:
    pass
elif status == 500:
    pass
";

const CHAIN_FIXED: &str = "\
match status:
    case 200:
        pass
    case 404:
        pass
    case 500:
        pass
";

/// `1` is compared twice: reported, the fix is display only.
const DUPLICATE_CHAIN: &str = "\
if other == 1:
    pass
elif other == 2:
    pass
elif other == 1:
    pass
";

/// A fixable chain at line 1, a blank line, then a duplicate chain (display only).
const FIXABLE_THEN_DUPLICATE: &str = "\
if status == 200:
    pass
elif status == 404:
    pass
elif status == 500:
    pass

if other == 1:
    pass
elif other == 2:
    pass
elif other == 1:
    pass
";

/// A chain inside an arm of a chain.
const NESTED: &str = "\
def handle(a, b):
    if a == 1:
        if b == 1:
            return 11
        elif b == 2:
            return 12
        else:
            return 13
    elif a == 2:
        return 2
    else:
        return 3
";

const NESTED_FIXED: &str = "\
def handle(a, b):
    match a:
        case 1:
            match b:
                case 1:
                    return 11
                case 2:
                    return 12
                case _:
                    return 13
        case 2:
            return 2
        case _:
            return 3
";

/// A chain whose `if` header holds a comment before its colon: reported, no fix.
const COMMENT_IN_HEADER_CHAIN: &str = "\
if (status == 1  # one
        or status == 2):
    pass
elif status == 3:
    pass
elif status == 4:
    pass
";

const TAB_THEN_SPACES: &str = "\
def f(x):
\tif x == 1:
\t    return 1
\telif x == 2:
\t    return 2
\telse:
\t    return 3

def g(x):
\tif x == 1:
\t    return 1
\telif x == 2:
\t    return 2
\telse:
\t    return 3
";

const TAB_THEN_SPACES_FIXED: &str = "\
def f(x):
\tmatch x:
\t    case 1:
\t        return 1
\t    case 2:
\t        return 2
\t    case _:
\t        return 3

def g(x):
\tmatch x:
\t    case 1:
\t        return 1
\t    case 2:
\t        return 2
\t    case _:
\t        return 3
";

const INDENTED_CHAIN: &str = "\
def handle(status):
    if status == 200:
        return 1
    elif status == 404:
        return 2
    else:
        return 3
";

const INDENTED_CHAIN_FIXED: &str = "\
def handle(status):
    match status:
        case 200:
            return 1
        case 404:
            return 2
        case _:
            return 3
";

/// Three `==` literal keys, literal returns and a literal `else`: Ruff's SIM116 reports it,
/// so knar leaves it alone on a target below 3.10.
const SIM116_CHAIN: &str = "\
def handle(status):
    if status == 200:
        return 1
    elif status == 404:
        return 2
    elif status == 500:
        return 3
    else:
        return 4
";

/// Runs `knar check <args>` with `dir` as the working directory.
fn check_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_knar"))
        .arg("check")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the knar binary runs")
}

fn write(dir: &Path, relative: &str, content: &str) {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("the parent directory is created");
    }
    fs::write(path, content).expect("the file is written");
}

fn read(dir: &Path, relative: &str) -> String {
    fs::read_to_string(dir.join(relative)).expect("the file is read")
}

fn read_bytes(dir: &Path, relative: &str) -> Vec<u8> {
    fs::read(dir.join(relative)).expect("the file is read")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn exit_code(output: &Output) -> Option<i32> {
    output.status.code()
}

fn json_array(output: &Output) -> Vec<Value> {
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is valid JSON");
    match value {
        Value::Array(items) => items,
        other => panic!("expected a JSON array, got {other}"),
    }
}

fn set_mode(dir: &Path, relative: &str, mode: u32) {
    fs::set_permissions(dir.join(relative), fs::Permissions::from_mode(mode))
        .expect("the permissions are set");
}

/// The names of the entries of `dir`, sorted.
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("the directory is read")
        .map(|entry| {
            entry
                .expect("the entry is read")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

fn inode(dir: &Path, relative: &str) -> u64 {
    fs::metadata(dir.join(relative))
        .expect("the metadata is read")
        .ino()
}

/// Whether CPython compiles the file (a `TabError` or `SyntaxError` makes this false).
fn python_compiles(path: &Path) -> Result<(), String> {
    let output = Command::new("python3")
        .args([
            "-c",
            "import sys; compile(open(sys.argv[1]).read(), sys.argv[1], 'exec')",
        ])
        .arg(path)
        .output()
        .expect("python3 runs");
    if output.status.success() {
        Ok(())
    } else {
        Err(stderr(&output))
    }
}

// --fix

#[test]
fn fix_rewrites_the_section_6_example_inside_a_function_to_a_match() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), SECTION_6_FIXED);
    assert_eq!(
        stdout(&output),
        "Found 1 error (1 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_second_fix_run_passes_and_leaves_the_file_byte_identical() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);
    check_in(tmp.path(), &["a.py", "--fix"]);
    let after_first = read_bytes(tmp.path(), "a.py");

    let second = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(
        stdout(&second),
        "All checks passed!\n",
        "stderr: {}",
        stderr(&second)
    );
    assert_eq!(exit_code(&second), Some(0));
    assert_eq!(read_bytes(tmp.path(), "a.py"), after_first);
}

#[test]
fn a_plain_check_after_a_fix_passes() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);
    check_in(tmp.path(), &["a.py", "--fix"]);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(stdout(&output), "All checks passed!\n");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn fix_applies_the_safe_chain_and_leaves_the_duplicate_chain_reporting_it() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", FIXABLE_THEN_DUPLICATE);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    // The fixed chain is one line longer, so the duplicate chain moves from line 8 to 9.
    assert_eq!(
        stdout(&output),
        "a.py:9:1: KNR001 Convert `if`/`elif` chain on `other` to `match`; \
         `1` is compared more than once\n\
         Found 2 errors (1 fixed, 1 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(
        read(tmp.path(), "a.py"),
        format!("{CHAIN_FIXED}\n{DUPLICATE_CHAIN}")
    );
}

#[test]
fn fix_converts_a_chain_nested_in_an_arm_of_a_chain_in_a_second_round() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", NESTED);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), NESTED_FIXED);
    assert_eq!(
        stdout(&output),
        "Found 2 errors (2 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn fix_counts_and_writes_every_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    write(tmp.path(), "sub/b.py", INDENTED_CHAIN);

    let output = check_in(tmp.path(), &[".", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), CHAIN_FIXED);
    assert_eq!(read(tmp.path(), "sub/b.py"), INDENTED_CHAIN_FIXED);
    assert_eq!(
        stdout(&output),
        "Found 2 errors (2 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn fix_leaves_a_chain_without_a_fix_alone_and_reports_it() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", COMMENT_IN_HEADER_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(
        stdout(&output),
        "a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`\nFound 1 error.\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), COMMENT_IN_HEADER_CHAIN);
}

#[test]
fn fix_honours_the_target_version() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--target-version", "py37"]);

    assert_eq!(stdout(&output), "All checks passed!\n");
    assert_eq!(exit_code(&output), Some(0));
    assert_eq!(read(tmp.path(), "a.py"), SECTION_6);
}

#[test]
fn fix_leaves_a_chain_of_pass_arms_alone_on_py39() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );

    assert_eq!(stdout(&output), "All checks passed!\n");
    assert_eq!(exit_code(&output), Some(0));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN);
}

// Dict dispatch (a target below 3.10)

#[test]
fn fix_alone_leaves_the_dispatch_chain_on_py39_and_reports_it() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--target-version", "py39"]);

    assert_eq!(read(tmp.path(), "a.py"), SECTION_6);
    assert_eq!(
        stdout(&output),
        format!("a.py:2:5: KNR001 {DISPATCH_MESSAGE}\nFound 1 error.\n{NO_FIXES}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn fix_with_unsafe_fixes_rewrites_the_section_6_example_to_a_dict_dispatch_on_py39() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );

    assert_eq!(read(tmp.path(), "a.py"), SECTION_6_DISPATCH);
    assert_eq!(
        stdout(&output),
        "Found 1 error (1 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
    assert_eq!(python_compiles(&tmp.path().join("a.py")), Ok(()));
}

#[test]
fn fix_with_unsafe_fixes_rewrites_to_a_dict_dispatch_on_py38_too() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py38",
        ],
    );

    assert_eq!(read(tmp.path(), "a.py"), SECTION_6_DISPATCH);
    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
}

#[test]
fn a_check_after_the_dispatch_fix_is_clean_and_a_second_fix_changes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);
    check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );
    let after_first = read(tmp.path(), "a.py");
    assert_eq!(after_first, SECTION_6_DISPATCH);

    let check = check_in(tmp.path(), &["a.py", "--target-version", "py39"]);
    let second = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );

    assert_eq!(stdout(&check), "All checks passed!\n");
    assert_eq!(exit_code(&check), Some(0));
    assert_eq!(stdout(&second), "All checks passed!\n");
    assert_eq!(exit_code(&second), Some(0));
    assert_eq!(read(tmp.path(), "a.py"), after_first);
}

#[test]
fn fix_with_unsafe_fixes_uses_a_none_default_when_the_chain_has_no_else() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CALLS_WITHOUT_ELSE);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );

    assert_eq!(read(tmp.path(), "a.py"), CALLS_WITHOUT_ELSE_DISPATCH);
    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
}

#[test]
fn fix_with_unsafe_fixes_returns_the_dispatch_of_a_chain_of_returns() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", RETURNED_CALLS);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );

    assert_eq!(read(tmp.path(), "a.py"), RETURNED_CALLS_DISPATCH);
    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(python_compiles(&tmp.path().join("a.py")), Ok(()));
}

#[test]
fn fix_with_unsafe_fixes_leaves_a_chain_that_returns_literals_alone_on_py39() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SIM116_CHAIN);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );

    assert_eq!(stdout(&output), "All checks passed!\n");
    assert_eq!(exit_code(&output), Some(0));
    assert_eq!(read(tmp.path(), "a.py"), SIM116_CHAIN);
}

#[test]
fn fix_with_unsafe_fixes_still_writes_a_match_on_py310() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py310",
        ],
    );

    assert_eq!(read(tmp.path(), "a.py"), SECTION_6_FIXED);
    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
}

// Writing

#[test]
fn fix_does_not_write_a_clean_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", "x = 1\n");
    set_mode(tmp.path(), "a.py", 0o444);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(
        stdout(&output),
        "All checks passed!\n",
        "stderr: {}",
        stderr(&output)
    );
    assert!(
        !stderr(&output).contains("error:"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn fix_does_not_write_a_file_whose_findings_have_no_fix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DUPLICATE_CHAIN);
    set_mode(tmp.path(), "a.py", 0o444);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert!(
        !stderr(&output).contains("error:"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn fix_of_a_read_only_file_that_needs_a_fix_fails_to_write_and_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    set_mode(tmp.path(), "a.py", 0o444);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert!(
        stderr(&output).starts_with("error: Failed to write a.py"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(2));
    assert!(
        !stdout(&output).contains("All checks passed!"),
        "stdout: {}",
        stdout(&output)
    );
    assert_eq!(read(tmp.path(), "a.py"), CHAIN);
}

#[test]
fn a_failed_write_prints_the_findings_of_the_file_on_disk_and_counts_nothing_fixed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    set_mode(tmp.path(), "a.py", 0o444);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(
        stdout(&output),
        "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
         Found 1 error.\n\
         [*] 1 fixable with the `--fix` option.\n",
        "stderr: {}",
        stderr(&output)
    );
    assert!(
        !stdout(&output).contains("fixed"),
        "stdout: {}",
        stdout(&output)
    );
    let err = stderr(&output);
    let line = err
        .lines()
        .find(|line| line.contains("Failed to write"))
        .unwrap_or_else(|| panic!("no stderr line reports the write: {err}"));
    assert!(line.starts_with("error: Failed to write a.py: "), "{line}");
    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN);
}

#[test]
fn a_failed_write_in_one_file_still_fixes_and_counts_the_others() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    set_mode(tmp.path(), "a.py", 0o444);
    write(tmp.path(), "b.py", CHAIN);

    let output = check_in(tmp.path(), &[".", "--fix"]);

    assert_eq!(
        stdout(&output),
        "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
         Found 2 errors (1 fixed, 1 remaining).\n\
         [*] 1 fixable with the `--fix` option.\n",
        "stderr: {}",
        stderr(&output)
    );
    assert!(
        stderr(&output).starts_with("error: Failed to write a.py: "),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN);
    assert_eq!(read(tmp.path(), "b.py"), CHAIN_FIXED);
}

#[test]
fn fix_keeps_the_permission_mode_of_the_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    set_mode(tmp.path(), "a.py", 0o755);
    write(tmp.path(), "b.py", CHAIN);
    set_mode(tmp.path(), "b.py", 0o640);

    let output = check_in(tmp.path(), &[".", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN_FIXED);
    assert_eq!(read(tmp.path(), "b.py"), CHAIN_FIXED);
    let mode = |name: &str| {
        fs::metadata(tmp.path().join(name))
            .expect("the metadata is read")
            .permissions()
            .mode()
            & 0o7777
    };
    assert_eq!(mode("a.py"), 0o755);
    assert_eq!(mode("b.py"), 0o640);
}

#[test]
fn fix_leaves_no_other_file_in_the_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    write(tmp.path(), "sub/b.py", CHAIN);
    write(tmp.path(), "sub/c.py", "x = 1\n");

    let output = check_in(tmp.path(), &[".", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(entries(tmp.path()), ["a.py", "sub"]);
    assert_eq!(entries(&tmp.path().join("sub")), ["b.py", "c.py"]);
}

#[test]
fn a_failed_write_leaves_no_other_file_in_the_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    set_mode(tmp.path(), "a.py", 0o444);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(entries(tmp.path()), ["a.py"]);
    assert_eq!(read(tmp.path(), "a.py"), CHAIN);
}

#[test]
fn a_failed_write_keeps_the_read_only_mode_and_the_inode() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    set_mode(tmp.path(), "a.py", 0o444);
    let before = inode(tmp.path(), "a.py");

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(inode(tmp.path(), "a.py"), before);
    let mode = fs::metadata(tmp.path().join("a.py"))
        .expect("the metadata is read")
        .permissions()
        .mode()
        & 0o7777;
    assert_eq!(mode, 0o444);
}

#[test]
fn fix_replaces_the_file_instead_of_rewriting_it_in_place() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    let before = inode(tmp.path(), "a.py");

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN_FIXED);
    assert_ne!(
        inode(tmp.path(), "a.py"),
        before,
        "the file was written in place"
    );
}

#[test]
fn a_handle_opened_before_the_fix_still_reads_the_old_text() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    let mut old = fs::File::open(tmp.path().join("a.py")).expect("the file is opened");

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN_FIXED);
    old.seek(SeekFrom::Start(0)).expect("the handle is rewound");
    let mut text = String::new();
    old.read_to_string(&mut text).expect("the handle is read");
    assert_eq!(text, CHAIN, "the old file was modified");
}

#[test]
fn fix_of_a_symlink_keeps_the_link_and_fixes_its_target() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "real/target.py", CHAIN);
    fs::create_dir(tmp.path().join("links")).expect("the directory is created");
    symlink("../real/target.py", tmp.path().join("links/link.py")).expect("the link is created");

    let output = check_in(tmp.path(), &["links/link.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    let meta = fs::symlink_metadata(tmp.path().join("links/link.py")).expect("the link exists");
    assert!(meta.file_type().is_symlink(), "the link was replaced");
    assert_eq!(
        fs::read_link(tmp.path().join("links/link.py")).expect("the link is read"),
        Path::new("../real/target.py")
    );
    assert_eq!(read(tmp.path(), "real/target.py"), CHAIN_FIXED);
    assert_eq!(entries(&tmp.path().join("links")), ["link.py"]);
    assert_eq!(entries(&tmp.path().join("real")), ["target.py"]);
}

#[test]
fn fix_of_a_symlink_replaces_the_target_file_not_the_link() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "target.py", CHAIN);
    symlink("target.py", tmp.path().join("link.py")).expect("the link is created");
    let before = inode(tmp.path(), "target.py");

    let output = check_in(tmp.path(), &["link.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(read(tmp.path(), "link.py"), CHAIN_FIXED);
    assert_ne!(
        inode(tmp.path(), "target.py"),
        before,
        "the target was written in place"
    );
    assert_eq!(entries(tmp.path()), ["link.py", "target.py"]);
}

// Line endings and indentation

#[test]
fn fix_of_a_crlf_file_keeps_crlf_everywhere() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &SECTION_6.replace('\n', "\r\n"));

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    let fixed = read(tmp.path(), "a.py");
    assert_eq!(fixed, SECTION_6_FIXED.replace('\n', "\r\n"));
    assert!(
        !fixed.replace("\r\n", "").contains('\n'),
        "a bare line feed in {fixed:?}"
    );
}

#[test]
fn fix_of_a_tab_indented_file_indents_with_tabs() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &INDENTED_CHAIN.replace("    ", "\t"));

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    let fixed = read(tmp.path(), "a.py");
    assert_eq!(fixed, INDENTED_CHAIN_FIXED.replace("    ", "\t"));
    assert!(!fixed.contains("  "), "spaces in {fixed:?}");
}

#[test]
fn fix_of_a_tab_indented_chain_with_space_indented_bodies_inserts_the_unit_after_the_tab() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", TAB_THEN_SPACES);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(
        stdout(&output),
        "Found 2 errors (2 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
    assert_eq!(read(tmp.path(), "a.py"), TAB_THEN_SPACES_FIXED);
}

#[test]
fn fix_of_a_tab_indented_chain_with_space_indented_bodies_gives_a_file_python_compiles() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", TAB_THEN_SPACES);
    python_compiles(&tmp.path().join("a.py")).expect("the original compiles");

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    if let Err(err) = python_compiles(&tmp.path().join("a.py")) {
        panic!(
            "the fixed file does not compile: {err}\n{}",
            read(tmp.path(), "a.py")
        );
    }
}

// Syntax errors

#[test]
fn fix_does_not_change_a_file_with_a_syntax_error() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let source = format!("{CHAIN}x = = 1\n");
    write(tmp.path(), "a.py", &source);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    let out = stdout(&output);
    assert!(out.contains("SyntaxError:"), "stdout: {out}");
    assert!(!out.contains("fixed"), "stdout: {out}");
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), source);
}

// --unsafe-fixes

#[test]
fn fix_with_unsafe_fixes_behaves_as_fix_for_knr001() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", FIXABLE_THEN_DUPLICATE);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);

    assert_eq!(
        stdout(&output),
        "a.py:9:1: KNR001 Convert `if`/`elif` chain on `other` to `match`; \
         `1` is compared more than once\n\
         Found 2 errors (1 fixed, 1 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(
        read(tmp.path(), "a.py"),
        format!("{CHAIN_FIXED}\n{DUPLICATE_CHAIN}")
    );
}

#[test]
fn unsafe_fixes_alone_does_not_write_anything() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--unsafe-fixes"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN);
}

// --diff

#[test]
fn diff_prints_a_unified_diff_and_writes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    let out = stdout(&output);
    assert!(out.starts_with("--- a.py\n+++ a.py\n@@"), "stdout: {out:?}");
    assert!(out.contains("@@ -1,6 +1,7 @@\n"), "stdout: {out:?}");
    // Every old line is removed and every new line added: the two share no line.
    let removed: Vec<&str> = out
        .lines()
        .skip(2)
        .filter_map(|line| line.strip_prefix('-'))
        .collect();
    let added: Vec<&str> = out
        .lines()
        .skip(2)
        .filter_map(|line| line.strip_prefix('+'))
        .collect();
    assert_eq!(removed, CHAIN.lines().collect::<Vec<_>>(), "stdout: {out}");
    assert_eq!(
        added,
        CHAIN_FIXED.lines().collect::<Vec<_>>(),
        "stdout: {out}"
    );
    assert!(out.contains("-if status == 200:\n"), "stdout: {out}");
    assert!(out.contains("+match status:\n"), "stdout: {out}");
    // The diff is followed by one empty line.
    assert!(out.ends_with("\n\n"), "stdout: {out:?}");
    assert!(!out.ends_with("\n\n\n"), "stdout: {out:?}");
    assert_eq!(stderr(&output), "Would fix 1 error.\n");
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN);
}

#[test]
fn diff_on_py39_prints_no_dispatch_and_names_the_hidden_fix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);

    let output = check_in(tmp.path(), &["a.py", "--diff", "--target-version", "py39"]);

    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "No errors would be fixed (1 fix available with `--unsafe-fixes`).\n"
    );
    assert_eq!(exit_code(&output), Some(0));
    assert_eq!(read(tmp.path(), "a.py"), SECTION_6);
}

#[test]
fn diff_with_unsafe_fixes_on_py39_prints_the_dispatch_and_writes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SECTION_6);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--diff",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );

    let out = stdout(&output);
    assert!(out.starts_with("--- a.py\n+++ a.py\n@@"), "stdout: {out:?}");
    let removed: Vec<&str> = out
        .lines()
        .skip(2)
        .filter_map(|line| line.strip_prefix('-'))
        .collect();
    let added: Vec<&str> = out
        .lines()
        .skip(2)
        .filter_map(|line| line.strip_prefix('+'))
        .collect();
    assert_eq!(
        removed,
        SECTION_6.lines().skip(1).collect::<Vec<_>>(),
        "stdout: {out}"
    );
    assert_eq!(
        added,
        SECTION_6_DISPATCH.lines().skip(1).collect::<Vec<_>>(),
        "stdout: {out}"
    );
    assert!(!out.contains("match"), "stdout: {out}");
    assert!(
        out.contains("+        200: lambda: handle_ok(),\n"),
        "stdout: {out}"
    );
    assert_eq!(stderr(&output), "Would fix 1 error.\n");
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), SECTION_6);
}

#[test]
fn diff_prints_no_findings() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", FIXABLE_THEN_DUPLICATE);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    let out = stdout(&output);
    assert!(!out.contains("KNR001"), "stdout: {out}");
    assert!(!out.contains("Found"), "stdout: {out}");
    assert_eq!(stderr(&output), "Would fix 1 error.\n");
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn diff_of_a_file_with_only_a_display_only_chain_prints_nothing_and_exits_0() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DUPLICATE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn diff_of_a_file_without_a_chain_prints_nothing_and_exits_0() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", "x = 1\n");

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn diff_with_fix_still_writes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--diff", "--fix"]);

    assert!(
        stdout(&output).starts_with("--- a.py\n+++ a.py\n@@"),
        "stdout: {}",
        stdout(&output)
    );
    assert_eq!(stderr(&output), "Would fix 1 error.\n");
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), CHAIN);
}

#[test]
fn diff_of_two_files_prints_one_diff_each_in_path_order() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    write(tmp.path(), "b.py", CHAIN);
    let only_a = check_in(tmp.path(), &["a.py", "--diff"]);
    let only_b = check_in(tmp.path(), &["b.py", "--diff"]);

    // Named in reverse order, printed in path order.
    let both = check_in(tmp.path(), &["b.py", "a.py", "--diff"]);

    assert_eq!(
        stdout(&both),
        format!("{}{}", stdout(&only_a), stdout(&only_b)),
        "stderr: {}",
        stderr(&both)
    );
    assert!(
        stdout(&both).starts_with("--- a.py\n+++ a.py\n@@"),
        "stdout: {}",
        stdout(&both)
    );
    assert!(
        stdout(&both).contains("\n--- b.py\n+++ b.py\n@@"),
        "stdout: {}",
        stdout(&both)
    );
    assert_eq!(stderr(&both), "Would fix 2 errors.\n");
    assert_eq!(exit_code(&both), Some(1));
}

#[test]
fn diff_ignores_the_output_format() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--diff", "--output-format", "json"]);

    assert!(
        stdout(&output).starts_with("--- a.py\n+++ a.py\n@@"),
        "stdout: {}",
        stdout(&output)
    );
    assert_eq!(stderr(&output), "Would fix 1 error.\n");
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn diff_of_a_crlf_file_keeps_the_carriage_returns_in_the_added_lines() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &CHAIN.replace('\n', "\r\n"));

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    let out = stdout(&output);
    assert!(out.contains("+match status:\r\n"), "stdout: {out:?}");
    assert!(out.contains("+    case 200:\r\n"), "stdout: {out:?}");
    assert_eq!(exit_code(&output), Some(1));
}

// --fix with json

#[test]
fn fix_with_json_prints_the_remaining_findings_only() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", FIXABLE_THEN_DUPLICATE);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["code"], "KNR001");
    assert_eq!(items[0]["filename"], "a.py");
    assert_eq!(items[0]["location"]["row"], 9);
    assert_eq!(items[0]["fix"]["applicability"], "display-only");
    assert_eq!(
        read(tmp.path(), "a.py"),
        format!("{CHAIN_FIXED}\n{DUPLICATE_CHAIN}")
    );
}

#[test]
fn fix_with_json_prints_an_empty_array_when_everything_was_fixed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(json_array(&output), Vec::<Value>::new());
    assert_eq!(read(tmp.path(), "a.py"), CHAIN_FIXED);
}
