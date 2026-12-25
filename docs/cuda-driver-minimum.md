# CUDA の背後実装が device を作る driver の版の下限（TASK-1497）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1497。

## 版の下限の確かめ（2/6）

### 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 版の下限 | `MIN_DRIVER_VERSION`（12060）。`cuDriverGetVersion` の値と整数で比べる | `grep -n 'MIN_DRIVER_VERSION: i32' crates/contract/src/backend_cuda.rs` |
| 確かめの本体 | `check_driver`。ライブラリの有無・`cuInit`・版の問合せを閉包で受ける | `grep -n 'fn check_driver<' crates/contract/src/backend_cuda.rs` |
| 実の driver を通す関数 | `checked_driver_version`。`open_device_with` に渡す | `grep -n 'checked_driver_version' crates/contract/src/backend_cuda.rs` |

### 順序と返す値

`request` は要求の検査（[cuda-device-request](./cuda-device-request.md) の「request の検査（1/5）」）の後、context を作る前に次の順で確かめる。失敗した段より後は呼ばない。

| 順 | 確かめ | 失敗のときの値 |
| -- | ------ | -------------- |
| 1 | driver の共有ライブラリが読み込める | `DeviceUnavailable` |
| 2 | `cuInit` が成功する | `DeviceUnavailable`（文字列は `cuInit: ` で始まる） |
| 3 | `cuDriverGetVersion` が成功する | `DeviceUnavailable`（文字列は `cuDriverGetVersion: ` で始まる） |
| 4 | 版の値が 12060 以上 | `DeviceUnavailable`（文字列は `cuDriverGetVersion: ` で始まり、今の版と 12060 の両方を持つ） |

- 2 と 3 の閉包の panic も `DeviceUnavailable` に写す
- device は、3 で得た版の値を保持する。`cuDriverGetVersion` を context の後にもう一度は呼ばない

### ビルドの版との対応

- `cudarc` は feature `cuda-12060` で宣言する（`crates/contract/tests/loader_features.rs` が固定する）。下限は、その `cudarc` の `CUDA_VERSION` と同じ値
- CUDA toolkit の無い環境でリンクまで通ることの確かめは [all-features-link-check](./all-features-link-check.md)

### 試験

`backend_cuda.rs` の `tests` の中にある。どれも device に触らない。

| 試験 | 確かめること |
| ---- | ------------ |
| `the_minimum_driver_version_is_the_declared_cuda_version` | 下限が 12060 で、`cudarc` の `CUDA_VERSION` と等しい |
| `a_driver_older_than_the_minimum_is_device_unavailable` | 差し替えた版が 12060 以上ならその値を返す。12059 以下・0・負の値は、今の版と 12060 の両方を載せた `DeviceUnavailable` で、失敗の種類は初期化 |
| `the_driver_check_stops_at_the_first_failing_step` | 上の表の順に呼び、失敗した段より後を呼ばない。`cuInit` の閉包の panic は `DeviceUnavailable` |
| `an_old_driver_fails_the_request_before_a_context_is_made` | 版を 12050 に差し替えた `open_device_with` が版の失敗を返し、NVRTC の版の問合せへ進まない。`Graphics` の要求は、版の確かめより先に `InvalidCombination` で拒む |

最後の試験は、CUDA のライブラリの無い環境では、context を作る経路に入ると別の文字列の失敗になるので、順序の違いも見つける。

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests
```

## device の要る試験（4/6）

`#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。

