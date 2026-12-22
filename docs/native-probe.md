# f32 の小さな確かめを device で流す口（TASK-1347）

`crates/core` の `native_kernel` module（feature `native-blocking-wait` の下）の `run_f32_probe` の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 | 確かめ方 |
| ---- | ---- | -------- |
| `run_f32_probe`（`crates/core/src/native_kernel.rs`） | device の `native_kernels()` と `memory()` だけで f32 の要求を 1 回走らせ、出力を返す | `crates/core/tests/native_probe_stub.rs` |
| `crates/core/Cargo.toml` の `[[test]]` | 試験を feature `test-support`・`native-blocking-wait` の下に置く | 下の「確かめ方」 |

## 動き

上から順に照らし、外れたらそこで返す。

| 順 | 照らし | 返す値 |
| -- | ------ | ------ |
| 1 | 操作が `SubgroupSumF32`・`AtomicAdd` のどちらか | 外れは `InvalidArgument` |
| 2 | `m` の規則（`output_len`） | 外れは `InvalidArgument` |
| 3 | `n == 0`、`m == Some(0)` | `InvalidArgument` |
| 4 | 入力の長さが `n` と等しい | 外れは `InvalidArgument` |
| 5 | 入力・出力のバイト数があふれない | あふれは `InvalidArgument` |
| 6 | `native_kernels()` がある | 無ければ `Unsupported { op, backend }`（確保の前） |
| 7 | 入力・出力・印の buffer を確保 | 失敗はそのまま返す |
| 8 | 入力を書き、出力と印を 0 で埋める | 失敗はそのまま返す |
| 9 | `run` を 1 回呼ぶ | `Err` は包まずそのまま返す |
| 10 | 出力を取り出して f32 の列にする | 長さが合わなければ `InvalidArgument` |

- 印は読まない。値の検査もしない。
- 確保した buffer は、成功でも失敗でも解放する。

## 試験

| 試験 | 入力 | 確かめること |
| ---- | ---- | ------------ |
| `gpu_emulated_runs_and_returns_zeros` | 2 操作 × 2 profile × `GpuEmulated` | 長さ 3 で全て 0。要求の記録が 1 件。確保 3・解放 3 |
| `native_returns_unsupported_from_run` | 2 操作 × `Native` | `Unsupported`。記録なし。確保と解放が同数 |
| `bad_requests_are_rejected_without_touching_the_device` | 操作・`n`・`m`・長さ・あふれの外れ | `InvalidArgument`。確保 0。記録なし |
| `cpu_only_is_unsupported_before_allocation` | `CpuOnly` の正しい要求 | `Unsupported`。確保 0 |
| `cpu_only_bad_request_is_invalid_argument` | `CpuOnly` の正しくない要求 | `InvalidArgument` |
| `lost_is_returned_unchanged_and_buffers_freed` | ロストの後 | `DeviceLost` をそのまま返す。確保と解放が同数 |
| `partial_allocation_failure_frees_allocated` | 出力が上限を超える | 確保した 1 つだけ解放 |

## `Exec::probe` の配線（TASK-1347）

`crates/exec/src/entry.rs` の `probe` が、feature `native-blocking-wait` のビルドで device が `native_kernels()` を持つとき、f32 の 2 操作の `Native`・`GpuEmulated` を `run_f32_probe` へつなぐ（要求は private な関数が作り、`n = 768`、`m` は `AtomicAdd` が `Some(3)`）。

| feature | `native_kernels()` | 操作・経路 | 走るもの |
| ---- | ---- | ---- | ---- |
| あり | あり | f32 の 2 操作の `Native`・`GpuEmulated` | `run_f32_probe`。長さ 3 を照らし、`Err` はそのまま返す |
| あり | なし | 同上 | `Unsupported`（今まで通り） |
| なし | - | 同上 | `Unsupported`（今まで通り） |
| どちらも | - | `Cpu` | host の関数 |

試験は `crates/exec/tests/native_probe_routes.rs`（表は `docs/exec-denormal-judgment.md`、今の値は `docs/exec-denormal-judgment-current.md`）。

