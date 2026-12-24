# CUDA Toolkit で無くなる名前の確かめと、古い compute capability の問合せの値（TASK-1498）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1498。

## 無くなる名前が無いことの試験（2/4）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cuda_removed_api_names.rs`（feature の条件は無い。ソースの文字列だけを読む） |
| 読むファイル | `crates/contract` の `src/` と `tests/` の下で、相対パスに `cuda` を含む `.rs` と `.cu`。カーネルの文字列とコメントも含む。この試験のファイルは除く |
| device の情報の名前 | `cudaDeviceProp`・`cudaGetDeviceProperties`・`cuDeviceGetProperties`・`CUdevprop`・`CUdevprop_st` と、`clockRate`・`computeMode` などの欄の名前 8 つ |
| ベクトル型の名前 | `double4`・`long4`・`ulong4`・`longlong4`・`ulonglong4` と、`make_` を付けた形、`_16a`・`_32a` を付けた形（整列の語尾の形は無くなる名前ではないが、基盤のカーネルでは使わない） |

compute capability・グリッドの寸法・スレッドの上限などの device の情報は、`backend_cuda.rs` の `open_device_with` が device の属性の問合せで読む。下位の束縛の crate の feature は `crates/contract/tests/loader_features.rs` が固定する。

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `cuda_sources_do_not_use_removed_names` | 上の名前が 1 つも無い。背後実装の本体・カーネルのソース・子のモジュール・統合試験を読んでいる |
| `only_the_checked_sources_call_the_driver_crate` | 下位の束縛の crate を呼ぶのは上の試験が読むファイルだけで、Runtime API の module を呼ぶファイルは無い |
| `a_removed_name_is_found_in_any_form` | 名前を 1 つ足した入力では見つかり、似た別の名前では見つからない |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --test cuda_removed_api_names
```

## 古い compute capability の問合せの値（3/4）

試験は `crates/contract/src/backend_cuda.rs` の `tests` の中にある。compute capability の値を差し替えて問合せの純粋な関数を呼び、device には触らない。値は 5.0・5.2・5.3・6.0・6.1・6.2・7.0・7.2・7.4 の 9 つ。

| 試験 | 確かめること |
| ---- | ------------ |
| `old_compute_capabilities_are_not_supported_in_every_row_with_an_api` | 表の行のうち、API のある行は全部 `Unsupported`・`NotSupported`・`RuntimeApi`。API の無い行と Vulkan の背後実装が受け持つ行の値は、7.5 の device と同じ。ホストメモリのマップの可否と、probe の結果にはよらない |
| `keys_without_a_row_do_not_depend_on_the_compute_capability` | 鍵の一覧のうち表に行の無い鍵の値は、7.5 の device と同じ |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib old_compute_capabilities
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib keys_without_a_row_do_not_depend
```

## 完了の条件の確かめ（4/4）

時点のコミット: `22025f37`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 無くなる名前の試験 | `--test cuda_removed_api_names` を流す | 3 passed・0 failed・終了コード 0（出力 (1)） |
| (2) | 古い compute capability の問合せの値の試験 | `--lib` に試験の名前の絞り込みを付けて 1 本ずつ流す | 各 1 passed・0 failed・終了コード 0（出力 (2)） |
| (3) | CUDA のソースの名前と、下位の束縛の crate の feature | 名前の `git grep` と `--test loader_features` | grep は 0 件。`loader_features` は 9 passed・0 failed・終了コード 0（出力 (3)） |
| (4) | unsafe と依存の差 | 2/4（`2e004e44`）と 3/4（`2a224dbf`）の squash の差 | `unsafe` の行はどちらも 0。依存の記述と `.github` のファイルの変更はどちらも無い（出力 (4)） |
| (5) | CI | `2a224dbf` を含む main の push の run と、ubuntu・macOS のジョブのログ | run `51645842099` は success。上の 5 本は両方のログで `ok`（出力 (5)） |

出力 (1):

```text
$ cargo test -p fandhe-silicon-contract --test cuda_removed_api_names
running 3 tests
test a_removed_name_is_found_in_any_form ... ok
test only_the_checked_sources_call_the_driver_crate ... ok
test cuda_sources_do_not_use_removed_names ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (2):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib old_compute_capabilities
running 1 test
test backend_cuda::tests::old_compute_capabilities_are_not_supported_in_every_row_with_an_api ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 981 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib keys_without_a_row_do_not_depend
running 1 test
test backend_cuda::tests::keys_without_a_row_do_not_depend_on_the_compute_capability ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 981 filtered out
```

出力 (3)。`git grep` は、名前の一覧を持つ試験のファイルを除いて引く。

```text
$ git grep -nwE 'cudaDeviceProp|cuDeviceGetProperties|CUdevprop|(make_)?(double4|u?long4|u?longlong4)(_16a|_32a)?' 22025f37 -- 'crates/contract/src/*cuda*' 'crates/contract/src/backend_cuda/*' 'crates/contract/tests/*cuda*' ':!crates/contract/tests/cuda_removed_api_names.rs' | wc -l
0
$ cargo test -p fandhe-silicon-contract --test loader_features
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (4)。`grep -c` は 0 件のとき終了コード 1 を返す。2 つ目のコマンドは何も出力しない。

```text
$ git show -U0 --format= 2e004e44 -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= 2e004e44 -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
$ git show -U0 --format= 2a224dbf -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= 2a224dbf -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
```

出力 (5)。ログは試験の行だけを引き、行頭の時刻を外して数える（件数の前の空白は詰めて載せる）。`159645129795` は `make verify (fmt + clippy + test)`、`159645462457` は `make verify + build-profiles (macos-latest)`。

```text
$ gh run view 51645842099 -R Fandhe-AI/fandhe-silicon --json headSha,conclusion,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"2a224dbfb756c507cb63677422a9d4f5b3270996"}
$ git merge-base --is-ancestor 2a224dbf 2a224dbfb756c507cb63677422a9d4f5b3270996; echo $?
0
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/159645129795/logs  # 5 本の行を sort | uniq -c
28 test a_removed_name_is_found_in_any_form ... ok
6 test backend_cuda::tests::keys_without_a_row_do_not_depend_on_the_compute_capability ... ok
6 test backend_cuda::tests::old_compute_capabilities_are_not_supported_in_every_row_with_an_api ... ok
28 test cuda_sources_do_not_use_removed_names ... ok
28 test only_the_checked_sources_call_the_driver_crate ... ok
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/159645462457/logs  # 5 本の行を sort | uniq -c
28 test a_removed_name_is_found_in_any_form ... ok
6 test backend_cuda::tests::keys_without_a_row_do_not_depend_on_the_compute_capability ... ok
6 test backend_cuda::tests::old_compute_capabilities_are_not_supported_in_every_row_with_an_api ... ok
28 test cuda_sources_do_not_use_removed_names ... ok
28 test only_the_checked_sources_call_the_driver_crate ... ok
```
