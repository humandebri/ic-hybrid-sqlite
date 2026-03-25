#!/usr/bin/env bash
set -euo pipefail

# Where: scripts/icp_local_smoke.sh
# What: Reproducible local ICP smoke test for the hybrid SQLite runtime canister.
# Why: Keep local deploy-and-call verification scriptable without committing generated state.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

require_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "missing required command: $1" >&2
    exit 1
  fi
}

require_cmd icp
require_cmd wasi2ic
require_cmd ic-wasm
require_cmd cargo

if ! rustup target list --installed | grep -q '^wasm32-wasip1$'; then
  echo "missing required rust target: wasm32-wasip1" >&2
  exit 1
fi

if ! icp network status >/dev/null 2>&1; then
  icp network start -d
fi

icp build
icp deploy -e local -y

icp canister call -e local hybrid-sqlite reset '(0 : nat32)' >/dev/null

icp canister call -e local hybrid-sqlite insert_document '(record {
  title = "Routing Auth";
  snippet = "Middleware auth guide for secured routes.";
  citation = "https://example.com/routing-auth";
  content = "Use middleware auth checks for routing and protected content.";
  version = opt "15";
  section = opt "routing";
  tags = vec { "auth"; "routing" };
  embedding = vec { 1.0 : float32; 0.0 : float32 }
})' >/dev/null

icp canister call -e local hybrid-sqlite insert_section '(record {
  section_id = "routing";
  title = "Routing";
  summary = "Routing middleware auth section.";
  version = opt "15";
  embedding = vec { 1.0 : float32; 0.0 : float32 }
})' >/dev/null

SEARCH_OUTPUT="$(
  icp canister call -e local hybrid-sqlite search \
    '(vec { 1.0 : float32; 0.0 : float32 })' \
    --query \
    -o candid
)"
echo "$SEARCH_OUTPUT"
if ! grep -q '"title":"Routing Auth"' <<<"$SEARCH_OUTPUT"; then
  if ! grep -q 'Routing Auth' <<<"$SEARCH_OUTPUT"; then
    echo "search output did not contain expected title" >&2
    exit 1
  fi
fi
if ! grep -q '"section":"routing"' <<<"$SEARCH_OUTPUT"; then
  if ! grep -q 'routing' <<<"$SEARCH_OUTPUT"; then
    echo "search output did not contain expected section" >&2
    exit 1
  fi
fi

HYBRID_OUTPUT="$(
  icp canister call -e local hybrid-sqlite hybrid_query '(record {
    query_text = "routing auth";
    query_embedding = vec { 1.0 : float32; 0.0 : float32 };
    version = opt "15";
    top_k = 3 : nat32;
    candidate_limit = opt (8 : nat32);
    keyword_weight = null;
    vector_weight = null;
    filters = null
  })' --query -o candid
)"
echo "$HYBRID_OUTPUT"
if ! grep -q 'title = "Routing Auth"' <<<"$HYBRID_OUTPUT"; then
  echo "hybrid_query output did not contain expected title" >&2
  exit 1
fi
if ! grep -q 'section = opt "routing"' <<<"$HYBRID_OUTPUT"; then
  echo "hybrid_query output did not contain expected section" >&2
  exit 1
fi

echo "local smoke passed"
