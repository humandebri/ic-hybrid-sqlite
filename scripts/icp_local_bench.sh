#!/usr/bin/env bash
set -euo pipefail

# Where: scripts/icp_local_bench.sh
# What: Repeatable local ICP benchmark harness for the hybrid SQLite runtime canister.
# Why: Measure canister-call wall-clock costs separately from the pure Rust engine benchmark.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

RUNS="${RUNS:-10}"
DOC_COUNT="${DOC_COUNT:-100}"
OUTPUT_DIR="${OUTPUT_DIR:-smoke-output}"
OUTPUT_FILE="${OUTPUT_DIR}/icp_local_bench.txt"

require_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "missing required command: $1" >&2
    exit 1
  fi
}

require_cmd icp
require_cmd cargo
require_cmd perl

mkdir -p "$OUTPUT_DIR"

if ! icp network status >/dev/null 2>&1; then
  icp network start -d
fi

icp build >/dev/null
icp deploy -e local -y >/dev/null

measure_ms() {
  local command="$1"
  local started
  local finished
  started="$(perl -MTime::HiRes=time -e 'printf "%.6f\n", time')"
  eval "$command" >/dev/null
  finished="$(perl -MTime::HiRes=time -e 'printf "%.6f\n", time')"
  perl -e 'printf "%.3f\n", (($ARGV[1] - $ARGV[0]) * 1000)' "$started" "$finished"
}

summarize_series() {
  local label="$1"
  shift
  perl -e '
    my ($label, @values) = @ARGV;
    my $sum = 0;
    my $min = $values[0];
    my $max = $values[0];
    for my $v (@values) {
      $sum += $v;
      $min = $v if $v < $min;
      $max = $v if $v > $max;
    }
    my $avg = $sum / scalar(@values);
    printf "%s avg=%.3fms min=%.3fms max=%.3fms runs=%d\n", $label, $avg, $min, $max, scalar(@values);
  ' "$label" "$@"
}

reset_canister() {
  icp canister call -e local hybrid-sqlite reset '(0 : nat32)'
}

insert_sections() {
  icp canister call -e local hybrid-sqlite insert_section '(record {
    section_id = "routing";
    title = "Routing";
    summary = "Routing middleware auth section.";
    version = opt "15";
    embedding = vec { 1.0 : float32; 0.0 : float32; 0.0 : float32; 0.0 : float32 }
  })' >/dev/null
  icp canister call -e local hybrid-sqlite insert_section '(record {
    section_id = "storage";
    title = "Storage";
    summary = "Storage cache and persistence section.";
    version = opt "15";
    embedding = vec { 0.0 : float32; 1.0 : float32; 0.0 : float32; 0.0 : float32 }
  })' >/dev/null
}

insert_sections_batch() {
  icp canister call -e local hybrid-sqlite insert_sections '(vec {
    record {
      section_id = "routing";
      title = "Routing";
      summary = "Routing middleware auth section.";
      version = opt "15";
      embedding = vec { 1.0 : float32; 0.0 : float32; 0.0 : float32; 0.0 : float32 }
    };
    record {
      section_id = "storage";
      title = "Storage";
      summary = "Storage cache and persistence section.";
      version = opt "15";
      embedding = vec { 0.0 : float32; 1.0 : float32; 0.0 : float32; 0.0 : float32 }
    }
  })' >/dev/null
}

seed_documents() {
  local count="$1"
  local index
  for ((index = 0; index < count; index++)); do
    local section
    local tags
    local embedding
    if (( index % 2 == 0 )); then
      section="routing"
      tags='vec { "auth"; "routing" }'
      embedding='vec { 1.0 : float32; 0.0 : float32; 0.0 : float32; 0.0 : float32 }'
    else
      section="storage"
      tags='vec { "cache"; "storage" }'
      embedding='vec { 0.0 : float32; 1.0 : float32; 0.0 : float32; 0.0 : float32 }'
    fi

    icp canister call -e local hybrid-sqlite insert_document "(record {
      title = \"doc-${index}-${section}\";
      snippet = \"snippet ${index} ${section}\";
      citation = \"https://example.com/${section}/${index}\";
      content = \"content ${index} ${section} auth cache\";
      version = opt \"15\";
      section = opt \"${section}\";
      tags = ${tags};
      embedding = ${embedding}
    })" >/dev/null
  done
}