```sh
cargo test -p fandhe-silicon-exec --features native-blocking-wait,fault-injection
```

## Metal の device の要る試験（3/4）（TASK-1347）

`crates/contract/src/metal_native_probe_device_tests.rs` が、`run_f32_probe` を Metal の device（`Profile::ComputeOnly`）で呼ぶ。`crates/contract/src/lib.rs` の宣言は feature `backend-metal`・`native-blocking-wait` と単体試験のビルドの下にあり、製品のビルドには入らない。純粋な部品とその単体試験（下の試験の表の上 3 行）は `crates/contract/src/native_probe_test_shared.rs` にあり、CUDA の試験と共有する。

| 項目 | 値 |
| ---- | ---- |
| 入力 | 768 要素。ビット列が `(i % 256) + 1` の正の非正規化数 |
| 要求 | `n = 768`。`SubgroupSumF32` は `m = None`、`AtomicAdd` は `m = Some(3)` |
| 出力 | 3 要素 |

| 試験 | 流れる場所 | 確かめること |
| ---- | ---- | ---- |
| `probe_input_is_768_positive_subnormals` | どの OS でも | 長さ 768・全要素が正の非正規化数・周期 256 |
| `probe_requests_have_three_outputs` | どの OS でも | 2 操作 × 2 経路の要求の `n`・`m` と出力の長さ 3 |
| `probe_line_has_the_fixed_form` | どの OS でも | 出力の行の形 |
| `subgroup_sum_f32_native_probe`・`subgroup_sum_f32_gpu_emulated_probe`・`atomic_add_native_probe`・`atomic_add_gpu_emulated_probe` | macOS（`#[ignore]` 付き） | `Ok` と出力の長さ 3。`probe op=<名前> route=<N または G> bits=<3 つの 16 進>` の 1 行を標準出力へ書く。判定の値は固定しない |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib native_probe_test_shared::pure_tests
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib metal_native_probe_device_tests::device -- --ignored --nocapture
```

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test native_probe_stub
make verify
```

## 完了の条件の確かめ（4/4）（TASK-1347）

private spec 側の記録に従う（ポインタのみ）。

時点のコミット: `255e7052`。以下の記録は、純粋な部品を `native_probe_test_shared` へ切り出す前のもの。

| # | 確かめる項目 | 方法 | 結果 |
| ---- | ---- | ---- | ---- |
| 1 | 2 操作 × 3 経路の呼び出し | 下の表の試験の名前を `git grep` で引く | 6 つの組すべてに対応する試験がある |
| 2 | Metal の device の要る試験 | 4 つの名前を `git grep` で引き、`#[ignore` で始まる行を数える | 4 つの名前が見つかり、`#[ignore` は 4 行。入力は 768 要素・ビット列 `(i % 256) + 1`。`--ignored` は付けていない |
| 3 | device に触れない試験 | 下の 3 つのコマンド | `test result: ok. 6 passed; 0 failed`・`ok. 7 passed; 0 failed`・`ok. 3 passed; 0 failed` |
| 4 | unsafe の差 | 3 段の squash の差（`<c>^` と `<c>`）の `crates` の追加行から、コメント行を除いて `unsafe` を数える | `1c083365`・`d6ad0e9a`・`cf909039` の順に 0・0・0 |
| 5 | 依存の差 | 3 段の差の `Cargo.lock`・`deps-approved.toml`、各段の `Cargo.toml` の差の行、`make deps-check` | `Cargo.lock`・`deps-approved.toml` の差は無し。`Cargo.toml` の差は 1/4 が `crates/core/Cargo.toml`、2/4 が `crates/exec/Cargo.toml` の `[[test]]` の 1 節だけ、3/4 は無し。`make deps-check` の終了コードは 0 |
| 6 | main の push の CI | `gh run view 48186801854 --json conclusion,headSha,event,headBranch,jobs` | run `48186801854`・conclusion `success`・event `push`・branch `main`・headSha `cf90903936e0c4ecccd216ce9133323196e2a565`。`make check`・`make verify`・`make verify + build-profiles (macos-latest)`・`make deny`・wasm32・hook の 2 ジョブ・`ci-complete` が `success`。headSha は 3/4 のマージの commit そのもので、祖先の確かめ（`git merge-base --is-ancestor`）の終了コードは 0 |

