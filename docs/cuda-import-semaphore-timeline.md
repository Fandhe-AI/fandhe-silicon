# CUDA の背後実装の timeline semaphore の取り込みの照らし（TASK-727）の所在と本リポの現状

TASK-727 の作業のうち、CUDA の背後実装の `import_semaphore_timeline` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-727。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| `import_semaphore_timeline` | `CudaDevice` の `ExternalInterop` の実装。feature `ext-interop` の unix のビルドにある | `git grep -n -F "fn import_semaphore_timeline(" -- crates/contract/src/backend_cuda.rs` |
| ハンドルの照らし | `take_timeline_fd` | `git grep -n -F "fn take_timeline_fd(" -- crates/contract/src/backend_cuda.rs` |
| 相互運用の口のほかの操作 | [cuda-ext-accessors](cuda-ext-accessors.md) | 同左 |

## ハンドルの照らしと試験（1/2）

`import_semaphore_timeline(external, wait_value)` は、ハンドルの種類、fd の有無の順に照らし、最初に当たったものを返す。

| 入力 | 返す値 |
| ---- | ------ |
| binary のハンドル（fd の有無によらない） | `Err(InvalidArgument("import_semaphore_timeline requires a timeline semaphore handle"))` |
| fd の無い timeline のハンドル | `Err(InvalidArgument("import_semaphore_timeline requires a handle that carries an fd"))` |
| fd を持つ timeline のハンドル | `Err(Unsupported { op: "import_semaphore_timeline", backend: Cuda })` |

| 試験 | 置き場 | 照らす値 |
| ---- | ------ | -------- |
| `a_binary_handle_is_rejected_without_taking_its_fd` | `crates/contract/src/backend_cuda.rs` の `timeline_import_tests` | `take_timeline_fd` が fd を持つ・持たない binary のハンドルをどちらも上の 1 行目の値で返し、fd を持つハンドルの fd は取り出さない |
| `a_timeline_handle_without_an_fd_is_rejected` | 同上 | `take_timeline_fd` が上の 2 行目の値を返す |
| `a_timeline_handle_with_an_fd_passes_and_gives_up_the_fd` | 同上 | `take_timeline_fd` がハンドルの fd（同じ番号）を返し、ハンドルは fd を持たなくなる |
| `an_imported_handle_can_be_written_into_the_submit_wait` | 同上 | `import_semaphore_timeline` が返すハンドルを `submit` の `wait` に渡す関数がコンパイルできる（関数は呼ばない） |
| `import_semaphore_timeline_rejects_a_binary_handle` | `crates/contract/tests/backend_cuda_ext_interop.rs` | `Box<dyn Device>` の `external_interop()` から、fd を持つ・持たない binary のハンドルがどちらも上の表の 1 行目の値 |
| `import_semaphore_timeline_rejects_a_handle_without_an_fd` | 同上 | 同じ口から、fd の無い timeline のハンドルが上の表の 2 行目の値 |
| `import_semaphore_timeline_does_not_import_a_handle_with_an_fd` | 同上 | 同じ口から、fd を持つ timeline のハンドルが上の表の 3 行目の値 |
| `extension_ops_keep_the_trait_defaults` | 同上 | `export_semaphore_timeline` は `UnsupportedExtensionDefault`。unix のビルドでは、fd の無い timeline のハンドルの `import_semaphore_timeline` は上の表の 2 行目の値 |

`backend_cuda_ext_interop.rs` の試験は CUDA の device に触るので `#[ignore = "requires a CUDA device"]` を付け、通常の確認では走らず `ignored` になる。

| 置き場 | cfg・feature |
| ------ | ------------ |
| `timeline_import_tests` | `test`・`ext-interop`・unix |
| `backend_cuda_ext_interop.rs` の 3 つの新しい試験 | `backend-cuda`・`ext-interop`・unix |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,ext-interop --lib backend_cuda::timeline_import_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,ext-interop --test backend_cuda_ext_interop
```

1 つ目は 4 件が通る。2 つ目は 8 件が `ignored` になる。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-727。ポインタのみ）。

時点のコミット: `d4ea79ad`。`docs/spec` の gitlink は `8b7ee91d68bbe1e1e16c7028bc83d0bcba671fc8`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `d4ea79ad` の `backend_cuda.rs` の `timeline_import_tests` と `backend_cuda_ext_interop.rs` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 8 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | 口の所在 | `git grep -n -F` で 2 つの関数の頭と、`cuImportExternalSemaphore` の字句の数を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存と crates の差 | `d4ea79ad^ d4ea79ad` の差 | 出力 (5) |
| (6) | CI | 1/2 のマージの後の main の push の run | 出力 (6) |

出力 (1) の `backend_cuda_ext_interop.rs` の 9 件のうち 1 件 `fault_hooks_are_present_with_default_bodies` は `#[cfg(feature = "fault-injection")]` の下でだけ有効で、`backend-cuda,ext-interop` の実行（出力 (4)）では数えられないので、実行は 8 件になる。

