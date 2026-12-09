#!/usr/bin/env bash
# Runs once after the container is created. Every step is conditional so it
# works on an empty repo and keeps working as the project grows.
set -euo pipefail

# Named volumes are created root-owned; hand them to the dev user.
sudo chown -R vscode:vscode \
  /workspaces/knar/target \
  /usr/local/cargo/registry \
  /usr/local/cargo/git \
  /home/vscode/.cache/uv

if [[ -f Cargo.toml ]]; then
  cargo fetch
fi

if [[ -f .pre-commit-config.yaml ]] && git rev-parse --git-dir >/dev/null 2>&1; then
  pre-commit install
fi

echo
echo "knar dev container ready:"
echo "  $(rustc --version)"
echo "  $(cargo insta --version 2>/dev/null || echo 'cargo-insta missing')"
echo "  $(uv --version), default $(python --version)"
echo "  $(maturin --version)"
