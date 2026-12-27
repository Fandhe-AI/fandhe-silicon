# パイプラインのコンパイル結果の情報の型と取得の口（TASK-1688）の所在と本リポの現状

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1688。ポインタのみ）。

## 所在

feature の条件なしで公開する。外部依存は無い。

| 名前 | 種類 | 場所 |
| ---- | ---- | ---- |
| `PipelineCompileInfo`・`PipelineExecutableInfo`・`CompileStatistic`・`CompileStatisticValue`・`InternalRepresentation` | 値の型 | `crates/core/src/pipeline_compile_info.rs`（`fandhe_silicon_core::pipeline_compile_info`） |
| 5 つの鍵と `PIPELINE_COMPILE_INFO_KEYS` | 定数 | 同上 |
| `ComputeOps::pipeline_compile_info`・`ComputeOps::pipeline_occupancy` | 既定の本体を持つメソッド | `crates/core/src/execution/compute.rs`（`fandhe_silicon_core::execution::ComputeOps`） |

`ScopedDevice` は 2 つの操作を中の device へそのまま渡す。`STRICT_WEBGPU_COMPLIANCE` を持たせた包みは、中へ渡さずに `Unsupported` を返す（[instance-adapter](./instance-adapter.md)）。

## 型と欄

- 5 つの型はどれも `#[non_exhaustive]` で、欄は `pub`。外の crate から構造体式では作れず、`new` と `with_…` で作る（`PipelineExecutableInfo` に `compile_fail,E0639` の doctest）
- `PipelineCompileInfo` は `executables: Vec<PipelineExecutableInfo>`
- `PipelineExecutableInfo` は `name`・`description`・`registers_per_thread: Option<u32>`・`statistics: Option<Vec<CompileStatistic>>`・`representations: Option<Vec<InternalRepresentation>>`。`new(name, description)` は 3 つの `Option` を `None` で作り、`with_registers_per_thread`・`with_statistics`・`with_representations` で値を持たせる
- `CompileStatistic` は `name`・`description`・`value`。`CompileStatisticValue` は `Bool`・`I64`・`U64`・`F64`
- `InternalRepresentation` は `name`・`description`・`is_text: bool`・`data: Vec<u8>`

## `None` と `Some(空)` の違い

取れない項目は `None`、取れたが 0 件の項目は `Some` の空の一覧で表す。`with_statistics(Vec::new())` と `with_representations(Vec::new())` は `Some(空)` を作り、`new` の `None` と等しくない。

## 鍵と一覧

鍵は `FeatureId` の定数で、文字列は `cap:` の後に定数の名前が続く。`PIPELINE_COMPILE_INFO_KEYS` はこの順に 5 つを持ち、ほかの鍵の一覧には入らない。鍵があることは、その項目を返せることを意味しない。

| 定数 | 問う項目 |
| ---- | -------- |
| `PIPELINE_COMPILE_INFO` | コンパイル結果の情報を返す操作 |
| `PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD` | スレッドあたりのレジスタ数 |
| `PIPELINE_COMPILE_INFO_STATISTICS` | 名前つきの統計 |
| `PIPELINE_COMPILE_INFO_REPRESENTATIONS` | 内部表現 |
| `PIPELINE_OCCUPANCY` | occupancy を返す操作 |

## 操作の口と既定の本体

- `pipeline_compile_info(&self, &PipelineHandle) -> Result<PipelineCompileInfo, ContractError>`
- `pipeline_occupancy(&self, &PipelineHandle, threads_per_group: u32, dynamic_group_memory_bytes: u64) -> Result<u32, ContractError>`

どちらの既定の本体も、引数を読まずに `UnsupportedExtensionDefault { op: "pipeline_compile_info" }`・`{ op: "pipeline_occupancy" }` を返す。上書きしない実装は必須の 4 つのメソッドだけで trait を満たす。

## 対応するテストと確かめ方

| 確かめる動き | テスト |
| ------------ | ------ |
| 鍵の順・重ならないこと・値の型・既定の本体 | `crates/core/tests/pipeline_compile_info.rs` |
| 包みの転送（2 つの操作が中へ届き、値が変わらない） | `crates/core/tests/scoped_device_forward.rs`・`scoped_device_scopes.rs` |
| 必須のメソッドの集合 | `crates/core/tests/compute_extension_ops_shape.rs` |

