# 試験の枠が取った device を照らす口（TASK-2945）の所在と、本リポの現状の事実

共通の crate の試験の枠（`test_frame`）にある、試験の側が取った device を走らせる組み合わせと照らす口の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2945。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/core/src/test_frame/device_check.rs` の `on_acquired_device`。`fandhe_silicon_core::test_frame::on_acquired_device` として再公開される | `crates/core/src/test_frame.rs` |
| 試験 | `crates/core/tests/test_frame_device_check.rs`（7 本） | `cargo test -p fandhe-silicon-core --features test-support --test test_frame_device_check` |
| 有効になる条件 | feature `test-support`（`test_frame` と同じ。feature なしのビルドには現れない） | `cargo build -p fandhe-silicon-core` |
| unsafe | 無い（`crates/core` は `#![forbid(unsafe_code)]`） | `crates/core/src/lib.rs` |
| 依存 | 足していない。`[[test]]` に `required-features = ["test-support"]` を付けただけ | `crates/core/Cargo.toml`・`make deps-check` |

## 照らす順と返す値（1/3）

`on_acquired_device(combination, acquire, machine_of, body)` は、試験の本体の閉包の中から呼ぶ。`acquire` は device を取る関数、`machine_of` は device の診断の値を機材の呼び名に写す関数で、どちらも試験の側が渡す。この口は device を取らず、写しの規則を持たない。

| 順 | 当たる条件 | 返す値 | `machine_of` | `body` |
| -- | ---------- | ------ | ------------ | ------ |
| 1 | `acquire(combination)` が `Err` | `RunResult::Indeterminate(IndeterminateReason::MachineUnreachable)` | 呼ばない | 呼ばない |
| 2 | 取れた device の `backend()` が組み合わせの背後実装（`Metal`・`Vulkan`・`Cuda` に当たる `BackendKind`）と違う | `RunResult::Indeterminate(IndeterminateReason::DeviceMismatch)` | 呼ばない | 呼ばない |
| 3 | `machine_of(&device.diagnostics())` が `Some(combination.machine())` でない | `RunResult::Indeterminate(IndeterminateReason::DeviceMismatch)` | 1 回呼ぶ | 呼ばない |
| 4 | 上のどれにも当たらない | `body(combination, &device)` の戻り値 | 1 回呼ぶ | 1 回呼ぶ |

- 1 は `ContractError` の種類を見ない
- `judge` が組み合わせを走らせないと決めた経路では本体が呼ばれないので、`acquire` も呼ばれない

### 試験との対応

| 動き | 試験 |
| ---- | ---- |
| 1 | `an_acquire_failure_is_machine_unreachable_and_neither_the_map_nor_the_body_is_called` |
| 3（`None`・別の機材） | `an_unknown_device_is_device_mismatch_and_the_body_is_not_called`・`another_machine_is_device_mismatch` |
| 2 | `another_backend_is_device_mismatch_even_when_the_map_agrees` |
| 4 | `a_matching_device_passes_the_combination_and_the_device_to_the_body_once` |
| `judge` を通した走らせない経路で device を取らない | `through_judge_the_not_run_path_does_not_acquire` |
| `judge` を通した各経路のラベル | `through_judge_the_paths_give_their_labels` |

試験は `StubDeviceProvider` の device と、試験の中の写しの閉包を使う。device の要る経路は流さない。

```sh
cargo test -p fandhe-silicon-core --features test-support --test test_frame_device_check
```

## Metal の宣言の試験（2/3）

`crates/contract/tests/test_support_test_frame.rs` の `metal_test_declares_on_the_frame`（feature `backend-metal`）は、Metal の組み合わせを宣言し、枠が走らせると決めた経路で `on_acquired_device` を通す。

- 取る: `MetalDeviceProvider::request` で device を取る（macOS のビルドだけ。macOS 以外のビルドは `DeviceUnavailable` を返すので、機材に届かない判定不能になる）。
- 照らす: Metal の device の診断の値が、試験のファイルの写しに当たるときだけ、走らせる組み合わせの機材に当たる。当たらなければ本体を呼ばず判定不能になる。
- 往復の本体: 64 バイトのバッファを確保し、書いたバイト列を `download_async` で読み戻して比べる（待ちは 10 秒まで）。確保に失敗した、読み戻せなかった、打ち切られた、内容が違うときは不一致になる。バッファは最後に解放する。
- 走らせる経路では部品を 1 件書く。走らせない経路では宣言した組み合わせごとに 1 件書く。
- 確かめるのは `fails_test` が偽であることだけで、`Label::Ok` は求めない。`#[ignore]` は付いていない。組み合わせの指定が無い環境（CI を含む）では device を取らない。

