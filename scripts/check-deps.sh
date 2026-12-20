#!/usr/bin/env bash
# Fails if micromanage-core depends on a UI crate or on an HTTP/TLS/async-network crate.
# Core must stay testable on its own and must never reach the network.
set -euo pipefail
cd "$(dirname "$0")/.."
forbidden='^(gpui|gpui-component|gpui_platform|egui|eframe|winit|reqwest|hyper|ureq|curl|isahc|h2|rustls|native-tls|openssl|tokio|async-std|smol) '
tree=$(cargo tree -p micromanage-core -e normal --prefix none)
if bad=$(printf '%s\n' "$tree" | grep -E "$forbidden" | sort -u) && [ -n "$bad" ]; then
  echo "micromanage-core must not depend on these crates:" >&2
  echo "$bad" >&2
  exit 1
fi
echo "micromanage-core: no UI or network dependencies"