```bash
cargo test -p fandhe-silicon-core --test pipeline_compile_info --test scoped_device_forward --test compute_extension_ops_shape
cargo test -p fandhe-silicon-core --all-features --test scoped_device_forward
```

## Metal の背後実装

`MetalDevice` は 2 つの操作を上書きする（`crates/contract/src/backend_metal.rs`）。

### `pipeline_compile_info`

照らす順は、ロスト（`DeviceLost`）、別の device の handle（`DeviceMismatch`）、表に無い handle（描画のパイプラインの handle を含む。`InvalidArgument`）。

| 欄 | 値 |
| -- | -- |
| `executables` | 1 件。`name` は作成に使った関数の名前（WGSL から作ったものは、渡された WGSL の入口点の名前）、`description` は空 |
| `registers_per_thread` | `None` |
| `representations` | `None` |
| `statistics` | `Some` の 2 件（下表） |

| 順 | 名前 | 値 | 説明 |
| -- | ---- | -- | ---- |
| 1 | `static_threadgroup_memory_length` | `CompileStatisticValue::U64` | 空 |
| 2 | `thread_execution_width` | `CompileStatisticValue::U64` | 空 |

### `pipeline_occupancy`

ロストの後は `DeviceLost`、それ以外は引数を読まずに `Unsupported { op: "pipeline_occupancy", backend: Metal }` を返す。

### 5 つの鍵の値

捕捉の値・probe の結果によらず、実装台帳にも行を持たない。

| 鍵 | 段階 | 理由 | 根拠 |
| -- | ---- | ---- | ---- |
| `PIPELINE_COMPILE_INFO` | `S2` | なし | `RuntimeApi` |
| `PIPELINE_COMPILE_INFO_STATISTICS` | `S2` | なし | `RuntimeApi` |
| `PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD` | `Unsupported` | `NoApi` | なし |
| `PIPELINE_COMPILE_INFO_REPRESENTATIONS` | `Unsupported` | `NoApi` | なし |
| `PIPELINE_OCCUPANCY` | `Unsupported` | `NoApi` | なし |

### 試験

device に触らない試験（鍵の値・台帳の外であること）はどの OS でも流れる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,test-support pipeline_compile_info
```

device の要る 3 本は `crates/contract/tests/backend_metal_pipeline_compile_info.rs` にあり、`#[ignore]` を付けてある。macOS で `--ignored` を付けて流す。ロストの後の 2 つの操作の確かめは feature `fault-injection` を足したときだけ流れる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_pipeline_compile_info -- --ignored
```

- `compile_info_has_one_executable_named_after_the_entry_point`
- `compile_info_statistics_are_the_two_static_values`
- `occupancy_is_unsupported_and_queries_match_the_fields`

## CUDA の背後実装

`CudaDevice` は 2 つの操作を上書きする（`crates/contract/src/backend_cuda.rs`。TASK-1690）。どちらも関数を問い合わせる前に、device の context を呼んだスレッドに結ぶ。

### CUDA の `pipeline_compile_info`

照らす順は、ロスト（`DeviceLost`）、別の device の handle（`DeviceMismatch`）、表に無い handle（`InvalidArgument`）。

| 欄 | 値 |
| -- | -- |
| `executables` | 1 件。`name` は作成に使った入口の名前、`description` は空 |
| `registers_per_thread` | `Some`（関数の属性 `num_regs`） |
| `representations` | `None` |
| `statistics` | `Some` の 5 件（下表） |

値はどれも `CompileStatisticValue::I64`、説明は空で、属性の値をそのまま持つ。

| 順 | 名前 |
| -- | ---- |
| 1 | `shared_size_bytes` |
| 2 | `const_size_bytes` |
| 3 | `local_size_bytes` |
| 4 | `ptx_version` |
| 5 | `binary_version` |

driver の呼び出しの失敗は `BackendFailure`（`op` は `bind_to_thread` か `cuFuncGetAttribute`）、sticky error は `DeviceLost`。`num_regs` が負のときは `BackendFailure`（`op` は `cuFuncGetAttribute`）。

### CUDA の `pipeline_occupancy`

照らす順は、ロスト（`DeviceLost`）、別の device の handle（`DeviceMismatch`）、表に無い handle（`InvalidArgument`）、入力の範囲（`InvalidArgument`）。ここまでは driver を呼ばない。

| 入力 | 受け付ける範囲 |
| ---- | -------------- |
| `threads_per_group` | 1 から `i32::MAX` まで |
| `dynamic_group_memory_bytes` | `usize` に収まる値 |

戻り値は、SM あたりで同時に実行できるブロック数の最大として driver が返した値。driver の失敗は `BackendFailure`（`op` は `bind_to_thread` か `cuOccupancyMaxActiveBlocksPerMultiprocessorWithFlags`）、sticky error は `DeviceLost`。

### CUDA の 5 つの鍵の値

compute capability・ホストメモリのマップの可否・probe の結果によらず、機能の表と probe の表に行を持たない。

| 鍵 | 段階 | 理由 | 根拠 |
| -- | ---- | ---- | ---- |
| `PIPELINE_COMPILE_INFO` | `S2` | なし | `RuntimeApi` |
| `PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD` | `S2` | なし | `RuntimeApi` |
| `PIPELINE_COMPILE_INFO_STATISTICS` | `S2` | なし | `RuntimeApi` |
| `PIPELINE_COMPILE_INFO_REPRESENTATIONS` | `Unsupported` | `NoApi` | なし |
| `PIPELINE_OCCUPANCY` | `S2` | なし | `RuntimeApi` |

### CUDA の試験

鍵の値・2 つの表に行が無いこと・入力の変換の試験は device に触らない。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib pipeline_compile_info
```