| 試験 | 確かめること |
| ---- | ------------ |
| `backend_cuda.rs` の `driver_minimum_device_tests::the_real_driver_passes_the_minimum_version_check` | 実の driver が context を作る前の確かめを通り、版が 12060 以上。版を 12050 に差し替えた作成は失敗し、その後も device を作れる。device が保持する版は確かめの値と同じ。`driver_version=<値> nvrtc_version=<値> compute_capability=<値>` を 1 行で出す |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::driver_minimum_device_tests
```

`0 passed; 0 failed; 1 ignored` になる。`-- --ignored --nocapture` を付けると、CUDA の device のある環境で流せる。

## 完了の条件の確かめ（6/6）

時点のコミット: `9c30a1de`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 2/6（#23054）と 4/6（#23058）の squash が時点のコミットの祖先 | `git merge-base --is-ancestor` | `f1f18e80`・`6e294caa` はどちらも終了コード 0（出力 (1)） |
| (2) | CUDA のライブラリも toolkit も無い環境でリンクまで通る | `ldconfig` と `command -v nvcc` で無いことを見て、`backend-cuda` だけの組の `cargo check` と `cargo test` を流す | `libcuda` は 0 件、`nvcc` は無い。`cargo check` は終了コード 0。`cargo test` は 682 passed・0 failed・112 ignored・終了コード 0（出力 (2)） |
| (3) | 2/6 の試験 4 本と、4/6 の device の要る試験 1 本 | (2) の `cargo test` の出力の行 | 4 本は `ok`、1 本は `ignored`（出力 (3)） |
| (4) | feature の宣言・unsafe の個数・`CUDARC_CUDA_VERSION` | `--test loader_features` と `--test backend_cuda_unsafe_count`、名前の `git grep`、変数に別の版を入れた `cargo check` | `loader_features` は 9 passed、`backend_cuda_unsafe_count` は 1 passed で、0 failed・終了コード 0。grep は 0 件。`13000` を入れた `cargo check` は終了コード 101、変数なしの流し直しは 0（出力 (4)） |
| (5) | unsafe と依存の差 | 2/6（`f1f18e80`）と 4/6（`6e294caa`）の squash の差 | `unsafe` の行はどちらも 0。依存の記述と `.github` のファイルの変更はどちらも無い（出力 (5)） |
| (6) | CI | `6e294caa` の main の push の run と、ubuntu・macOS のジョブのログ | run `51708156471` は success。(3) の 5 本の行は両方のログにある（出力 (6)） |

出力 (1):

```text
$ git merge-base --is-ancestor f1f18e80 9c30a1de; echo $?
0
$ git merge-base --is-ancestor 6e294caa 9c30a1de; echo $?
0
```

出力 (2)。`grep -c` は 0 件のとき終了コード 1 を返す。`command -v nvcc` は何も出力しない。`cargo test` の件数は、43 個の `test result:` の行の合計。

```text
$ ldconfig -p | grep -c libcuda
0
$ command -v nvcc; echo $?
1
$ cargo check -p fandhe-silicon-contract --no-default-features --features backend-cuda; echo $?
0
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-cuda; echo $?
0
$ awk '/^test result:/{p+=$4; f+=$6; i+=$8; n++} END{print n" results, passed="p" failed="f" ignored="i}' <cargo test の出力を受けたファイル>
43 results, passed=682 failed=0 ignored=112
```

出力 (3)。(2) の `cargo test` の出力から、試験の行を引く。

```text
test backend_cuda::driver_minimum_device_tests::the_real_driver_passes_the_minimum_version_check ... ignored, requires a CUDA device
test backend_cuda::tests::a_driver_older_than_the_minimum_is_device_unavailable ... ok
test backend_cuda::tests::an_old_driver_fails_the_request_before_a_context_is_made ... ok
test backend_cuda::tests::the_driver_check_stops_at_the_first_failing_step ... ok
test backend_cuda::tests::the_minimum_driver_version_is_the_declared_cuda_version ... ok
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --test loader_features --test backend_cuda_unsafe_count; echo $?
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
0
$ git grep -n CUDARC_CUDA_VERSION -- .github scripts Makefile | wc -l
0
$ CUDARC_CUDA_VERSION=13000 cargo check -p fandhe-silicon-contract --no-default-features --features backend-cuda; echo $?
101
$ cargo check -p fandhe-silicon-contract --no-default-features --features backend-cuda; echo $?
0
```

出力 (5)。`grep -c` は 0 件のとき終了コード 1 を返す。`git show --name-only` は何も出力しない。

```text
$ git show -U0 --format= f1f18e80 -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= f1f18e80 -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
$ git show -U0 --format= 6e294caa -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= 6e294caa -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml .github
```

出力 (6)。ログは試験の行だけを引き、行頭の時刻を外して数える（件数の前の空白は詰めて載せる）。`159846811425` は `make verify (fmt + clippy + test)`、`159847004468` は `make verify + build-profiles (macos-latest)`。

```text
$ gh run view 51708156471 -R Fandhe-AI/fandhe-silicon --json headSha,conclusion,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"6e294caa15521b603dedeee3dc139c579961a6d5"}
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/159846811425/logs  # 5 本の行を sort | uniq -c
6 test backend_cuda::driver_minimum_device_tests::the_real_driver_passes_the_minimum_version_check ... ignored, requires a CUDA device
6 test backend_cuda::tests::a_driver_older_than_the_minimum_is_device_unavailable ... ok
6 test backend_cuda::tests::an_old_driver_fails_the_request_before_a_context_is_made ... ok
6 test backend_cuda::tests::the_driver_check_stops_at_the_first_failing_step ... ok
6 test backend_cuda::tests::the_minimum_driver_version_is_the_declared_cuda_version ... ok
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/159847004468/logs  # 5 本の行を sort | uniq -c
6 test backend_cuda::driver_minimum_device_tests::the_real_driver_passes_the_minimum_version_check ... ignored, requires a CUDA device
6 test backend_cuda::tests::a_driver_older_than_the_minimum_is_device_unavailable ... ok
6 test backend_cuda::tests::an_old_driver_fails_the_request_before_a_context_is_made ... ok
6 test backend_cuda::tests::the_driver_check_stops_at_the_first_failing_step ... ok
6 test backend_cuda::tests::the_minimum_driver_version_is_the_declared_cuda_version ... ok
```
