# CUDA の dispatch の束縛の用途の検査（TASK-1812）の所在と本リポの現状

TASK-1812 の作業のうち、CUDA の背後実装の `CommandQueue::dispatch_ex`（`dispatch` と `dispatch_checked` から届く経路を含む）が、束縛のバッファの用途を記録の時点に照らす形と、device に触らない試験の所在を置く。
private spec 側の記録に従う（ポインタのみ）。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1812。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_cuda.rs` の `dispatch_ex` | `git grep -n -F "fn dispatch_ex(" -- crates/contract/src/backend_cuda.rs` |
| 用途の照らし | 同じファイルの `check_binding_usage` | `git grep -n -F "fn check_binding_usage(" -- crates/contract/src/backend_cuda.rs` |
| 役割 | `UsageRole::StorageBinding` を渡す | `git grep -n -F "UsageRole::StorageBinding" -- crates/contract/src/backend_cuda.rs` |
| 共通の判定 | core の `validate_usage_for_role` | `git grep -n -F "pub use usage_check::" -- crates/core/src/memory.rs` |

## 束縛の用途の照らし（1/4）

- 契約の束縛はすべて storage の束縛として扱う。確保のときに表へ記録した用途に `STORAGE` が無いバッファの束縛は、記録の時点で `InvalidArgument` で拒む。
- 判定は表の記録の値で行い、呼び手が渡すハンドルの `usage()` は使わない。
- 文言に操作の名前 `dispatch_ex` と足りない用途の名前 `STORAGE` を含む。
- 拒否のときは `Err` を返すだけで、記録先・表・device を変えない。

`dispatch_ex` の照らす順:

| 段 | 照らす内容 | 返す値 |
| -- | ---------- | ------ |
| 1 | ロスト（`check_not_lost`） | ロストの失敗 |
| 2 | 記録先が開いている | `InvalidArgument` |
| 3 | パイプライン | `DeviceMismatch`・`InvalidArgument` |
| 4 | 全部の束縛のバッファの表での照らし（別の device・世代違い・表に無い・大きさ） | `DeviceMismatch`・`InvalidArgument` |
| 5 | 束縛の用途（並びの順。`STORAGE`） | `InvalidArgument` |
| 6 | `dispatch_dims`（`check_dispatch_dims`） | `InvalidArgument` |
| 7 | 定数の長さの整列（`check_constant_alignment`）、`offset` と定数の合計（`check_dispatch_extents`） | `InvalidArgument` |
| 8 | slot・空の定数・共有メモリ（`check_dispatch_record`） | `InvalidArgument` |
| 9 | 1 グループのスレッド数の積とパイプラインの最大（`check_threads_per_group`） | `InvalidArgument` |
| 10 | 1 グループの大きさの 0・device の軸ごとの上限・積の上限（`check_threadgroup_size`） | `InvalidArgument` |
| 11 | 共有メモリの合計とパイプラインの上限、静的な量と既定の上限（`check_dynamic_memory`） | `InvalidArgument` |
| 12 | 能力の要求 | `CapabilityInsufficient` |

## device に触らない試験

`crates/contract/src/backend_cuda.rs` の `tests` module。どの OS でも流れる。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `binding_usage_without_storage_is_rejected_with_the_operation_and_usage_names` | 空、`UPLOAD \| DOWNLOAD \| UNIFORM`、`STORAGE` 以外の 13 値の各 1 値 | `InvalidArgument`。文言が `dispatch_ex: ` で始まり `STORAGE` を含む |
| `binding_usage_with_storage_passes` | `STORAGE` を含む 4 通り | 通る |
| `binding_usage_passes_exactly_for_subsets_containing_storage` | 14 値の全部分集合（16384 通り） | 通るのは `STORAGE` を含むときだけ |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests::binding_usage_
```

3 件が通る。

## 用途の申告と申告のない操作の拒否の device の要る試験（2/4）