device の要る 5 本は `crates/contract/src/backend_cuda.rs` の module `pipeline_compile_info_device_tests` にあり、`#[ignore]` を付けてある。driver の失敗は結果の差し替えで作る。CUDA の device がある環境で `--ignored` を付けて流す。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib pipeline_compile_info_device_tests -- --ignored
```

- `compile_info_and_occupancy_return_the_driver_values`
- `handles_and_inputs_are_checked`
- `driver_failures_are_backend_failures`
- `a_sticky_error_loses_the_device_and_loss_is_checked_first`
- `both_operations_work_on_a_thread_that_did_not_create_the_device`

公開の `Device` の口だけを通る 3 本は `crates/contract/tests/backend_cuda_pipeline_compile_info.rs` にあり、`#[ignore]` を付けてある。CUDA の device がある環境で `--ignored` を付けて流す。ロストの後の 2 つの操作の確かめは feature `fault-injection` を足したときだけ流れる。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_pipeline_compile_info -- --ignored
```

- `compile_info_has_one_executable_named_after_the_entry_point`
- `compile_info_statistics_are_the_five_values`
- `occupancy_checks_the_inputs_and_returns_a_count`

## 完了の条件の確かめ（4/4）

基準は main のコミット `fba5232c`。TASK-1688 の 2/4・3/4 が足したものを、このコミットで引いた件数と名前で示す。device の要る試験はこの確かめでは流していない。

### squash

| 段 | PR | 短い SHA |
| -- | -- | -------- |
| 2/4 | #22722 | `343ef4f3` |
| 3/4 | #22723 | `fba5232c` |

### 名前の件数

`git grep -cwE '<名前>' fba5232c -- crates` で引いた、ファイルごとの件数（core は `crates/core/`、contract は `crates/contract/`）。

| 名前 | 件数 |
| ---- | ---- |
| `PipelineCompileInfo` | core の src/pipeline_compile_info.rs 4・src/execution/compute.rs 2・src/scoped_device/ops.rs 2・tests/pipeline_compile_info.rs 2・tests/scoped_device/mod.rs 4、contract の src/backend_metal.rs 3 |
| `PipelineExecutableInfo` | src/pipeline_compile_info.rs 10・tests/pipeline_compile_info.rs 2・tests/scoped_device/mod.rs 2（以上 core）、src/backend_metal.rs 2 |
| `CompileStatistic` | src/pipeline_compile_info.rs 6・tests/pipeline_compile_info.rs 2・tests/scoped_device/mod.rs 2（以上 core）、src/backend_metal.rs 3 |
| `CompileStatisticValue` | src/pipeline_compile_info.rs 8・tests/pipeline_compile_info.rs 3・tests/scoped_device/mod.rs 2（以上 core）、src/backend_metal.rs 3・tests/backend_metal_pipeline_compile_info.rs 3 |
| `InternalRepresentation` | core の src/pipeline_compile_info.rs 6・tests/pipeline_compile_info.rs 2 |
| `PIPELINE_COMPILE_INFO_KEYS` | src/pipeline_compile_info.rs 1・tests/pipeline_compile_info.rs 5（以上 core）、src/backend_metal.rs 4・tests/backend_metal_pipeline_compile_info.rs 2 |

5 つの鍵（`PIPELINE_COMPILE_INFO`・`PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD`・`PIPELINE_COMPILE_INFO_STATISTICS`・`PIPELINE_COMPILE_INFO_REPRESENTATIONS`・`PIPELINE_OCCUPANCY`）は、どれも次の件数で同じ。core の src は `PIPELINE_COMPILE_INFO` と `PIPELINE_OCCUPANCY` が 2、残りは 3。

- core の src/pipeline_compile_info.rs 2〜3・core の tests 3・contract の src/backend_metal.rs 4・contract の tests 2

method 2 つ（`pipeline_compile_info` と `pipeline_occupancy`）は、trait の `crates/core/src/execution/compute.rs`、転送の `crates/core/src/scoped_device/ops.rs`、Metal の上書きの `crates/contract/src/backend_metal.rs` のどれにも 1 件以上ある。

### 試験の名前の件数

次の 10 本は `git grep -cwE` で 1 本ずつ引くと、どれも 1 件。

- `crates/core/tests/pipeline_compile_info.rs`: keys_are_the_five_in_order_with_cap_prefix・keys_do_not_overlap_other_key_lists・builders_keep_values_and_distinguish_none_from_empty・statistic_values_compare_by_variant_and_value・default_bodies_return_unsupported_extension_default
- `crates/contract/src/backend_metal.rs`: pipeline_compile_info_keys_ignore_capture_and_probe・pipeline_compile_info_keys_are_not_in_the_ledger_and_query_is_closed
- `crates/contract/tests/backend_metal_pipeline_compile_info.rs`: compile_info_has_one_executable_named_after_the_entry_point・compile_info_statistics_are_the_two_static_values・occupancy_is_unsupported_and_queries_match_the_fields

### 試験の件数

Linux で流した `test result:` の行から写した。

| コマンド | passed | ignored |
| -------- | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test pipeline_compile_info` | 5 | 0 |
| `cargo test -p fandhe-silicon-core --doc pipeline_compile_info` | 6 と compile_fail の 1 | 0 |
| `cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib pipeline_compile_info` | 2 | 0 |

