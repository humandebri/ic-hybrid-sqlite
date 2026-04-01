# Engine Core Refactor Plan

## 目的

`ic_hybrid_engine` を検索ライブラリの唯一の依存中心に寄せ、`ic_hybrid_runtime` は canister / adapter 層として明確に従属させる。
責務は「検索アルゴリズム」と「ローカル永続化」に限定し、それ以外は入れない。

## この計画でやらないこと

- HTTP
- embedding 生成
- chunking
- queue / worker
- auth / ACL
- observability server
- LLM / reranker 連携
- network 越し storage abstraction
- 複雑な query language
- tenant / sync / subscription

## 前提として確認した現状

- `README.md` はすでに `engine` と `runtime` を分けているが、説明の主軸がまだ workspace 紹介寄りで、`engine first` に寄り切っていない。
- `crates/ic_hybrid_engine/src/query.rs` に候補収集、fallback、融合、最終整列がまとまっている。
- `crates/ic_hybrid_types/src/lib.rs` では `VectorSearchResult` と `HybridSearchResult` が分かれており、返り値の共通化余地がある。
- `crates/ic_hybrid_runtime/src/payload.rs` には canister `search` 用の JSON shaping が残っており、これは adapter 責務として正しい。
- `crates/ic_hybrid_engine/src/schema.rs` では migration 後に `validate_consistency()` をすでに実行している。
- `crates/ic_hybrid_engine/tests/pbt_invariants.rs` と `tests/performance_regression.rs` はあるが、仕様不変条件と規模上限の明示はまだ弱い。

## 設計方針

1. core は `ic_hybrid_engine`
2. wire / canister 都合は `ic_hybrid_runtime`
3. ranking 改善は責務追加ではなく「小さい差し替え点」に留める
4. 仕様は README ではなく型・テスト・crate docs にも固定する
5. 段階的に進め、各段階でテストと docs を揃える

## 実施フェーズ

### Phase 0: 仕様固定と公開境界の棚卸し

目的:
実装を始める前に、core の責務と境界条件を先に固定する。

主対象:

- `README.md`
- `crates/ic_hybrid_engine/src/lib.rs`
- `crates/ic_hybrid_runtime/src/lib.rs`
- `crates/ic_hybrid_types/src/lib.rs`
- 既存テスト一覧

やること:

- `engine` が主依存、`runtime` が adapter であることを短い設計メモとして固定する
- 公開 API を棚卸しし、`engine` に残すものと `runtime` に残すものを分類する
- 返り値型の現状差分を整理する
- filter semantics と境界条件の論点を列挙する
- 既存テストを「仕様」「回帰」「性能」「PBT」に分類する
- 各 Phase の受け入れ基準を先に決める

成果物:

- この `plan.md`
- 必要なら `README.md` 冒頭の短い方針文
- 実装順に沿った PR 分割案

完了条件:

- 何を core に残し、何を adapter に追い出すかが文章で一意に読める
- 以降の Phase で仕様議論をやり直さなくてよい

### Phase 1: Engine first の公開境界を固める

目的:
`engine` を主役、`runtime` を adapter として明文化する。

変更対象:

- `README.md`
- `crates/ic_hybrid_engine/src/lib.rs`
- `crates/ic_hybrid_runtime/src/lib.rs`
- 必要なら workspace / crate docs

やること:

- README を `ic_hybrid_engine` 起点の構成に書き換える
- 利用例はまず engine のみを提示し、runtime は後段の adapter として記載する
- 「このライブラリがやらないこと」を README と crate docs に明記する
- `/Users/...` の絶対パス記述を削除する
- runtime は「canister entrypoint と payload shaping を担う adapter」と定義し直す

完了条件:

- README 冒頭で engine が唯一の主依存として読める
- runtime を使わなくても主要ユースケースが完結して見える

### Phase 2: 検索返り値を型付きで統一する

目的:
JSON 文字列化都合を core から追い出す。

変更対象:

- `crates/ic_hybrid_types/src/lib.rs`
- `crates/ic_hybrid_engine/src/vector_search.rs`
- `crates/ic_hybrid_engine/src/query.rs`
- `crates/ic_hybrid_runtime/src/payload.rs`
- runtime / engine テスト

やること:

- `VectorSearchResult` と `HybridSearchResult` の共通部分を整理する
- 必要なら `SearchResult` / `SearchDocument` / `ScoreBreakdown` のような小さい型へ再編する
- engine の公開 API はすべて型付き返り値に統一する
- JSON payload 生成は runtime adapter にのみ残す

設計メモ:

- ここで generics を過剰に入れない
- `SearchResult<TBreakdown>` か、共通ドキュメント + 個別スコア詳細の二層で十分
- Candid 制約があるため、`ic_hybrid_types` の変更は runtime 側の互換影響も同時に確認する

完了条件:

- core crate に JSON 文字列都合が残らない
- `search` と `hybrid_query` が同じ設計思想の返り値になる

### Phase 3: `hybrid_query` を候補選定と最終整列に分解する

目的:
ranking 改善と filter 修正を分離し、保守性を上げる。

主対象:

- `crates/ic_hybrid_engine/src/query.rs`

やること:

- 内部関数を次の責務で分ける
- keyword candidate retrieval
- vector candidate retrieval
- fallback candidate retrieval
- candidate union / filter application
- fusion / rerank
- final truncate / stable ordering

補足:

- これは公開 API の追加ではなく内部整理に留める
- 関数分割後、必要なら `query/` ディレクトリ化を検討する
- ただし 1 回目はファイル分割より責務分離を優先する

完了条件:

- `query.rs` を読んだとき、候補集めと順位付けの境界が明確
- filter バグ修正が fusion ロジックに波及しにくい