`d4ea79ad^` は 1/2 の squash `d4ea79ad` の親。(4) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show d4ea79ad:crates/contract/src/backend_cuda.rs | awk '/^mod timeline_import_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show d4ea79ad:crates/contract/src/backend_cuda.rs | awk '/^mod timeline_import_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show d4ea79ad:crates/contract/tests/backend_cuda_ext_interop.rs | grep -c '^[[:space:]]*#\[test\]'
9
$ git show d4ea79ad:crates/contract/tests/backend_cuda_ext_interop.rs | grep -c '^[[:space:]]*#\[ignore'
9
```

出力 (2):

```text
$ git grep -n "fn an_imported_handle_can_be_written_into_the_submit_wait(" d4ea79ad -- crates
d4ea79ad:crates/contract/src/backend_cuda.rs:11678:    fn an_imported_handle_can_be_written_into_the_submit_wait() {
$ git grep -n "fn a_binary_handle_is_rejected_without_taking_its_fd(" d4ea79ad -- crates
d4ea79ad:crates/contract/src/backend_cuda.rs:11685:    fn a_binary_handle_is_rejected_without_taking_its_fd() {
$ git grep -n "fn a_timeline_handle_without_an_fd_is_rejected(" d4ea79ad -- crates
d4ea79ad:crates/contract/src/backend_cuda.rs:11702:    fn a_timeline_handle_without_an_fd_is_rejected() {
$ git grep -n "fn a_timeline_handle_with_an_fd_passes_and_gives_up_the_fd(" d4ea79ad -- crates
d4ea79ad:crates/contract/src/backend_cuda.rs:11711:    fn a_timeline_handle_with_an_fd_passes_and_gives_up_the_fd() {
$ git grep -n "fn extension_ops_keep_the_trait_defaults(" d4ea79ad -- crates
d4ea79ad:crates/contract/tests/backend_cuda_ext_interop.rs:75:fn extension_ops_keep_the_trait_defaults() {
$ git grep -n "fn import_semaphore_timeline_rejects_a_binary_handle(" d4ea79ad -- crates
d4ea79ad:crates/contract/tests/backend_cuda_ext_interop.rs:101:fn import_semaphore_timeline_rejects_a_binary_handle() {
$ git grep -n "fn import_semaphore_timeline_rejects_a_handle_without_an_fd(" d4ea79ad -- crates
d4ea79ad:crates/contract/tests/backend_cuda_ext_interop.rs:123:fn import_semaphore_timeline_rejects_a_handle_without_an_fd() {
$ git grep -n "fn import_semaphore_timeline_does_not_import_a_handle_with_an_fd(" d4ea79ad -- crates
d4ea79ad:crates/contract/tests/backend_cuda_ext_interop.rs:140:fn import_semaphore_timeline_does_not_import_a_handle_with_an_fd() {
```

出力 (3):

```text
$ git grep -n -F "fn import_semaphore_timeline(" d4ea79ad -- crates/contract/src/backend_cuda.rs
d4ea79ad:crates/contract/src/backend_cuda.rs:3311:    fn import_semaphore_timeline(
$ git grep -n -F "fn take_timeline_fd(" d4ea79ad -- crates/contract/src/backend_cuda.rs
d4ea79ad:crates/contract/src/backend_cuda.rs:3328:fn take_timeline_fd(
$ git grep -n 'cuImportExternalSemaphore' d4ea79ad -- crates/contract/src | wc -l
0
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,ext-interop --lib backend_cuda::timeline_import_tests 2>&1 | grep -E '^(running|test result:)'
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 153 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,ext-interop --test backend_cuda_ext_interop 2>&1 | grep -E '^(running|test result:)'
running 8 tests
test result: ok. 0 passed; 0 failed; 8 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
```

出力 (5):

```text
$ git diff --stat d4ea79ad^ d4ea79ad -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core crates/contract/tests/backend_cuda_unsafe_count.rs
$ git diff --name-only d4ea79ad^ d4ea79ad -- crates
crates/contract/src/backend_cuda.rs
crates/contract/tests/backend_cuda_ext_interop.rs
```

出力 (6):

```text
$ gh run list --branch main --event push --commit d4ea79ad2f70465dbee2f26a196d8563ba3a77d3 --workflow ci.yml --json databaseId --jq '.[].databaseId'
44970788133
$ gh run view 44970788133 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
d4ea79ad2f70465dbee2f26a196d8563ba3a77d3
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view 44970788133 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
137049891291
$ gh run view 44970788133 --job 137049891291 --log | grep -oE 'test [a-z_:]*(an_imported_handle_can_be_written_into_the_submit_wait|a_binary_handle_is_rejected_without_taking_its_fd|a_timeline_handle_without_an_fd_is_rejected|a_timeline_handle_with_an_fd_passes_and_gives_up_the_fd|extension_ops_keep_the_trait_defaults|import_semaphore_timeline_rejects_a_binary_handle|import_semaphore_timeline_rejects_a_handle_without_an_fd|import_semaphore_timeline_does_not_import_a_handle_with_an_fd) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      4 test backend_cuda::timeline_import_tests::a_binary_handle_is_rejected_without_taking_its_fd ... ok
      4 test backend_cuda::timeline_import_tests::a_timeline_handle_with_an_fd_passes_and_gives_up_the_fd ... ok
      4 test backend_cuda::timeline_import_tests::a_timeline_handle_without_an_fd_is_rejected ... ok
      4 test backend_cuda::timeline_import_tests::an_imported_handle_can_be_written_into_the_submit_wait ... ok
      4 test extension_ops_keep_the_trait_defaults ... ignored, requires a CUDA device
      4 test import_semaphore_timeline_does_not_import_a_handle_with_an_fd ... ignored, requires a CUDA device
      4 test import_semaphore_timeline_rejects_a_binary_handle ... ignored, requires a CUDA device
      4 test import_semaphore_timeline_rejects_a_handle_without_an_fd ... ignored, requires a CUDA device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | timeline semaphore の取り込みのハンドルを照らし、device の要る試験を足す | #5509 |
| 2/2 | 完了の条件の確かめ | #5510 |
