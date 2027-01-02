# CUDA の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-181）の所在と本リポの現状

TASK-181 の作業のうち、CUDA の背後実装の能力の一覧・形式単位・表示先の鍵と `limits()` の 3 項目の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-181。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `impl Capabilities for CudaDevice` | `query`・`limits`・`query_value`・`instance_flags_supported`・`query_ex` の 5 つを実装する。`query_list`・`query_entries`・`texture_format_features` は上書きせず、共通の crate の既定の実装のまま | `awk '/^impl Capabilities for CudaDevice \{$/,/^\}$/' crates/contract/src/backend_cuda.rs` |
| `cuda_capability_of` | `query`・`query_ex` が呼ぶ。能力の表に行の無い鍵は `UNLISTED_FEATURE_QUERY` | `grep -n -A6 'fn cuda_capability_of' crates/contract/src/backend_cuda.rs` |
| `open_device` | `limits()` の 3 項目を組み立てる | `grep -n -A2 'max_buffer_bytes: attributes.total_mem' crates/contract/src/backend_cuda.rs` |
| 試験 | 同じファイルの `capability_list_tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests` |
| device の要る試験 | `crates/contract/tests/backend_cuda_capability_list.rs` の 3 本と、`backend_cuda.rs` の `capability_list_device_tests` module の 2 本 | 下の「device の要る試験（2/3）」 |

`limits()` の 3 項目の出どころ:

| 項目 | 値の出どころ |
| ---- | ------------ |
| `max_buffer_bytes` | `CudaContext::total_mem` |
| `max_dispatch_dims` | `CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_X`・`_Y`・`_Z` の属性の値 |
| `max_texture_size` | 0 |

## 能力の一覧・形式単位・表示先の鍵の試験（1/3）

試験は `CudaDevice` を作らず、試験の中だけの包み `TableCaps` で確かめる。`TableCaps` の `query`・`query_ex` は `cuda_capability_of` を呼び、`query_list`・`query_entries`・`texture_format_features` は既定の実装のまま。
捕捉の組は、compute capability 6 値（1.0・5.3・7.4・7.5・9.0・99.9）とホストメモリのマップの可否の属性 3 値（不明・偽・真）の 18 通り。
一覧は `KeyList` の 4 値（`Features`・`Downlevel`・`Limits`・`TextureFormats`）の 4 つの一覧。
形式単位の試験は、形式単位と形式の鍵の `query_ex` の一致だけを照らす。

| 試験 | 照らすこと |
| ---- | ---------- |
| `query_list_matches_query_ex_for_every_snapshot` | 18 通りの捕捉と 4 つの一覧で、`query_list` の長さと鍵の並びが `keys()` と同じで、各要素の値が同じ鍵の `query_ex` と等しい |
| `texture_format_unit_matches_the_format_key_for_every_snapshot` | 18 通りの捕捉と全形式で、`texture_format_features(format).format_query()` が同じ位置の形式の鍵の `query_ex` と等しい |
| `surface_key_is_unsupported_for_every_snapshot` | 18 通りの捕捉で、表示先の鍵 `FEATURE_SURFACE` の `query_ex` の段階と `query` が `Unsupported` |
| `every_listed_key_passes_the_common_rules` | feature `test-support` で、18 通りの捕捉と 4 つの一覧の全部の鍵と表示先の鍵が、共通の規則の検査（`check_query_ex`）を通る |
| `query_entries_matches_query_ex_for_every_snapshot` | 18 通りの捕捉と、表を返す鍵の一覧 `CAPABILITY_ENTRY_KEYS` の全部で、`query_entries(key).key_query()` が同じ鍵の `query_ex` と等しく、`entries()` が空。一覧が空なら失敗する |

`query_entries_matches_query_ex_for_every_snapshot` は `TableCaps` の既定の実装を通るので、`CudaDevice` が `query_entries` を上書きしても落ちない。

