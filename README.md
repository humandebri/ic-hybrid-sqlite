# ic-hybrid

Internet Computer 向けの hybrid retrieval workspace です。検索本体は `ic-hybrid-engine`、canister runtime adapter は `ic-hybrid-runtime` に分離しています。

現在のベクトル検索は `sqlite-vec` を唯一の実装基盤として使います。文書本文やタグの検索は引き続き SQLite FTS5 を使い、`hybrid_query` では keyword score と vector score を合成します。

- `ic-hybrid-types`
  - 境界をまたぐ共有型だけを持つ
- `ic-hybrid-engine`
  - SQLite FTS5 + `sqlite-vec` を使う検索 engine
- `ic-hybrid-runtime`
  - IC runtime / canister adapter

## 役割分担

- `ic-hybrid-types` は request/result/document 型の唯一の定義元です。
- `ic-hybrid-engine` は document insert、vector search、hybrid query、schema migration を担う主入口です。
- `ic-hybrid-runtime` は canister entrypoint、runtime SQLite 準備、canister 向け payload 制約と response shaping を担う adapter です。

## 公開 API

- `ic_hybrid_types`
  - `HybridQueryFilters`
  - `HybridQueryRequest`
  - `HybridSearchResult`
  - `IndexedDocument`
  - `VectorSearchResult`
- `ic_hybrid_engine`
  - `HybridEngine`
  - `HybridError`
  - `Result<T>`
  - `open` / `open_in_memory` / `migrate` / `clear_documents`
  - `insert_document` / `insert_documents`
- `search` / `hybrid_query`
  - `configure_vector_dimension`
- `ic_hybrid_runtime`
  - `HybridRuntime`
  - canister entrypoints: `reset` / `insert_document` / `insert_documents` / `search` / `hybrid_query`

`ic_hybrid_runtime::hybrid_query` は `ic_hybrid_engine::HybridEngine::hybrid_query` への薄い委譲です。`HybridRuntime::search` は Rust API として `Vec<VectorSearchResult>` を返し、canister `search` entrypoint だけが `(score, String)` へ整形します。

## API Notes

現在の正式入口は次のとおりです。

- host-side の検索本体は `ic_hybrid_engine::HybridEngine`
- canister / runtime adapter は `ic_hybrid_runtime::HybridRuntime`
- 共有境界型は `ic_hybrid_types::*`

整理済みの変更点:

- `ic_hybrid_engine::HybridSqlite` は `ic_hybrid_engine::HybridEngine` に改名
- `ic_hybrid_engine::HybridSqliteError` は `ic_hybrid_engine::HybridError` に改名
- `ic_hybrid_runtime::HybridCanisterRuntime` は `ic_hybrid_runtime::HybridRuntime` に改名
- `ic_hybrid_types::SectionIndexRecord` を削除
- `ic_hybrid_runtime` の `insert_section` / `insert_sections` を削除
- `ic_hybrid_runtime::hybrid_query` から section candidate ベースの再ランキングを削除

現在の `ic-hybrid-runtime` crate は canister 専用の runtime / adapter です。host-side の主APIは `ic_hybrid_engine` を使ってください。
`HybridRuntime` を host-side から直接呼ぶ用途は、再利用 API ではなく runtime 回帰テストやローカル検証を想定しています。

残課題として、名前だけ旧来の文脈を引きずっている箇所があります。

- repo 名と `repository` URL は `ic-hybrid-sqlite` のまま維持

これらのうち、repo 名と `repository` URL は運用資産に触れるため、今回も現状維持にしています。

## 使い分け

engine を直接使う場合:

```rust
use ic_hybrid_engine::{HybridEngine, HybridQueryRequest, IndexedDocument};

let mut engine = HybridEngine::open_in_memory()?;
engine.migrate()?;
engine.configure_vector_dimension(2)?;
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
    keyword_candidate_limit: None,
    vector_candidate_limit: None,
    keyword_weight: None,
    vector_weight: None,
    filters: None,
})?;

assert_eq!(results[0].title, "middleware auth");
# Ok::<(), Box<dyn std::error::Error>>(())
```

runtime adapter を host-side で検証する場合:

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
    filters: None,
})?;

assert_eq!(results[0].title, "middleware auth");
# Ok::<(), Box<dyn std::error::Error>>(())
```

`init` と `insert_documents` の payload size 制約は canister entrypoint 側で適用されます。`HybridRuntime` を Rust から直接呼ぶ場合、この IC message 制約チェックは行いません。`search` の JSON payload 返却も canister entrypoint 側の責務です。

`sqlite-vec` の `vec0` table は固定次元なので、明示的に次元を固定したい場合は `HybridEngine::configure_vector_dimension` か `HybridRuntime::reset(dim)` を先に呼んでください。未設定のまま insert する場合は、最初に入れた document の埋め込み次元で自動確定します。

`HybridEngine::configure_vector_dimension` は空の database に対する初期化 API です。document を 1 件でも投入した後は次元変更を拒否します。既存データを消して次元を切り替えたい場合は `HybridRuntime::reset(dim)` か `clear_documents` 後の再初期化を使ってください。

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
cargo test -p ic-hybrid-runtime
```

大量投入では単件 `insert_document` より `insert_documents` を推奨します。batch API は IC の message size 制約に合わせて、Candid 引数全体に対して約 1.9MB の上限を掛けています。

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

補足:

- canister 設定は [icp.yaml](/Users/0xhude/Desktop/work/ic-hybrid-sqlite/icp.yaml)
- Candid は [ic_hybrid_runtime.did](/Users/0xhude/Desktop/work/ic-hybrid-sqlite/ic_hybrid_runtime.did)
- repo 名に `sqlite` が残っていますが、公開責務の見せ方としては `engine + runtime + types` の workspace として扱います