`crates/contract/tests/backend_cuda_usage_binding.rs`。公開の `Device` の口だけを呼ぶ。どれも `#[ignore = "requires a CUDA device"]` を付ける。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `a_dispatch_binding_without_storage_is_rejected_and_records_nothing` | `UPLOAD \| DOWNLOAD` のバッファを束縛した dispatch、続けて `STORAGE` を含むバッファを束縛した dispatch | 前者は `InvalidArgument`（`dispatch_ex`・`STORAGE` を含む）で、その記録先の `submit` は `Ok`、バッファの内容は変わらない。後者は `Ok` で、製品のビルドの `submit` は `Unsupported { op: "submit" }` |
| `a_storage_binding_is_accepted_with_any_other_usages_declared` | `STORAGE`、`STORAGE \| UNIFORM`、`STORAGE \| UPLOAD \| DOWNLOAD \| UNIFORM` | どれも `Ok` |
| `binding_handle_checks_come_before_the_usage_check` | slot 0 に用途の足りないバッファ、slot 1 に別の device のバッファ | `DeviceMismatch` |
| `copy_and_clear_without_the_needed_usage_are_rejected_and_keep_the_contents` | `DOWNLOAD` の無いコピーの元、`UPLOAD` の無いコピーの先とクリアの対象。対照に必要な用途を持つ組 | 前者は `InvalidArgument` で内容は変わらない。対照は `Ok` で、コピーとクリアが効く |
| `a_copy_length_that_is_not_a_multiple_of_four_is_rejected` | 長さ 6、元の offset 2、先の offset 2。続けて長さ 8・offset 4 | 前の 3 つは `InvalidArgument`。後の 1 つは `Ok` で、同じ記録先で投入できる |
| `declared_uniform_and_storage_usages_are_accepted_and_the_query_returns_them` | `UNIFORM`、`STORAGE`、`UNIFORM \| STORAGE` | `allocate` が `Ok`。`BufferHandle::usage()` が渡した値を返す |
| `a_uniform_binding_without_uniform_is_rejected_and_the_device_stays_usable` | uniform の宣言の配置に、`STORAGE \| UPLOAD \| DOWNLOAD` のバッファで `create_bind_group`。続けて `UNIFORM \| UPLOAD \| DOWNLOAD` のバッファ | 前者は `InvalidArgument`（`UNIFORM`・`uniform-binding` を含む）でバッファの内容は変わらない。後者は `Ok` で、書き込み・空の記録の投入・読み出しが通る |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_usage_binding
```

device が無い環境では 7 件が `ignored` と数えられる。

## `UNIFORM` を申告したバッファをカーネルの引数で渡す device の要る試験（3/4）

`crates/contract/src/cuda_uniform_arg_device_tests.rs`。`lib.rs` で cfg つきの `mod` として宣言し、契約の crate の単体試験のビルドの中にだけ入る。このビルドでは記録を含む投入が走る。どれも `#[ignore = "requires a CUDA device"]` を付ける。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `a_uniform_declared_buffer_passed_as_a_kernel_argument_matches_the_cpu_reference` | `STORAGE \| UNIFORM \| UPLOAD \| DOWNLOAD` の入力（slot 0）と `STORAGE \| UPLOAD \| DOWNLOAD` の出力（slot 1）、`out[i] = in[i] + 1` の CUDA C、要素数 64 | 出力が CPU の参照とビットで一致し、入力は変わらない |
| `a_storage_binding_without_storage_is_rejected_before_any_kernel_runs` | `UNIFORM \| UPLOAD \| DOWNLOAD` の入力を slot 0 に束縛した dispatch | `dispatch` が `InvalidArgument`、記録先の `submit` は `Ok`、出力はゼロのままで入力も変わらない |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_uniform_arg_device_tests
```

device が無い環境では 2 件が `ignored` と数えられる。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1812。ポインタのみ）。

時点のコミット: `57f57a65`。`docs/spec` の gitlink は `c668517fef0b495bb417db26c37e8dff1aaa0556`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 純粋関数と呼び出しの所在 | `57f57a65` に `git grep -n -F` を当てる | 出力 (1) |
| (2) | 試験の名前と行 | `git grep -n` で 12 本の名前を 1 つずつ引く | 出力 (2) |
| (3) | 行頭の `#[ignore` の数 | `git show` と `grep -c` を当てる。段ごとの足した行は `git diff -U0` | 出力 (3) |
| (4) | 依存の差 | 3 つの squash ごとの `git diff --stat` と `Cargo.toml` の差、`make deps-check` | 出力 (4) |
| (5) | unsafe の差 | 3 つの squash ごとの差の unsafe の行の数 | 出力 (5) |
| (6) | CI | `57f57a65` の main の push の run | 出力 (6) |

`5da73a44`・`a25831a4`・`57f57a65` は、それぞれ 1/4・2/4・3/4 の squash。(4) の `make deps-check` は作業木で流した。

出力 (1):

```text
$ git grep -n -F -e 'fn check_binding_usage(' -e 'check_binding_usage(usage)?;' -e 'UsageRole::StorageBinding' 57f57a65 -- crates/contract/src/backend_cuda.rs
57f57a65:crates/contract/src/backend_cuda.rs:2866:fn check_binding_usage(usage: BufferUsage) -> Result<(), ContractError> {
57f57a65:crates/contract/src/backend_cuda.rs:2867:    check_transfer_usage("dispatch_ex", usage, UsageRole::StorageBinding)
57f57a65:crates/contract/src/backend_cuda.rs:6668:            check_binding_usage(usage)?;
$ git grep -n -F 'pub use usage_check::' 57f57a65 -- crates/core/src/memory.rs
57f57a65:crates/core/src/memory.rs:26:pub use usage_check::{UsageRole, validate_usage_for_role};
```

