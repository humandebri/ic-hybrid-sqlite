# ic-hybrid

`ic_hybrid_engine` を主入口にした、SQLite ベースの hybrid retrieval workspace です。  
責務は「検索アルゴリズム」と「ローカル永続化」に限定します。`ic_hybrid_runtime` は IC canister / adapter 層であり、core ではありません。

## このライブラリがやること

- SQLite FTS5 による keyword retrieval
- `sqlite-vec` による vector retrieval
- keyword candidate と vector candidate の単純 fusion
- document insert / batch insert
- schema migration と state consistency check

## このライブラリがやらないこと

- HTTP
- embedding 生成
- chunking
- queue / worker
- auth / ACL
- observability server
- LLM / reranker 連携
- network 越し storage abstraction
- 複雑な query language

## Crates

- `ic-hybrid-engine`
  - 検索 API と永続化のコア
- `ic-hybrid-types`
  - engine / runtime 間の共有型
- `ic-hybrid-runtime`
  - canister entrypoint、runtime SQLite 準備、payload shaping を担う adapter

host-side の主依存は `ic_hybrid_engine` を使ってください。`ic_hybrid_runtime` は canister 用 adapter です。

## Engine First

```rust
use ic_hybrid_engine::{HybridEngine, HybridQueryRequest, IndexedDocument};

let mut engine = HybridEngine::open_in_memory()?;
engine.migrate()?;
engine.configure_vector_dimension(2)?;
engine.insert_documents(&[IndexedDocument {
    title: "middleware auth".to_string(),
    snippet: "keyword and vector match".to_string(),
    citation: "https://example.com/routing".to_string(),
    content: "keyword and vector match".to_string(),
    version: Some("15".to_string()),
    section: Some("routing".to_string()),
    tags: vec!["auth".to_string()],
    embedding: vec![0.9, 0.1],
}])?;

let results = engine.hybrid_query(&HybridQueryRequest {
    query_text: "middleware".to_string(),
    query_embedding: vec![0.9, 0.1],
    version: Some("15".to_string()),
    top_k: 5,
    keyword_candidate_limit: None,
    vector_candidate_limit: None,
    keyword_weight: None,
    vector_weight: None,
    scoring_policy: None,
    filters: None,
})?;

assert_eq!(results[0].document.title, "middleware auth");
let report = engine.consistency_report()?;
assert!(report.is_consistent);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Runtime Adapter

`ic_hybrid_runtime` は canister entrypoint と Rust 側回帰テスト向けの adapter です。

```rust
use ic_hybrid_runtime::{HybridQueryRequest, HybridRuntime, IndexedDocument};

# let dir = tempfile::tempdir()?;
let runtime = HybridRuntime::new(dir.path().join("runtime.sqlite3"));
runtime.run_migrations()?;
runtime.reset(2)?;
runtime.insert_document(IndexedDocument {
    title: "middleware auth".to_string(),
    snippet: "keyword and vector match".to_string(),
    citation: "https://example.com/routing".to_string(),
    content: "keyword and vector match".to_string(),
    version: Some("15".to_string()),
    section: Some("routing".to_string()),
    tags: vec!["auth".to_string()],
    embedding: vec![0.9, 0.1],
})?;

let results = runtime.hybrid_query(HybridQueryRequest {
    query_text: "middleware".to_string(),
    query_embedding: vec![0.9, 0.1],
    version: Some("15".to_string()),
    top_k: 5,
    keyword_candidate_limit: None,
    vector_candidate_limit: None,
    keyword_weight: None,
    vector_weight: None,
    scoring_policy: None,
    filters: None,
})?;

assert_eq!(results[0].document.title, "middleware auth");
# Ok::<(), Box<dyn std::error::Error>>(())
```

`HybridRuntime::search` は Rust API として `Vec<VectorSearchResult>` を返します。canister `search` entrypoint だけが `(score, String)` に整形します。

## Query Semantics

- `tags` filter は AND semantics です。指定した tag をすべて持つ document だけを返します。
- `top_k = 0` は常に空結果です。
- `candidate_limit = 0` はその candidate source を無効化します。
- empty query + filter only の `hybrid_query` は fallback candidate を使って filter 一致 document を返します。
- insert 時の embedding 次元不一致は error で、query 時の次元不一致は vector candidate source が空になります。
- `search` で次元不一致が起きた場合は空結果です。
- `hybrid_query` では vector candidate が空でも、keyword candidate / fallback candidate があれば結果を返します。

## Ranking

- 既定の `ScoringPolicy::DefaultFusion` は現行互換です。
  - keyword: reciprocal-rank
  - vector: `1.0 - distance`
  - final: normalized weighted sum
- `ScoringPolicy::WeightedSumFusion` は明示的に weighted sum を選びたい場合に使います。
- `ScoringPolicy::RrfFusion` は keyword / vector の rank を reciprocal-rank fusion でまとめます。
- 学習 reranker は含みません。

## Insert / Migration

- 大量投入では `insert_document` より `insert_documents` を推奨します。
- `insert_documents` は batch 全体を 1 transaction で処理します。
- batch は部分成功しません。失敗時は document index を含む error を返します。
- `HybridEngine::configure_vector_dimension` は空 database に対する初期化 API です。
- migration 後は consistency check が走ります。
- `HybridEngine::consistency_report()` で state を観測し、`validate_consistency()` で error 化できます。

## 規模感

固定ケースの perf harness は `1k / 10k / 50k docs`、`dim 384 / 768`、`top_k 10 / 50`、`candidate_limit 32 / 128` を目安にしています。  
本格ベンチ基盤は入れていません。まずは「どこまで現実的に使えるか」を可視化する方針です。

## テスト

```bash
cargo test
```

```bash
cargo test -p ic-hybrid-engine
```

```bash
cargo test -p ic-hybrid-runtime
```

## ICP ローカル smoke

必要なツール:

- `icp`
- `wasi2ic`
- `ic-wasm`
- Rust target `wasm32-wasip1`

基本手順:

```bash
cargo test
icp build
scripts/icp_local_smoke.sh
```

簡易 benchmark:

```bash
RUNS=10 DOC_COUNT=100 scripts/icp_local_bench.sh
```

これは engine 単体 benchmark ではなく、`icp canister call`、ローカル replica、Candid encode/decode を含めた wall-clock の目安です。出力は `smoke-output/` に書かれ、commit 対象にはしません。
