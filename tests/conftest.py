"""Shared pytest configuration for the knar test harness.

The hypothesis profile `knar` (derandomized, no example database, no deadline, 200 examples) is
registered and loaded here; `HYPOTHESIS_PROFILE` selects another registered profile.

pytest's default prepend import mode puts `tests/` on `sys.path` because this file lives there, so
`knar_cli` is importable from every test module.
"""

import os

from hypothesis import settings

settings.register_profile(
    "knar",
    derandomize=True,
    database=None,
    deadline=None,
    max_examples=200,
    print_blob=False,
)
settings.load_profile(os.environ.get("HYPOTHESIS_PROFILE", "knar"))