2 操作 × 3 経路の試験は `crates/exec/tests/native_probe_routes.rs` にあり、各試験が `SubgroupSumF32`・`AtomicAdd` の 2 操作を順に回す。

| 経路 | 試験 | 返る判定 |
| ---- | ---- | ---- |
| `GpuEmulated` | `gpu_emulated_is_judged_through_stub_kernels` | 試験用の device の読み戻しが 0 のため `FlushToZero`・根拠 `Observed` |
| `Native` | `native_is_judged_through_recording_kernels` | 同上（要求を記録する包みの kernels で） |
| `Cpu` | `cpu_is_judged_on_host_without_device_requests` | `Preserve`。device への要求は 0 |

`git grep` の出力（`255e7052`）。

```text
crates/exec/tests/native_probe_routes.rs:202:fn gpu_emulated_is_judged_through_stub_kernels() {
crates/exec/tests/native_probe_routes.rs:224:fn native_is_judged_through_recording_kernels() {
crates/exec/tests/native_probe_routes.rs:242:fn cpu_is_judged_on_host_without_device_requests() {
crates/contract/src/metal_native_probe_device_tests.rs:164:    fn subgroup_sum_f32_native_probe() {
crates/contract/src/metal_native_probe_device_tests.rs:170:    fn subgroup_sum_f32_gpu_emulated_probe() {
crates/contract/src/metal_native_probe_device_tests.rs:179:    fn atomic_add_native_probe() {
crates/contract/src/metal_native_probe_device_tests.rs:185:    fn atomic_add_gpu_emulated_probe() {
```

```sh
cargo test -p fandhe-silicon-exec --features native-blocking-wait,fault-injection --test native_probe_routes
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test native_probe_stub
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib metal_native_probe_device_tests
```

3 段の差の `<c>^` は、各段の squash のコミットの 1 つ前のコミット。

## CUDA の device の要る試験（TASK-1349）

`crates/contract/src/cuda_native_probe_device_tests.rs` が、`run_f32_probe` を CUDA の device（`Profile::ComputeOnly`）で呼ぶ。`crates/contract/src/lib.rs` の宣言は単体試験のビルド・feature `backend-cuda`・`native-blocking-wait`・wasm32 以外の下にあり、製品のビルドには入らない。純粋な部品とその単体試験（下の試験の表の上 3 行）は `crates/contract/src/native_probe_test_shared.rs` にあり、Metal の試験と共有する。

| 項目 | 値 |
| ---- | ---- |
| 入力 | 768 要素。ビット列が `(i % 256) + 1` の正の非正規化数 |
| 要求 | `n = 768`。`SubgroupSumF32` は `m = None`、`AtomicAdd` は `m = Some(3)` |
| 出力 | 3 要素 |

