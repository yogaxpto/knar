//! The settings a lint run reads.

use knar_python::ast::PythonVersion;

/// The Python version assumed when neither the command line nor the project names one.
pub const DEFAULT_TARGET_VERSION: PythonVersion = PythonVersion::PY310;

/// What a lint run is configured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinterSettings {
    /// The oldest Python version the code must run on; rules that need a newer one do not run.
    pub target_version: PythonVersion,
}

impl Default for LinterSettings {
    fn default() -> Self {
        Self {
            target_version: DEFAULT_TARGET_VERSION,
        }
    }
}