統合の試験の file（`backend_metal_pipeline_compile_info`）は `#![cfg(target_os = "macos")]` なので Linux では 0 本流れる。

### `#[ignore]` の数

`git show fba5232c | grep -cE '^\+\s*#\[ignore'` は 3。理由の字句は 3 件とも同じ 1 種。`git show 343ef4f3 | grep -cE '^\+\s*#\[ignore'` は 0。

### unsafe の差と依存の差

| squash | unsafe の差（行） | 依存の差 |
| ------ | ----------------- | -------- |
| `343ef4f3` | 0 | なし |
| `fba5232c` | 0 | `crates/contract/Cargo.toml` の `[[test]]` 1 項目（4 行） |

- unsafe: `git diff -U0 <c>^ <c> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe`
- 依存: `git diff --stat <c>^ <c> -- Cargo.toml Cargo.lock crates/core/Cargo.toml crates/contract/Cargo.toml deps-approved.toml`。`fba5232c` の差は `[[test]]` の追加だけで、`[dependencies]`・`Cargo.lock`・`deps-approved.toml` の差は無い
- `git diff --stat 343ef4f3^ fba5232c -- crates/contract/tests/backend_metal_unsafe_count.rs` の出力が空

### CI の run

- run 番号: `50868184142`（event は push、branch は main）
- headSha: `fba5232c9004796e61b5f936d523755e614db583`
- conclusion: `success`
- 確かめ: `gh run view 50868184142 --json conclusion,headSha,jobs`。PR の題の job は `skipped`、ほかの 8 つの job（`ci-complete` を含む）は `success`