出力 (2):

```text
57f57a65:crates/contract/src/backend_cuda.rs:6809:    fn binding_usage_without_storage_is_rejected_with_the_operation_and_usage_names() {
57f57a65:crates/contract/src/backend_cuda.rs:6829:    fn binding_usage_with_storage_passes() {
57f57a65:crates/contract/src/backend_cuda.rs:6842:    fn binding_usage_passes_exactly_for_subsets_containing_storage() {
57f57a65:crates/contract/src/backend_cuda.rs:16901:    fn a_rejected_clear_keeps_the_nonzero_contents_written_by_a_kernel() {
57f57a65:crates/contract/tests/backend_cuda_usage_binding.rs:113:fn a_dispatch_binding_without_storage_is_rejected_and_records_nothing() {
57f57a65:crates/contract/tests/backend_cuda_usage_binding.rs:153:fn a_storage_binding_is_accepted_with_any_other_usages_declared() {
57f57a65:crates/contract/tests/backend_cuda_usage_binding.rs:177:fn binding_handle_checks_come_before_the_usage_check() {
57f57a65:crates/contract/tests/backend_cuda_usage_binding.rs:207:fn copy_and_clear_without_the_needed_usage_are_rejected_and_keep_the_contents() {
57f57a65:crates/contract/tests/backend_cuda_usage_binding.rs:283:fn a_copy_length_that_is_not_a_multiple_of_four_is_rejected() {
57f57a65:crates/contract/tests/backend_cuda_usage_binding.rs:315:fn declared_uniform_and_storage_usages_are_accepted_and_the_query_returns_them() {
57f57a65:crates/contract/src/cuda_uniform_arg_device_tests.rs:102:fn a_uniform_declared_buffer_passed_as_a_kernel_argument_matches_the_cpu_reference() {
57f57a65:crates/contract/src/cuda_uniform_arg_device_tests.rs:158:fn a_storage_binding_without_storage_is_rejected_before_any_kernel_runs() {
$ git grep -n -F 'mod cuda_uniform_arg_device_tests;' 57f57a65 -- crates/contract/src/lib.rs
57f57a65:crates/contract/src/lib.rs:271:mod cuda_uniform_arg_device_tests;
```

出力 (3):

```text
$ git show 57f57a65:crates/contract/tests/backend_cuda_usage_binding.rs | grep -c '^#\[ignore'
6
$ git show 57f57a65:crates/contract/src/cuda_uniform_arg_device_tests.rs | grep -c '^#\[ignore'
2
$ git show 57f57a65:crates/contract/src/backend_cuda.rs | awk '/^mod tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[ignore' || true
0
$ git diff -U0 5da73a44^ 5da73a44 -- crates | grep -c '^+[[:space:]]*#\[ignore' || true
0
$ git diff -U0 a25831a4^ a25831a4 -- crates | grep -c '^+[[:space:]]*#\[ignore' || true
7
$ git diff -U0 57f57a65^ 57f57a65 -- crates | grep -c '^+[[:space:]]*#\[ignore' || true
2
```

出力 (4):

```text
$ git diff --stat 5da73a44^ 5da73a44 -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ git diff --stat 57f57a65^ 57f57a65 -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ git diff --stat a25831a4^ a25831a4 -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
crates/contract/Cargo.toml | 4 ++++
1 file changed, 4 insertions(+)
$ git diff -U0 a25831a4^ a25831a4 -- crates/contract/Cargo.toml
@@ -99,0 +100,4 @@ required-features = ["backend-cuda", "native-blocking-wait", "fault-injection"]
+[[test]]
+name = "backend_cuda_usage_binding"
+required-features = ["backend-cuda", "native-blocking-wait"]
+
$ make deps-check 2>&1 | tail -1
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

出力 (5):

```text
$ git diff -U0 5da73a44^ 5da73a44 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
$ git diff -U0 a25831a4^ a25831a4 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
$ git diff -U0 57f57a65^ 57f57a65 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
```

出力 (6):

```text
$ gh run list -R Fandhe-AI/fandhe-silicon --branch main --event push --commit 57f57a6550a479e4d7dafebd31aa032fff46eb7a --workflow ci.yml --json databaseId --jq '.[].databaseId'
48916557751
$ gh run view 48916557751 -R Fandhe-AI/fandhe-silicon --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
57f57a6550a479e4d7dafebd31aa032fff46eb7a
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | dispatch の束縛に storage の用途の検査を呼ぶ | #16782 |
| 2/4 | 用途の申告と申告のない操作の拒否の device の要る試験 | #16783 |
| 3/4 | `UNIFORM` を申告したバッファをカーネルの引数で渡す device の要る試験 | #16786 |
| 4/4 | 完了の条件の確かめ | #16787 |