確かめ方:

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::capability_list_tests
```

1 本目は `15 passed; 0 failed; 0 ignored`、2 本目は `13 passed; 0 failed; 0 ignored` になる。件数は `capability_list_tests` module の全部で、上の表に無い試験も含む。差の 2 本（`every_listed_key_passes_the_common_rules`・`webgpu_ports_pass_the_common_check`）は feature `test-support` のビルドだけにある。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付く。統合の試験の 3 本は `request` で得た device（`ComputeOnly`・`ProductIndependent`）、lib の 2 本は `open_device` で開いた device を使う。
`CudaDevice` を通した `query_list`・`texture_format_features` の値は、この device の要る試験（2/3）の `query_list_matches_query_ex_for_every_list`・`texture_format_unit_matches_the_format_key` が見る。

| 試験 | 場所 | 照らす値 |
| ---- | ---- | -------- |
| `query_list_matches_query_ex_for_every_list` | `crates/contract/tests/backend_cuda_capability_list.rs` | 4 つの一覧で、`query_list` の長さと鍵の並びが `keys()` と同じで、各要素の値が `query_ex` と等しく、`query` の段階が各要素の段階と等しく、共通の規則の検査（`check_query_ex`）を通り、段階が `S0` の鍵が 0 件（`FEATURE_MAPPABLE_PRIMARY_BUFFERS` は数えない）。一覧ごとに `list:` の行（鍵の数・`S0` の数・`Unsupported` の数）を標準出力に出す |
| `texture_format_unit_matches_the_format_key` | 同上 | 全形式で `texture_format_features(format).format_query()` が、同じ位置の形式の鍵の `query_ex` と等しい |
| `surface_key_is_unsupported_on_a_requested_device` | 同上 | 表示先の鍵の `query_ex` の段階と `query` が `Unsupported`。`surface:` の行を標準出力に出す |
| `capability_list_device_tests::limits_of_an_opened_device_follow_an_independent_query` | `crates/contract/src/backend_cuda.rs` | device が保持する context から読み直した値と照らす。`max_dispatch_dims` が `CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_X`・`_Y`・`_Z` の値、`max_buffer_bytes` が `CudaContext::total_mem` の値、`max_texture_size` が 0。`limits:` の行に、3 項目と読み直した値と `CudaContext::mem_get_info` の結果（取れなかったときは `None`）を並べる。`mem_get_info` の値は照らさない |
| `capability_list_device_tests::workgroup_limits_follow_an_independent_query` | `crates/contract/src/backend_cuda.rs` | workgroup の上限の 4 つの鍵と共有メモリの上限の鍵で、`query_value` の値が context から直に読み直した属性の値と等しく、`query_value` の値の組と段階が `query_ex`・`query` と等しい。`workgroup limits:` の行に読み直した値を出す |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability_list
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::capability_list_device_tests
```

1 本目は `0 passed; 0 failed; 3 ignored`、2 本目は `0 passed; 0 failed; 2 ignored` になる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-181。ポインタのみ）。

時点のコミット: `996dc849`。`docs/spec` の gitlink は `ef7ea9443e48c08d5aa63cd8ea72496d9ecee902`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `996dc849` の `backend_cuda.rs` の `capability_list_tests` と `capability_list_device_tests`、`backend_cuda_capability_list.rs` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 8 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 口の所在 | `backend_cuda.rs` の `impl Capabilities for CudaDevice` の関数と `limits()` の 2 項目の組み立てを引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存 | 1/3 と 2/3 の squash の、それぞれの親との差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | `7cf7f1de^`・`7cf7f1de`・`d4ed46e0^`・`d4ed46e0` の差と、`backend_cuda.rs` の `grep -c unsafe` と個数の試験 | 出力 (6) |
| (7) | CI | 2/3 の squash を祖先に持つ main の push の run | 出力 (7) |

`7cf7f1de` は 1/3 の squash、`d4ed46e0` は 2/3 の squash。(4) の 3 つの `cargo test` と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。(4) は出力の行を `sort` で並べる。

出力 (1):

```text
$ git show 996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs | awk '/^mod capability_list_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show 996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs | awk '/^mod capability_list_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs | awk '/^mod capability_list_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
1
$ git show 996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs | awk '/^mod capability_list_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
1
$ git show 996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/tests/backend_cuda_capability_list.rs | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/tests/backend_cuda_capability_list.rs | grep -c '^[[:space:]]*#\[ignore'
3
```

出力 (2):

```text
$ git grep -n "fn query_list_matches_query_ex_for_every_snapshot(" 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs crates/contract/tests/backend_cuda_capability_list.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs:15547:    fn query_list_matches_query_ex_for_every_snapshot() {
$ git grep -n "fn texture_format_unit_matches_the_format_key_for_every_snapshot(" 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs crates/contract/tests/backend_cuda_capability_list.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs:15564:    fn texture_format_unit_matches_the_format_key_for_every_snapshot() {
$ git grep -n "fn surface_key_is_unsupported_for_every_snapshot(" 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs crates/contract/tests/backend_cuda_capability_list.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs:15581:    fn surface_key_is_unsupported_for_every_snapshot() {
$ git grep -n "fn every_listed_key_passes_the_common_rules(" 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs crates/contract/tests/backend_cuda_capability_list.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs:15600:    fn every_listed_key_passes_the_common_rules() {
$ git grep -n "fn query_list_matches_query_ex_for_every_list(" 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs crates/contract/tests/backend_cuda_capability_list.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/tests/backend_cuda_capability_list.rs:36:fn query_list_matches_query_ex_for_every_list() {
$ git grep -n "fn texture_format_unit_matches_the_format_key(" 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs crates/contract/tests/backend_cuda_capability_list.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/tests/backend_cuda_capability_list.rs:67:fn texture_format_unit_matches_the_format_key() {
$ git grep -n "fn surface_key_is_unsupported_on_a_requested_device(" 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs crates/contract/tests/backend_cuda_capability_list.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/tests/backend_cuda_capability_list.rs:82:fn surface_key_is_unsupported_on_a_requested_device() {
$ git grep -n "fn limits_of_an_opened_device_follow_an_independent_query(" 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs crates/contract/tests/backend_cuda_capability_list.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs:15633:    fn limits_of_an_opened_device_follow_an_independent_query() {
```