## CUDA の完了の条件の確かめ（4/4）

基準は main のコミット `81ed723d`。TASK-1690 の 2/4・3/4 が足したものは、`CudaDevice` の 2 つの操作（`pipeline_compile_info` と `pipeline_occupancy`）の上書きと 5 つの鍵の値、試験 12 本である。device の要る試験はこの確かめでは流していない。

### CUDA の squash

| 段 | PR | 短い SHA |
| -- | -- | -------- |
| 2/4 | #22729 | `e2b21557` |
| 3/4 | #22736 | `81ed723d` |

### CUDA の足した試験の名前と本数

12 本のうち、device に触らないものが 4 本、device の要るものが 8 本。どの名前も `git grep -cwE '<名前>' 81ed723d -- <ファイル>` をファイルを絞って引くと 1 件。

| ファイルと module | 段 | device | 本数 | 名前 |
| ----------------- | -- | ------ | ---- | ---- |
| `crates/contract/src/backend_cuda.rs` の `pipeline_compile_info_tests` | 2/4 | 触らない | 4 | `keys_return_the_same_values_for_every_capture_and_probe`・`keys_are_outside_the_tables`・`occupancy_inputs_outside_the_range_are_invalid`・`negative_register_count_is_a_backend_failure` |
| 同じファイルの `pipeline_compile_info_device_tests` | 2/4 | 要る | 4 | `compile_info_and_occupancy_return_the_driver_values`・`handles_and_inputs_are_checked`・`driver_failures_are_backend_failures`・`a_sticky_error_loses_the_device_and_loss_is_checked_first` |
| 同じ module | 3/4 | 要る | 1 | `both_operations_work_on_a_thread_that_did_not_create_the_device` |
| `crates/contract/tests/backend_cuda_pipeline_compile_info.rs` | 3/4 | 要る | 3 | `compile_info_has_one_executable_named_after_the_entry_point`・`compile_info_statistics_are_the_five_values`・`occupancy_checks_the_inputs_and_returns_a_count` |

### CUDA の試験の件数

device の無い Linux で `--ignored` を付けずに流し、`test result:` の行から写した。

| コマンド | passed | ignored |
| -------- | ------ | ------- |
| `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib pipeline_compile_info` | 4 | 5 |
| `cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_pipeline_compile_info` | 0 | 3 |
| `cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_pipeline_compile_info` | 0 | 3 |
| `cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` | 1 | 0 |

### CUDA の `#[ignore]` の数

`git show <c> | grep -cE '^\+\s*#\[ignore'` は、`e2b21557` が 4、`81ed723d` が 4。理由の字句は 8 件とも同じ 1 種。

### CUDA の unsafe の差と依存の差

| squash | unsafe の差（行） | 依存の差 |
| ------ | ----------------- | -------- |
| `e2b21557` | 0 | なし |
| `81ed723d` | 0 | `crates/contract/Cargo.toml` の `[[test]]` 1 項目（4 行） |

- unsafe: `git diff -U0 <c>^ <c> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe`
- 依存: `git diff --stat <c>^ <c> -- Cargo.toml Cargo.lock crates/core/Cargo.toml crates/contract/Cargo.toml deps-approved.toml`。`81ed723d` の差は `[[test]]` の追加だけで、`[dependencies]`・`Cargo.lock`・`deps-approved.toml` の差は無い
- `git diff --stat <c>^ <c> -- crates/contract/tests/backend_cuda_unsafe_count.rs` の出力は、2 つの squash のどちらでも空

### CUDA の CI の run

- run 番号: `50969307301`（event は push、branch は main）
- headSha: `1e60336d24e5532b2a03ce48f8ab7245415c9e30`
- conclusion: `success`
- `git merge-base --is-ancestor 81ed723d 1e60336d` は終了コード 0
- 確かめ: `gh run view 50969307301 --json conclusion,headSha,jobs`。PR の題の job は `skipped`、ほかの 8 つの job（`ci-complete` を含む）は `success`