Vulkan・CUDA の宣言の試験は、走らせない経路でだけ部品を書く形のまま。`a_run_path_writes_no_record_and_a_not_run_path_writes_one_per_declared_combination` の背後実装の列は Vulkan・CUDA の 2 つ。

## 食い違いと取れない device の試験（2/3 の続き）

同じファイルの補助 `export_with_device` と写し `metal_machine` を、本物の試験と同じ形で通す試験。device には触らない。

| 試験 | feature・ビルド | 入力 | 結果 |
| ---- | --------------- | ---- | ---- |
| `the_device_path_writes_one_indeterminate_part_when_the_device_does_not_match_or_is_unreachable` | `backend-metal` | 組み合わせの指定は `metal-mac-mini`。(a) 試験用の device、(b) `DeviceUnavailable` | `ran_on` は `MetalMacMini`、一時ディレクトリに 1 件。`device_path_check.metal-mac-mini.json` が `"label":"indeterminate"`・`"label_reason":"device-mismatch"`（a）・`"machine-unreachable"`（b） |
| `the_device_path_does_not_acquire_when_the_frame_does_not_run` | 条件なし | 組み合わせの指定なし。取る関数・写し・本体はどれも呼ばれたら落ちる | `ran_on` は `None`。部品は Metal の組み合わせの数だけ書かれる |
| `an_injected_metal_request_failure_is_machine_unreachable` | `backend-metal`・`fault-injection`・macOS のビルドだけ | `MetalDefaultDeviceNoneProvider::request` を取る関数にする | ラベルは `Label::Indeterminate(IndeterminateReason::MachineUnreachable)` |

どの試験も記録のディレクトリの環境変数を読まず、自分の一時ディレクトリにだけ書く。

## 完了の条件の確かめ（3/3）

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2945）。本節は各試験の所在と流し方のコマンドの形を置く。

| 試験のファイル | 試験 | feature・ビルド |
| -------------- | ---- | --------------- |
| `crates/core/tests/test_frame_device_check.rs` | 照らす順と返す値の 7 本（上の「試験との対応」） | `test-support` |
| `crates/contract/tests/test_support_test_frame.rs` | `metal_test_declares_on_the_frame`・`the_device_path_writes_one_indeterminate_part_when_the_device_does_not_match_or_is_unreachable` | `test-support`・`backend-metal` |
| 同上 | `the_device_path_does_not_acquire_when_the_frame_does_not_run` | 条件なし |
| 同上 | `an_injected_metal_request_failure_is_machine_unreachable` | `test-support`・`backend-metal`・`fault-injection`・macOS のビルドだけ |

```sh
# 共通の crate
cargo test -p fandhe-silicon-core --features test-support --test test_frame_device_check

# 契約の crate
cargo test -p fandhe-silicon-contract --features test-support,backend-metal --test test_support_test_frame

# macOS のビルド（差し込みの試験を含む）
cargo test -p fandhe-silicon-contract --features test-support,backend-metal,fault-injection --test test_support_test_frame
```

組み合わせの指定と記録のディレクトリを渡して Metal の宣言の試験を流し、集計の表を出す形は次のとおり。記録のディレクトリは空のディレクトリの絶対パスを渡す。

```sh
FANDHE_SILICON_TEST_MACHINE_COMBINATION=metal-mac-mini \
FANDHE_SILICON_TEST_RECORD_DIR=<絶対パスの空のディレクトリ> \
  cargo test -p fandhe-silicon-contract --features test-support,backend-metal,fault-injection --test test_support_test_frame
scripts/record-summary.sh <同じディレクトリ>
```

## CUDA の宣言の試験と写しの規則（TASK-2946）

所在は `crates/contract/tests/test_support_test_frame.rs` の 1 か所。`cuda_test_declares_on_the_frame`（feature `backend-cuda`）が CUDA の組み合わせを宣言し、枠が走らせると決めた経路でだけ `CudaDeviceProvider::request` で device を取り、`round_trip`（Metal と同じ本体）を呼ぶ。wasm32 のビルドの取る関数は `DeviceUnavailable` を返す。走らせない経路は device に触らず、宣言した組み合わせごとに部品を 1 件書く。無視の属性は付いていない。