seed_documents_batch() {
  local count="$1"
  local payload="(vec {"
  local index
  for ((index = 0; index < count; index++)); do
    local section
    local tags
    local embedding
    if (( index % 2 == 0 )); then
      section="routing"
      tags='vec { "auth"; "routing" }'
      embedding='vec { 1.0 : float32; 0.0 : float32; 0.0 : float32; 0.0 : float32 }'
    else
      section="storage"
      tags='vec { "cache"; "storage" }'
      embedding='vec { 0.0 : float32; 1.0 : float32; 0.0 : float32; 0.0 : float32 }'
    fi

    payload+=$'\n    record {'
    payload+=$'\n      title = "doc-'"${index}"'-'"${section}"'";'
    payload+=$'\n      snippet = "snippet '"${index}"' '"${section}"'";'
    payload+=$'\n      citation = "https://example.com/'"${section}"'/'"${index}"'";'
    payload+=$'\n      content = "content '"${index}"' '"${section}"' auth cache";'
    payload+=$'\n      version = opt "15";'
    payload+=$'\n      section = opt "'"${section}"'";'
    payload+=$'\n      tags = '"${tags}"';'
    payload+=$'\n      embedding = '"${embedding}"''
    payload+=$'\n    };'
  done
  payload+=$'\n  })'
  icp canister call -e local hybrid-sqlite insert_documents "$payload" >/dev/null
}

search_query() {
  icp canister call -e local hybrid-sqlite search \
    '(vec { 1.0 : float32; 0.0 : float32; 0.0 : float32; 0.0 : float32 })' \
    --query -o candid
}

hybrid_keyword_query() {
  icp canister call -e local hybrid-sqlite hybrid_query '(record {
    query_text = "auth routing";
    query_embedding = vec { 1.0 : float32; 0.0 : float32; 0.0 : float32; 0.0 : float32 };
    version = opt "15";
    top_k = 10 : nat32;
    candidate_limit = opt (32 : nat32);
    keyword_weight = null;
    vector_weight = null;
    filters = null
  })' --query -o candid
}

hybrid_tag_query() {
  icp canister call -e local hybrid-sqlite hybrid_query '(record {
    query_text = "auth";
    query_embedding = vec { 1.0 : float32; 0.0 : float32; 0.0 : float32; 0.0 : float32 };
    version = opt "15";
    top_k = 10 : nat32;
    candidate_limit = opt (32 : nat32);
    keyword_weight = null;
    vector_weight = null;
    filters = opt record {
      section = opt "routing";
      tags = vec { "auth"; "routing" }
    }
  })' --query -o candid
}

seed_single_ms="$(measure_ms "reset_canister; insert_sections; seed_documents ${DOC_COUNT}")"
seed_batch_ms="$(measure_ms "reset_canister; insert_sections_batch; seed_documents_batch ${DOC_COUNT}")"

search_samples=()
hybrid_samples=()
tag_samples=()
single_seed_samples=()
batch_seed_samples=()

for ((run = 0; run < RUNS; run++)); do
  reset_canister >/dev/null
  insert_sections_batch
  seed_documents_batch "${DOC_COUNT}"
  search_samples+=("$(measure_ms "search_query")")
  hybrid_samples+=("$(measure_ms "hybrid_keyword_query")")
  tag_samples+=("$(measure_ms "hybrid_tag_query")")
  single_seed_samples+=("$(measure_ms "reset_canister; insert_sections; seed_documents ${DOC_COUNT}")")
  batch_seed_samples+=("$(measure_ms "reset_canister; insert_sections_batch; seed_documents_batch ${DOC_COUNT}")")
done

{
  echo "icp-local-bench doc_count=${DOC_COUNT} runs=${RUNS}"
  echo "single_insert_seed avg=${seed_single_ms}ms runs=1"
  echo "batch_insert_seed avg=${seed_batch_ms}ms runs=1"
  summarize_series "search_query" "${search_samples[@]}"
  summarize_series "hybrid_keyword_query" "${hybrid_samples[@]}"
  summarize_series "hybrid_tag_query" "${tag_samples[@]}"
  summarize_series "single_insert_seed" "${single_seed_samples[@]}"
  summarize_series "batch_insert_seed" "${batch_seed_samples[@]}"
} | tee "$OUTPUT_FILE"