### Phase 4: スコア融合を小さい差し替え点にする

目的:
責務を増やさず、ranking 戦略だけ差し替え可能にする。

主対象:

- `crates/ic_hybrid_engine/src/query.rs`
- 必要なら `crates/ic_hybrid_engine/src/scoring.rs`

やること:

- 既定実装は現行維持
- `ScoringPolicy` 相当の極小 abstraction を導入する
- 候補は `DefaultFusion` `RrfFusion` `WeightedSumFusion`
- trait か enum のどちらか小さい方を採用する

推奨:

- まずは enum ベースで始める
- state を持たないなら trait より enum の方が読みやすい
- plugin 機構や動的 dispatch は入れない

完了条件:

- 既定結果は現状互換
- 融合戦略差し替えのために query 本体を書き換えなくて済む

### Phase 5: filter と境界条件の意味論を固定する

目的:
仕様の曖昧さが広がる前に、境界条件を先に固定する。

主対象:

- `README.md`
- crate docs
- engine テスト

明文化する項目:

- `tags` は AND か OR か
- empty query + filter only の挙動
- 次元不一致時の挙動
- `top_k = 0` の扱い
- `candidate_limit = 0` の扱い
- fallback が走る条件

現状メモ:

- いまの実装は `top_k.max(1)` で 0 を 1 に丸めている
- `vector_index::search` は `candidate_limit == 0` で空を返す
- これを仕様として維持するか、明示エラーへ寄せるかをここで決める

完了条件:

- README とテストから境界挙動が一意に読める
- 実装依存の偶然が仕様扱いされない

### Phase 6: batch insert を一次 API に寄せる

目的:
大量投入の主経路を README と API の両方で正規化する。

主対象:

- `crates/ic_hybrid_engine/src/lib.rs`
- `crates/ic_hybrid_engine/src/document.rs`
- batch 周辺テスト

やること:

- `insert_documents` を fast path として扱う
- transaction 境界を batch 側に固定する
- `insert_document` は convenience API であることを docs に明記する
- batch の部分成功禁止を仕様化する
- エラーが batch 内 index を示せるよう整理する

完了条件:

- batch の失敗意味論が明確
- README と実装の推奨経路が一致する

### Phase 7: consistency と migration の見せ方を強化する

目的:
このライブラリの一番壊してはいけない部分を前面に出す。

主対象:

- `crates/ic_hybrid_engine/src/schema.rs`
- `crates/ic_hybrid_engine/src/vector_index.rs`
- `crates/ic_hybrid_engine/src/lib.rs`
- 関連テスト

やること:

- 既存の migration 後 self-check を維持する
- `validate_consistency()` を public もしくは debug API として露出するか検討する
- `HybridError::InconsistentState` の文言を改善する
- repair API は追加しない

完了条件:

- 壊れている状態が利用者に説明可能になる
- consistency check が docs と API の両方から見える

### Phase 8: PBT と性能上限の可視化を強化する

目的:
表面的な API 挙動ではなく、不変条件と現実的な規模上限を固める。

主対象:

- `crates/ic_hybrid_engine/tests/pbt_invariants.rs`
- `crates/ic_hybrid_engine/tests/performance_regression.rs`
- `README.md`

追加したい不変条件:

- 同じ入力なら順序が安定する
- filter を強めると結果集合は縮小しかしない
- `keyword_weight = 1` なら vector 要素が順位に影響しない
- `vector_weight = 1` なら keyword 要素が順位に影響しない
- `candidate_limit` を増やしても top1 が不自然に悪化しない
- `insert_documents(batch)` と `insert_document(loop)` が同値

性能可視化:

- 1k / 10k / 50k docs
- dim 384 / 768
- `top_k` 10 / 50
- `candidate_limit` 32 / 128
- `cargo bench` までは広げず、ignored test か既存 harness 拡張で十分
- README に「期待してよい規模」を書く

完了条件:

- 性能最適化ではなく、性能上限の説明責任を果たせる
- 仕様を支えるテストが example ベースから invariant ベースへ寄る

## 推奨実行順

1. Phase 0 で仕様と受け入れ基準を固定する
2. Phase 1 で docs と責務境界を明文化する
3. Phase 2 と Phase 3 で core API / 内部構造を整理する
4. Phase 4 と Phase 5 で ranking と仕様境界を固定する
5. Phase 6 と Phase 7 で投入経路と整合性チェックを固める
6. Phase 8 で不変条件と規模上限を可視化する

## 各フェーズの最小レビュー単位

- PR 0: 仕様固定、棚卸し、受け入れ基準整理
- PR 1: README / crate docs / engine first 化
- PR 2: 結果型の整理
- PR 3: `query.rs` 分解
- PR 4: fusion abstraction 導入
- PR 5: filter semantics と境界条件の仕様化
- PR 6: batch insert の正規化
- PR 7: consistency API / error 改善
- PR 8: PBT / perf harness 強化

## 検証方針

- 各フェーズで少なくとも `cargo test -p ic-hybrid-engine` を実行する
- 型変更が入るフェーズでは `cargo test` で runtime 側の影響も確認する
- README のサンプルコードは可能なら doc test として維持する
- performance harness は CI 常時実行ではなく、手動確認用の固定ケースを残す

## 判断メモ

- `runtime optional` は「workspace から消す」意味ではなく、「利用者の主依存にしない」ことを優先する
- 大げさな拡張点は避ける。差し替え点は小さく、静的で、型で追える形にする
- 仕様が揺れそうな点は README だけでなくテスト名にも出す
- repair や高機能化は後回しではなく、意図的にスコープ外とする