出力 (3):

```text
$ git show 996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs | awk '/^impl Capabilities for CudaDevice \{$/,/^\}$/' | grep -n '    fn '
2:    fn query(&self, feature: FeatureId) -> CapabilityLevel {
6:    fn limits(&self) -> &LimitsTable {
10:    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
$ git grep -n "max_dispatch_dims: grid_dims,\|max_buffer_bytes: attributes.total_mem," 996dc8492b4902aa08af785f1406b9672538d76b -- crates/contract/src/backend_cuda.rs
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs:757:                max_buffer_bytes: attributes.total_mem,
996dc8492b4902aa08af785f1406b9672538d76b:crates/contract/src/backend_cuda.rs:758:                max_dispatch_dims: grid_dims,
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests 2>&1 | grep -E '^(running|test result:)|(query_list_matches_query_ex_for_every_snapshot|texture_format_unit_matches_the_format_key_for_every_snapshot|surface_key_is_unsupported_for_every_snapshot|every_listed_key_passes_the_common_rules) \.\.\. ok$' | sort
running 4 tests
test backend_cuda::capability_list_tests::every_listed_key_passes_the_common_rules ... ok
test backend_cuda::capability_list_tests::query_list_matches_query_ex_for_every_snapshot ... ok
test backend_cuda::capability_list_tests::surface_key_is_unsupported_for_every_snapshot ... ok
test backend_cuda::capability_list_tests::texture_format_unit_matches_the_format_key_for_every_snapshot ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 202 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::capability_list_device_tests 2>&1 | grep -E '^(running|test result:)|limits_of_an_opened_device_follow_an_independent_query \.\.\. ignored, requires a CUDA device$' | sort
running 1 test
test backend_cuda::capability_list_device_tests::limits_of_an_opened_device_follow_an_independent_query ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 203 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability_list 2>&1 | grep -E '^(running|test result:)|(query_list_matches_query_ex_for_every_list|texture_format_unit_matches_the_format_key|surface_key_is_unsupported_on_a_requested_device) \.\.\. ignored, requires a CUDA device$' | sort
running 3 tests
test query_list_matches_query_ex_for_every_list ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.00s
test surface_key_is_unsupported_on_a_requested_device ... ignored, requires a CUDA device
test texture_format_unit_matches_the_format_key ... ignored, requires a CUDA device
```

出力 (5):

```text
$ git diff --stat 7cf7f1de^ 7cf7f1de -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff --stat d4ed46e0^ d4ed46e0 -- Cargo.lock deps-approved.toml Cargo.toml
$ git diff -U0 d4ed46e0^ d4ed46e0 -- crates/contract/Cargo.toml | grep '^+' | grep -v '^+++ '
+[[test]]
+name = "backend_cuda_capability_list"
+required-features = ["backend-cuda", "test-support"]
+
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff -U0 7cf7f1de^ 7cf7f1de -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 d4ed46e0^ d4ed46e0 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git show HEAD:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

出力 (7):

```text
$ gh run view 46826905646 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
996dc8492b4902aa08af785f1406b9672538d76b
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ git merge-base --is-ancestor d4ed46e0efa0abcd3ec6dde83035d41ba7214fe0 996dc8492b4902aa08af785f1406b9672538d76b && echo ancestor
ancestor
$ gh run view 46826905646 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
143274265898
$ gh run view 46826905646 --job 143274265898 --log | grep -oE '[a-z_:]*(query_list_matches_query_ex_for_every_list|texture_format_unit_matches_the_format_key|surface_key_is_unsupported_on_a_requested_device|limits_of_an_opened_device_follow_an_independent_query) \.\.\. ignored, requires a CUDA device' | sort | uniq -c
      6 backend_cuda::capability_list_device_tests::limits_of_an_opened_device_follow_an_independent_query ... ignored, requires a CUDA device
      3 query_list_matches_query_ex_for_every_list ... ignored, requires a CUDA device
      3 surface_key_is_unsupported_on_a_requested_device ... ignored, requires a CUDA device
      3 texture_format_unit_matches_the_format_key ... ignored, requires a CUDA device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 能力の一覧・形式単位・表示先の鍵の device に触らない試験を足す | #17206 |
| 2/3 | 能力の一覧と上限の device の要る試験を足す | #17208 |
| 3/3 | 完了の条件の確かめ | #17209 |
| 追加 | 表を返す鍵の device に触らない試験を足す | #23836 |
