# CUDA の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-181）の所在と本リポの現状

TASK-181 の作業のうち、CUDA の背後実装の能力の一覧・形式単位・表示先の鍵と `limits()` の 3 項目の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-181。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `impl Capabilities for CudaDevice` | `query`・`limits`・`query_ex` の 3 つを実装する。`query_list`・`texture_format_features` は上書きせず、共通の crate の既定の実装のまま | `grep -n -A14 'impl Capabilities for CudaDevice' crates/contract/src/backend_cuda.rs` |
| `cuda_capability_of` | `query`・`query_ex` が呼ぶ。能力の表に行の無い鍵は `UNLISTED_FEATURE_QUERY` | `grep -n -A6 'fn cuda_capability_of' crates/contract/src/backend_cuda.rs` |
| `open_device` | `limits()` の 3 項目を組み立てる | `grep -n -A2 'max_buffer_bytes: attributes.total_mem' crates/contract/src/backend_cuda.rs` |
| 試験 | 同じファイルの `capability_list_tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests` |
| device の要る試験 | `crates/contract/tests/backend_cuda_capability_list.rs` の 3 本と、`backend_cuda.rs` の `capability_list_device_tests` module の 1 本 | 下の「device の要る試験（2/3）」 |

`limits()` の 3 項目の出どころ:

| 項目 | 値の出どころ |
| ---- | ------------ |
| `max_buffer_bytes` | `CudaContext::total_mem` |
| `max_dispatch_dims` | `CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_X`・`_Y`・`_Z` の属性の値 |
| `max_texture_size` | 0 |

## 能力の一覧・形式単位・表示先の鍵の試験（1/3）

試験は `CudaDevice` を作らず、試験の中だけの包み `TableCaps` で確かめる。`TableCaps` の `query`・`query_ex` は `cuda_capability_of` を呼び、`query_list`・`texture_format_features` は既定の実装のまま。
捕捉の組は、compute capability 6 値（1.0・5.3・7.4・7.5・9.0・99.9）とホストメモリのマップの可否の属性 3 値（不明・偽・真）の 18 通り。
一覧は `KeyList` の 4 値（`Features`・`Downlevel`・`Limits`・`TextureFormats`）の 4 つの一覧。
形式単位の試験は、形式単位と形式の鍵の `query_ex` の一致だけを照らす。

| 試験 | 照らすこと |
| ---- | ---------- |
| `query_list_matches_query_ex_for_every_snapshot` | 18 通りの捕捉と 4 つの一覧で、`query_list` の長さと鍵の並びが `keys()` と同じで、各要素の値が同じ鍵の `query_ex` と等しい |
| `texture_format_unit_matches_the_format_key_for_every_snapshot` | 18 通りの捕捉と全形式で、`texture_format_features(format).format_query()` が同じ位置の形式の鍵の `query_ex` と等しい |
| `surface_key_is_unsupported_for_every_snapshot` | 18 通りの捕捉で、表示先の鍵 `FEATURE_SURFACE` の `query_ex` の段階と `query` が `Unsupported` |
| `every_listed_key_passes_the_common_rules` | feature `test-support` で、18 通りの捕捉と 4 つの一覧の全部の鍵と表示先の鍵が、共通の規則の検査（`check_query_ex`）を通る |

確かめ方:

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::capability_list_tests
```

1 本目は `4 passed; 0 failed; 0 ignored`、2 本目は `3 passed; 0 failed; 0 ignored` になる（`every_listed_key_passes_the_common_rules` は feature `test-support` のビルドだけにある）。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付く。統合の試験の 3 本は `request` で得た device（`ComputeOnly`・`ProductIndependent`）、lib の 1 本は `open_device` で開いた device を使う。
`CudaDevice` を通した `query_list`・`texture_format_features` の値は、この device の要る試験（2/3）の `query_list_matches_query_ex_for_every_list`・`texture_format_unit_matches_the_format_key` が見る。

| 試験 | 場所 | 照らす値 |
| ---- | ---- | -------- |
| `query_list_matches_query_ex_for_every_list` | `crates/contract/tests/backend_cuda_capability_list.rs` | 4 つの一覧で、`query_list` の長さと鍵の並びが `keys()` と同じで、各要素の値が `query_ex` と等しく、`query` の段階が各要素の段階と等しく、共通の規則の検査（`check_query_ex`）を通り、段階が `S0` の鍵が 0 件（`FEATURE_MAPPABLE_PRIMARY_BUFFERS` は数えない）。一覧ごとに `list:` の行（鍵の数・`S0` の数・`Unsupported` の数）を標準出力に出す |
| `texture_format_unit_matches_the_format_key` | 同上 | 全形式で `texture_format_features(format).format_query()` が、同じ位置の形式の鍵の `query_ex` と等しい |
| `surface_key_is_unsupported_on_a_requested_device` | 同上 | 表示先の鍵の `query_ex` の段階と `query` が `Unsupported`。`surface:` の行を標準出力に出す |
| `capability_list_device_tests::limits_of_an_opened_device_follow_an_independent_query` | `crates/contract/src/backend_cuda.rs` | device が保持する context から読み直した値と照らす。`max_dispatch_dims` が `CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_X`・`_Y`・`_Z` の値、`max_buffer_bytes` が `CudaContext::total_mem` の値、`max_texture_size` が 0。`limits:` の行に、3 項目と読み直した値と `CudaContext::mem_get_info` の結果（取れなかったときは `None`）を並べる。`mem_get_info` の値は照らさない |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability_list
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::capability_list_device_tests
```

1 本目は `0 passed; 0 failed; 3 ignored`、2 本目は `0 passed; 0 failed; 1 ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 能力の一覧・形式単位・表示先の鍵の device に触らない試験を足す | #17206 |
| 2/3 | 能力の一覧と上限の device の要る試験を足す | #17208 |