### 写しの規則

`cuda_machine`（表 `MACHINE_TABLE`・`machine_by_table`）は、次をすべて満たすときだけ `Machine` に写す。

- `backend_name` が `cuda` に完全一致する
- `adapter_name` が区切り ` (cuda compute_capability=` を含み、最初の区切りの前の部分が表の値に完全一致する

trim・大文字小文字の読み替え・前方一致・部分一致はしない。区切りの後（版）は見ない。どれにも当たらなければ `None` で、`on_acquired_device` は `DeviceMismatch` を返す。表の値の字句は本書に書かない。

Vulkan の宣言の試験（`vulkan_test_declares_on_the_frame`）は往復を持たず、走らせない経路の部品だけを書く（`download_async` の往復は試験 `backend_vulkan_download_async` が持つ）。`a_run_path_writes_no_record_and_a_not_run_path_writes_one_per_declared_combination` の背後実装の列は Vulkan だけ、`the_device_path_does_not_acquire_when_the_frame_does_not_run` の列は Metal・Vulkan・CUDA の 3 つである。上の節の同じ話題の記述より、本節が今の値。

### 試験

| 試験 | feature・ビルド | 入力 | 結果 |
| ---- | --------------- | ---- | ---- |
| `cuda_test_declares_on_the_frame` | `backend-cuda` | 組み合わせの指定は環境変数に従う | `fails_test` が偽。走らせる経路は部品を 1 件、走らせない経路は宣言した CUDA の組み合わせごとに 1 件（今は 2 件）書く。記録のディレクトリが未設定なら書き出さない |
| `the_cuda_machine_map_accepts_only_an_exact_table_row` | `backend-cuda` | 表の行・大文字小文字・空白・区切りの欠け・別の背後実装の名前 | 完全一致だけ `Some`、ほかは `None` |
| `the_cuda_machine_map_ignores_the_version_and_rejects_other_separators_and_rows` | `backend-cuda` | 版だけが違う値、Vulkan の区切り、語の足し引き、タブや改行、背後実装の名前違い、表に無い値 | 版が違っても同じ `Some`、ほかは `None` |
| `the_cuda_device_path_writes_one_indeterminate_part_when_mismatched_or_unreachable` | `backend-cuda`・wasm32 以外 | 試験用の device、`DeviceUnavailable` | `device-mismatch`・`machine-unreachable` の部品 1 件 |
| `the_cuda_device_path_is_device_mismatch_on_the_stub_device_for_each_cuda_combination` | `backend-cuda`・wasm32 以外 | CUDA の全組み合わせ、試験用の device | ラベルは `DeviceMismatch`、`ran_on` は指定の組み合わせ、部品 1 件 |
| `the_cuda_device_path_is_machine_unreachable_without_calling_the_map_or_the_body` | `backend-cuda` | CUDA の全組み合わせ、取る関数が `Err`、写しと本体は呼ばれたら落ちる | ラベルは `MachineUnreachable`、部品 1 件 |

`cuda_test_declares_on_the_frame` は記録のディレクトリの環境変数を読む。写しの 2 本（`the_cuda_machine_map_*`）は書き出さない。残りの 3 本は環境変数を読まず、自分の一時ディレクトリにだけ書く。

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features test-support,backend-cuda --test test_support_test_frame
```

組み合わせの指定と記録のディレクトリを渡して流し、集計の表を出す形は次のとおり（組み合わせの名前は `MachineCombination::name`）。

```sh
FANDHE_SILICON_TEST_MACHINE_COMBINATION=<組み合わせの名前> \
FANDHE_SILICON_TEST_RECORD_DIR=<絶対パスの空のディレクトリ> \
  cargo test -p fandhe-silicon-contract --no-default-features --features test-support,backend-cuda --test test_support_test_frame
scripts/record-summary.sh <同じディレクトリ>
```

## 段の表

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 試験の枠に取った device を走らせる組み合わせと照らす口 | #7097 |
| 2/3 | Metal の宣言の試験を取った device に触る試験にし、判定不能の試験を足す | #7098 |
| 3/3 | 完了の条件の確かめ | #7099 |
| TASK-2946 の 1/3 | CUDA の宣言の試験を取った device に触る試験にする | #7106 |
| TASK-2946 の 2/3 | 写しの規則・食い違い・届かない経路の試験を足す | #7107 |
| TASK-2946 の 3/3 | 完了の条件の確かめ | #7109 |
