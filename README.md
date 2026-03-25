# ic-hybrid-sqlite

Internet Computer 向けの hybrid SQLite retrieval workspace です。

この repo は 3 つの crate に分かれています。

- `ic-hybrid-types`
  - retrieval の shared wire types
  - `serde` / `candid` を前提にした request/result/document 型
- `ic-hybrid-engine`
  - SQLite の検索 engine
  - document insert、vector search、hybrid query、schema migration
- `ic-hybrid-sqlite`
  - IC runtime / canister-facing crate
  - lifecycle、runtime SQLite 準備、section index、payload shaping

## 役割分担

- `ic-hybrid-types` は retrieval 型の唯一の定義元です。
- `ic-hybrid-engine` は ranking と SQLite storage の責務だけを持ちます。
- `ic-hybrid-sqlite` は canister 配線と runtime 依存を持ちます。

`ic-hybrid-engine` は host-side でも使えますが、この repo 自体はもう standalone host library を主眼にはしていません。IC 向け構成を前提にしています。

## 公開 API

- `ic_hybrid_types`
  - `HybridQueryFilters`
  - `HybridQueryRequest`
  - `HybridSearchResult`
  - `IndexedDocument`
  - `VectorSearchResult`
  - `SectionIndexRecord`
- `ic_hybrid_engine`
  - `HybridSqlite`
  - `HybridSqliteError`
  - `Result<T>`
  - `open` / `open_in_memory` / `migrate` / `clear_documents`
  - `insert_document` / `insert_documents`
  - `search` / `hybrid_query`
- `ic_hybrid_sqlite`
  - `HybridCanisterRuntime`
  - canister entrypoints: `reset` / `insert_document` / `insert_documents` / `insert_section` / `insert_sections` / `search` / `hybrid_query`

## Breaking Change

以前の root crate `ic-hybrid-sqlite` が持っていた host-side engine API は、次へ分離されました。

- 旧 `ic-hybrid-sqlite::HybridSqlite`
  - 新 `ic_hybrid_engine::HybridSqlite`
- 旧 retrieval 型
  - 新 `ic_hybrid_types::*`

現在の `ic-hybrid-sqlite` crate は runtime 専用です。host-side engine API は再公開しません。

## 使い分け

engine を直接使いたい場合:

```rust
use ic_hybrid_engine::{HybridQueryRequest, HybridSqlite, IndexedDocument};

let mut engine = HybridSqlite::open_in_memory()?;
engine.migrate()?;
engine.insert_document(&IndexedDocument {
    title: "middleware auth".to_string(),
    snippet: "keyword and vector match".to_string(),
    citation: "https://example.com/routing".to_string(),
    content: "keyword and vector match".to_string(),
    version: Some("15".to_string()),
    section: Some("routing".to_string()),
    tags: vec!["auth".to_string()],
    embedding: vec![0.9, 0.1],
})?;

let results = engine.hybrid_query(&HybridQueryRequest {
    query_text: "middleware".to_string(),
    query_embedding: vec![0.9, 0.1],
    version: Some("15".to_string()),
    top_k: 5,
    candidate_limit: None,
    keyword_weight: None,
    vector_weight: None,
    filters: None,
})?;

assert_eq!(results[0].title, "middleware auth");
# Ok::<(), Box<dyn std::error::Error>>(())
```

runtime を host-side smoke test したい場合:

```rust
use ic_hybrid_sqlite::{HybridCanisterRuntime, HybridQueryRequest, IndexedDocument};

# let dir = tempfile::tempdir()?;
let runtime = HybridCanisterRuntime::new(dir.path().join("runtime.sqlite3"));
runtime.run_migrations()?;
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
    candidate_limit: None,
    keyword_weight: None,
    vector_weight: None,
    filters: None,
})?;

assert_eq!(results[0].title, "middleware auth");
# Ok::<(), Box<dyn std::error::Error>>(())
```

## テスト

workspace 全体:

```bash
cargo test
```

engine のみ:

```bash
cargo test -p ic-hybrid-engine
```

runtime のみ:

```bash
cargo test -p ic-hybrid-sqlite
```

大量投入では単件 `insert_document` / `insert_section` より、batch API の `insert_documents` / `insert_sections` を推奨します。batch API は IC の message size 制約に合わせて、Candid 引数全体に対して約 1.9MB の上限を掛けています。

## ICP ローカル smoke

この repo では、`icp` ローカル環境で runtime canister を build / deploy / call する smoke 手順を commit します。  
一方で、生成物やローカル state は commit しません。

必要なツール:

- `icp`
- `wasi2ic`
- `ic-wasm`
- Rust target `wasm32-wasip1`

ローカル smoke の基本手順:

```bash
cargo test
icp build
scripts/icp_local_smoke.sh
```

ローカル canister 往復込みの簡易 benchmark:

```bash
RUNS=10 DOC_COUNT=100 scripts/icp_local_bench.sh
```

これは engine 単体の benchmark ではなく、`icp canister call`、ローカル replica、Candid encode/decode を含めた wall-clock の目安です。出力は `smoke-output/` に書かれ、commit 対象にはしません。

補足:

- canister 設定は [icp.yaml](/Users/0xhude/Desktop/work/ic-hybrid-sqlite/icp.yaml) にあります
- Candid は [ic_hybrid_sqlite.did](/Users/0xhude/Desktop/work/ic-hybrid-sqlite/ic_hybrid_sqlite.did) に固定しています
- `.icp/cache/`、`.icp/data/`、`target/`、ローカル DB などは `.gitignore` 対象です
