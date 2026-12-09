# knar dev container: Rust (stable, edition 2024) + uv-managed Python toolchain.
FROM mcr.microsoft.com/devcontainers/rust:1-bookworm

# uv / uvx as static binaries (manages Python versions and Python-side tools).
COPY --from=ghcr.io/astral-sh/uv:latest /uv /uvx /usr/local/bin/

USER vscode
ENV PATH="/home/vscode/.local/bin:/home/vscode/.local/python/bin:${PATH}" \
    UV_LINK_MODE=copy \
    UV_PYTHON_PREFERENCE=only-managed \
    UV_PYTHON=3.13 \
    UV_SYSTEM_PYTHON=1 \
    UV_BREAK_SYSTEM_PACKAGES=1

# The container is the isolation: no venvs. Interpreters for differential tests
# (match needs 3.10+), 3.13 is the default `python`. Test deps go straight into
# each interpreter; scripts from `uv pip install` land in ~/.local/python/bin
# (on PATH). maturin builds the wheel, pre-commit runs the hooks, ruff is
# the companion linter.
RUN uv python install 3.10 3.11 3.12 3.14 \
 && uv python install --default 3.13 \
 && ln -s "$(python3.13 -c 'import sys; print(sys.prefix)')" /home/vscode/.local/python \
 && for v in 3.10 3.11 3.12 3.13 3.14; do \
      uv pip install --python "$v" pytest hypothesis; \
    done \
 && uv tool install "maturin[patchelf]>=1.16,<2" \
 && uv tool install pre-commit \
 && uv tool install ruff

# Rust components and cargo helpers (prebuilt binaries via cargo-binstall).
# Bake in the toolchain named by rust-toolchain.toml so rustup never downloads at start.
RUN rustup toolchain install stable --profile minimal -c rustfmt,clippy,rust-src \
 && rustup default stable \
 && curl -L --proto '=https' --tlsv1.2 -sSf \
      https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh | bash \
 && cargo binstall --no-confirm cargo-insta cargo-nextest \
 && rm -rf /usr/local/cargo/registry