| 試験 | 流れる場所 | 確かめること |
| ---- | ---- | ---- |
| `probe_input_is_768_positive_subnormals` | どの OS でも | 長さ 768・全要素が正の非正規化数・周期 256 |
| `probe_requests_have_three_outputs` | どの OS でも | 2 操作 × 2 経路の要求の `n`・`m` と出力の長さ 3 |
| `probe_line_has_the_fixed_form` | どの OS でも | 出力の行の形 |
| `subgroup_sum_f32_native_probe`・`subgroup_sum_f32_gpu_emulated_probe`・`atomic_add_native_probe`・`atomic_add_gpu_emulated_probe` | CUDA の device（`#[ignore]` 付き） | `Ok` と出力の長さ 3。`probe op=<名前> route=<N または G> bits=<3 つの 16 進>` の 1 行を標準出力へ書く。判定の値は固定しない |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib native_probe_test_shared::pure_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib cuda_native_probe_device_tests::device -- --ignored --nocapture
```

## CUDA の完了の条件の確かめ（TASK-1349）

private spec 側の記録に従う（ポインタのみ）。

時点のコミット: `5f7d6f13`。

| # | 確かめる項目 | 方法 | 結果 |
| ---- | ---- | ---- | ---- |
| 1 | 2 操作 × 3 経路の呼び出し | 下の表の試験の名前を `git grep` で引く | 6 つの組すべてに対応する試験がある。`Native`・`GpuEmulated` は CUDA の device の要る 4 本、`Cpu` は `cpu_is_judged_on_host_without_device_requests` |
| 2 | 判定の値が返ること | `crates/exec/tests/native_probe_routes.rs` の 3 つの試験が assert する値を見て、下の exec のコマンドを流す | `test result: ok. 6 passed; 0 failed; 0 ignored`。値は下の表のとおりで、試験用の device の値 |
| 3 | CUDA の device の要る試験 | `#[ignore = "requires a CUDA device"]` の行を数える | 4 行。ほかの `#[ignore` は無い。`--ignored` は付けていない |
| 4 | device に触れない試験 | 下の contract のコマンド | `test result: ok. 3 passed; 0 failed; 4 ignored`。通った 3 本は `native_probe_test_shared::pure_tests` にある |
| 5 | unsafe・依存の差 | 1/2 の squash のコミット `a75a7228` とその 1 つ前のコミットの差（`a75a7228^` と `a75a7228`）。`crates` の追加行と削除行の `unsafe` を数え、`*Cargo.toml`・`*Cargo.lock`・`deps-approved.toml`・`deny.toml` の差のファイル名を出す | `unsafe` は 0 行。依存のファイルの差は無し。`crates` で変わったファイルは下の 4 つ |
| 6 | main の push の CI | `gh run view 51085731230 --json conclusion,headSha,event,headBranch,jobs` | run `51085731230`・conclusion `success`・event `push`・branch `main`・headSha `e3bde0d7ab4ce794c7182788822a5c1ba8e2f57d`。`PR title` のジョブは `skipped` で、ほかのジョブは `success`。`a75a7228` は headSha の祖先（`git merge-base --is-ancestor` の終了コード 0） |

| 経路 | 試験 | 試験が assert する値 |
| ---- | ---- | ---- |
| `GpuEmulated` | `gpu_emulated_is_judged_through_stub_kernels` | `FlushToZero`・根拠 `Observed` |
| `Native` | `native_is_judged_through_recording_kernels` | `FlushToZero`・根拠 `Observed` |
| `Cpu` | `cpu_is_judged_on_host_without_device_requests` | `Preserve`。device への要求は 0 |

`git grep` の出力（`5f7d6f13`）。

```text
crates/contract/src/cuda_native_probe_device_tests.rs:66:    fn subgroup_sum_f32_native_probe() {
crates/contract/src/cuda_native_probe_device_tests.rs:72:    fn subgroup_sum_f32_gpu_emulated_probe() {
crates/contract/src/cuda_native_probe_device_tests.rs:81:    fn atomic_add_native_probe() {
crates/contract/src/cuda_native_probe_device_tests.rs:87:    fn atomic_add_gpu_emulated_probe() {
crates/exec/tests/native_probe_routes.rs:206:fn gpu_emulated_is_judged_through_stub_kernels() {
crates/exec/tests/native_probe_routes.rs:228:fn native_is_judged_through_recording_kernels() {
crates/exec/tests/native_probe_routes.rs:246:fn cpu_is_judged_on_host_without_device_requests() {
crates/contract/src/native_probe_test_shared.rs:59:    fn probe_input_is_768_positive_subnormals() {
crates/contract/src/native_probe_test_shared.rs:73:    fn probe_requests_have_three_outputs() {
crates/contract/src/native_probe_test_shared.rs:88:    fn probe_line_has_the_fixed_form() {
```

`git diff --name-only a75a7228^ a75a7228 -- crates` の出力。

```text
crates/contract/src/cuda_native_probe_device_tests.rs
crates/contract/src/lib.rs
crates/contract/src/metal_native_probe_device_tests.rs
crates/contract/src/native_probe_test_shared.rs
```

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib native_probe
cargo test -p fandhe-silicon-exec --features native-blocking-wait,fault-injection --test native_probe_routes
```
