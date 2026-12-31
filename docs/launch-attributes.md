# 起動に付ける属性と共有メモリの上限の宣言（TASK-2066）の所在と本リポの現状

TASK-2066 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
能力の鍵・device の値・パイプラインに依る値は [compute-extension-capability](compute-extension-capability.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2066。ポインタのみ）。

## 所在

| 口 | ファイル | 内容 |
| -- | -------- | ---- |
| `LaunchAttributes` | `crates/core/src/launch_attributes.rs` | 1 回の起動に付ける属性の組。cluster の大きさと協調起動を持つ。値の検査はしない |
| `launch_attribute_feature`・`check_launch_attribute_kinds`・`check_group_memory_opt_in` | 同上 | 属性の種類が要る能力の鍵と、使えるかの照らし |
| `check_cluster_size`・`check_cooperative_groups` | 同上 | 値の照らし。device に触らない |
| `CommandQueue::dispatch_with_attributes` | `crates/core/src/execution/submit.rs` | `dispatch_ex` の引数に属性の組を足した記録。既定の本体つき |
| `ComputeOps::create_pipeline_with_group_memory` | `crates/core/src/execution/compute.rs` | 動的な共有メモリの上限を宣言する作成。既定の本体つき |

## 断りの値

| 条件 | 値 |
| ---- | -- |
| 能力の鍵がある属性・宣言で、鍵の段階が `S1` に届かない | `CapabilityInsufficient`（鍵・`S1`・実際の段階） |
| 能力の鍵が無い属性 | `Unsupported` |
| 属性の値の誤り | `InvalidArgument` |
| `dispatch_with_attributes` を上書きしない実装に、属性を指定した | `UnsupportedExtensionDefault` |
| `create_pipeline_with_group_memory` を上書きしない実装に、宣言つきの作成を呼んだ | `UnsupportedExtensionDefault` |

- 上の表の上の 3 行は `launch_attributes.rs` の照らしの関数の返し。背後実装ごとの返しは「背後実装の返し」の表にあり、そちらは鍵を問い合わせずに属性を `Unsupported` で断る場合がある
- 何も指定しない組は `dispatch_ex` と同じ記録になる
- 種類は `LaunchAttributeKind` の宣言の順に照らし、最初に当たった 1 件を返す
- cluster の大きさは、0 の軸、グループ数がその軸の倍数か、3 軸の積が上限以下か、の順に照らす。積の溢れは上限の超過と同じに扱う

## subgroup の幅を指定する作成（TASK-2070）

| 口 | ファイル | 内容 |
| -- | -------- | ---- |
| `ComputeOps::create_pipeline_with_subgroup_size` | `crates/core/src/execution/compute.rs` | `create_pipeline_with_requirements` の引数に、subgroup の幅を足した作成。既定の本体は、幅の値に依らず `UnsupportedExtensionDefault` |
| `check_subgroup_size_control` | `crates/core/src/launch_attributes.rs` | `cap:SUBGROUP_SIZE_CONTROL` の段階が `S1` に届かなければ `CapabilityInsufficient`。幅の値は受けない |

- 失敗の配達の層は、幅を変えずに中へ渡し、失敗を 1 回だけ写す。`STRICT_WEBGPU_COMPLIANCE` の device では、中を呼ばずに `Unsupported`
- 検査の層は、中の `ComputeOps` をそのまま返す
- 記録の行の欄は `slots`・`requirements`・`subgroup_size`
- Metal・Vulkan・CUDA は、ロストの照らしの後、入力・束縛の配置・要求・幅の値を読まずに `CapabilityInsufficient`（鍵は `cap:SUBGROUP_SIZE_CONTROL`、`required` は `S1`、`actual` は `Unsupported`）を返す。コンパイルもせず、パイプラインの表も変えない

| 試験 | device | 照らすこと |
| ---- | ------ | ---------- |
| `the_subgroup_size_request_is_short_for_every_capture`（3 つの背後実装に 1 本ずつ） | 触らない | 能力のどの捕捉でも `CapabilityInsufficient` で、`actual` が問合せの段階と同じ |
| `the_loss_and_the_capability_are_checked_before_anything_else`（`crates/contract/tests/subgroup_size_refusal_order.rs`） | 触らない | 3 つの本体が、ロスト、能力の順に照らし、ほかの文を挟まない |
| `a_subgroup_size_compiles_nothing`（Metal）・`a_subgroup_size_leaves_the_table_unchanged`（Vulkan）・`a_subgroup_size_compiles_nothing_and_leaves_the_table_unchanged`（CUDA） | 要る | 幅の 4 つの値と、通る入力・通らない入力のどれでも同じ返しで、表とコンパイルの回数（Vulkan は表だけ）が変わらない |

## 包む型

- 失敗の配達の層は、2 つの操作をそのまま中へ渡し、失敗を 1 回だけ写す。`STRICT_WEBGPU_COMPLIANCE` の device では、鍵のある種類と宣言を断る
- 検査の層は、`dispatch_ex` と同じ照らしの後に中へ渡す

## 背後実装の返し

| 背後実装 | `dispatch_with_attributes` | `create_pipeline_with_group_memory` |
| -------- | -------------------------- | ----------------------------------- |
| Metal・Vulkan | ロストの照らしの後、属性があれば `Unsupported`、無ければ `dispatch_ex` | ロストの照らしの後、`CapabilityInsufficient` |
| CUDA | 下の節 | 下の節 |

## CUDA の共有メモリの上限

| 項目 | 内容 |
| ---- | ---- |
| 答えの材料 | device を作るときに 1 回だけ読む `CU_DEVICE_ATTRIBUTE_MAX_SHARED_MEMORY_PER_BLOCK` と `CU_DEVICE_ATTRIBUTE_MAX_SHARED_MEMORY_PER_BLOCK_OPTIN`。前者を読めないか 0 以下なら、属性の名前を入れた `DeviceUnavailable` で device の作成を断る。後者を読めないか、0 以下か、前者より小さければ、後者だけを読めていない扱いにし、作成は断らない |
| `cap:DYNAMIC_SHARED_MEMORY_OPT_IN` | compute capability が 7.5 より低い device は、2 つの値の大小と読み取りの可否によらず `Unsupported`（`NotSupported`・`RuntimeApi`）。7.5 以上では、後者が前者より大きければ `S2`（`RuntimeApi`）、同じなら `Unsupported`（`NotSupported`・`RuntimeApi`）、後者を読めていなければ `S0` |
| device の値 | 鍵が `S2` のときだけ、`max_opt_in_dynamic_shared_memory_bytes` に後者の値 |
| `limit:max_compute_workgroup_storage_size` の値 | `S2`（`RuntimeApi`）で、既定の上限（前者の値）。宣言しないパイプラインの照らしの境と同じ値で、後者の値は返さない。作った device ではいつも値がある |
| 宣言つきの作成 | 宣言が後者を超えれば、カーネルのコンパイルの前に `InvalidArgument`。関数の取得の後に、関数が静的に使う量を引いた上限に照らし直し、通れば `CU_FUNC_ATTRIBUTE_MAX_DYNAMIC_SHARED_SIZE_BYTES` を 1 回設定する（0 バイトの宣言では設定しない） |
| dispatch | `ThreadgroupMemory` の合計がパイプラインの上限を超えれば、記録の前に `InvalidArgument`。宣言しないパイプラインの上限は、前者から静的な量を引いた値 |
| dispatch（静的な量を読めていない） | 宣言しないパイプラインの作成は断らず、動的な共有メモリを 1 バイトでも求めれば、記録の前に `InvalidArgument`。求めない dispatch は受ける |
| dispatch（静的な量だけで前者を超える） | 宣言しないパイプラインと 0 バイトを宣言したパイプラインでは、作成は断らず、どの dispatch も記録の前に `InvalidArgument`。1 バイト以上の宣言は後者から静的な量を引いた値に照らすので、前者を超えていても残りに収まれば受ける |

- 部品は `crates/contract/src/backend_cuda/compute_extension.rs`、device の要る試験は同じ置き場の `compute_extension_device_tests.rs`
- レジスタを共有メモリへ逃がす指定（`.pragma "enable_smem_spilling"`）はカーネルの本文に書く。本文はキャッシュキーの材料なので、有無でキーが変わる

## CUDA の cluster

| 項目 | 内容 |
| ---- | ---- |
| `cap:WORKGROUP_CLUSTER` | compute capability が 9.0 以上なら `S2`（`RuntimeApi`）、低ければ `Unsupported`（`NotSupported`・`RuntimeApi`） |
| `cap:CLUSTER_LAUNCH_CONTROL` | compute capability が 10.0 以上なら `S2`、低ければ `Unsupported`。命令はカーネルの中身に書き、操作の引数は持たない |
| device の値 | `cap:WORKGROUP_CLUSTER` が `S2` のとき、`max_cluster_size` は 8、`launch_attribute_kinds` は `ClusterSize` を含む |
| パイプラインの値 | `max_cluster_size` は `cuOccupancyMaxPotentialClusterSize` の値（8 を超えれば 8）。`cap:WORKGROUP_CLUSTER` が使えない device では `Unsupported` |
| 照らす順 | ロスト、属性の種類、`dispatch_ex` と同じ照らし、パイプラインの値に照らした cluster の大きさ。どの拒否も記録先を変えない |
| 投入 | 属性のある記録は `cuLaunchKernelEx`、無い記録は `cuLaunchKernel` で積む。製品の dispatch の門は、属性のある記録にも同じに効く |

命令の下限の出どころは PTX ISA の各命令の節（`barrier.cluster`・`clusterlaunchcontrol`）の対象のアーキテクチャの行。

## CUDA の非同期の命令の鍵（TASK-2067）

| 鍵 | 使える下限（compute capability） | 出どころ（PTX ISA の節） |
| -- | -------------------------------- | ------------------------ |
| `cap:ASYNC_MEMORY_BARRIER` | 8.0 | `mbarrier.init`・`mbarrier.arrive` |
| `cap:ASYNC_MEMORY_COPY` | 9.0 | `cp.async.bulk` |
| `cap:ASYNC_MEMORY_CLUSTER_STORE` | 9.0 | `st.async` |

- 下限以上なら `S2`（`RuntimeApi`）、低ければ `Unsupported`（`NotSupported`・`RuntimeApi`）
- 命令はカーネルの中身に書く。操作の引数は持たない
- `cap:ASYNC_MEMORY_BULK_COPY` と `cap:ASYNC_MEMORY_MULTICAST` は行を持たず、`Unsupported`（`UnknownFeature`）

## CUDA に行の無い compute の拡張の鍵（TASK-2070）

CUDA に行の無い compute の拡張の鍵はこのほかにもある。ここは次の 7 件を名指しで確かめる。

| 鍵 |
| -- |
| `cap:SUBGROUP_SIZE_CONTROL` |
| `cap:SHARED_MEMORY_LAYOUT_EXPLICIT` |
| `cap:SHARED_MEMORY_LAYOUT_VARIABLE_SIZE` |
| `cap:COMPUTE_DERIVATIVES` |
| `cap:SHADER_CLOCK_SUBGROUP` |
| `cap:SHADER_CLOCK_DEVICE` |
| `cap:WORK_GRAPHS` |

- 答えは `Unsupported`（`UnknownFeature`・根拠なし）。compute capability・共有メモリの上限・probe の結果に依らない
- `S2` の要求に載せると `CapabilityInsufficient`（`actual` は `Unsupported`）

device を使わない試験は `crates/contract/src/backend_cuda.rs` の `capability_list_tests` にある。device で聞く試験は別のファイルにある。

| 試験 | 確かめること |
| ---- | ------------ |
| `extension_keys_without_support_answer_the_same_for_every_capture_and_probe` | 問合せの答えが捕捉と probe の全部の組で同じ |
| `extension_keys_without_support_have_no_extension_row` | `extension_query` が `None` |
| `requiring_an_extension_key_without_support_is_insufficient` | `S2` の要求の返し |
| `the_compute_extension_keys_answer_on_a_device`（`crates/contract/tests/backend_cuda_dispatch_threads.rs`） | 開いた device の問合せの答え。device が要るので `#[ignore]` |

### カーネルの本文と鍵

CUDA C・PTX の作成は、本文から能力の要求を作らない。能力に照らすのは、作る操作の引数で渡した要求と宣言だけ。WGSL は、検証と変換が受け付ける範囲で決まる。

| 書き方・渡し方 | CUDA での返し | 試験 |
| -------------- | ------------- | ---- |
| WGSL の compute の入口点で導関数（`dpdx` など 9 つ）を呼ぶ | `ArtifactRejected`（`wgsl`） | `derivatives_and_clock_calls_are_rejected_before_the_translation` |
| WGSL で、宣言していない `clock`・`clock64` を呼ぶ | 同上 | 同上 |
| WGSL の入口点が `var<workgroup>` を使う | `ArtifactRejected`（`wgsl-translate`） | `a_used_workgroup_variable_is_rejected_by_the_translation` |
| WGSL から作ったパイプラインの dispatch に `threadgroup_memory` を渡す | `InvalidArgument` | `a_wgsl_dispatch_needs_the_declared_workgroup_size` |
| CUDA C・PTX の本文で時刻のカウンター（`clock64()`・`%clock64`）を読む | コンパイルの前の照らし（入力の種類・`slots`・要求）では断らず、要求も付かない | `native_sources_that_read_the_clock_are_accepted_without_a_requirement`。コンパイルと読み込みは `native_kernels_that_read_the_clock_are_created`（device が要る） |
| CUDA C の `extern __shared__` の配列の大きさを dispatch で決める | `threadgroup_memory` の合計がパイプラインの上限までなら通る | `a_declared_pipeline_uses_the_opt_in_memory_and_others_stop_at_the_default`（device が要る） |
| MSL・SPIR-V・DXIL を渡す | `ArtifactRejected`（`unsupported-input`） | `unsupported_inputs_name_the_variant_and_the_accepted_inputs` |

試験はどれも `crates/contract/src/backend_cuda.rs` と `backend_cuda/compute_extension_device_tests.rs` にある。

## CUDA の WGSL のカーネルに渡す総数（TASK-2070）

WGSL から作ったパイプラインのカーネルは、最後の 3 つの仮引数で、走らせるスレッドの総数を x・y・z の順に受ける（[変換の出力](./wgsl-cuda-c.md)）。

| 項目 | 内容 |
| ---- | ---- |
| 値（`dispatch_threads_ex`） | 渡された総数そのもの。倍数でなくても切り上げない |
| 値（ほかの dispatch） | 軸ごとの「グループの数 × `threads_per_threadgroup`」。64 ビットで計算する |
| 決める時 | 起動の直前（`crates/contract/src/backend_cuda.rs` の `thread_totals`）。グループの数をバッファから読む dispatch も、読んだ数で決める |
| 記録 | 引数の並びに `ThreadTotal` を 3 件置く。起動の前の照らしは、ほかの引数と同じに仮引数の数と大きさ（8 バイト）を見る |
| 宣言つきの作成 | 総数の仮引数が 8 バイトでなければ `InvalidArgument`（`C2: kernel parameter <i> takes <size> bytes, which is not the 8 bytes of a thread total`） |

`dispatch_threads_ex` の総数が倍数でないときだけ、切り上げたグループの、番号が総数の外のスレッドが入口の最初の文で戻る（[照らす順](./launch-check-dry-run.md)）。ほかでは、値はどのスレッドの番号よりも大きく、戻るスレッドは無い。

| 試験 | device | 照らすこと |
| ---- | ------ | ---------- |
| `the_thread_totals_are_the_products_of_the_same_axis` | 触らない | 軸ごとの積と、`u32` の最大どうしの積 |
| `only_the_thread_total_arguments_are_set` | 触らない | 総数だけに x・y・z の順に入り、ほかの引数は変わらない |
| `every_wgsl_record_has_the_same_arguments` | 触らない | グループの数・総数の渡し方によらず、引数の並びが同じ |
| `a_given_thread_grid_reaches_the_kernel_unchanged` | 触らない | 渡した総数は、倍数でなくても切り上げた積にならない |
| `translated_params_are_pointers_followed_by_lengths` | 触らない | 宣言つきの作成の、仮引数の数と大きさの照らし |
| `the_kernel_receives_the_thread_totals_after_the_lengths` | 要る | カーネルが受けた 3 つの値が、`dispatch_ex` と `dispatch_indirect_ex` で同じ |
| `a_kernel_without_the_lengths_or_the_totals_is_not_launched` | 要る | 総数の仮引数の無いカーネルを、宣言つきの作成と投入が断る |
| `a_remainder_on_one_axis_runs_only_the_threads_inside`・`a_remainder_on_every_axis_runs_only_the_threads_inside`・`a_thread_grid_within_one_group_runs_only_the_threads_inside` | 要る | 倍数でない総数で、総数の中のスレッドだけが 1 回ずつ書く |
| `the_extra_threads_and_the_launch_times_are_printed` | 要る | 余分に走るスレッドの数と時間を 1 行で出す（[行の欄](./launch-check-dry-run.md)）。時間は照らさない |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test launch_attributes
cargo test -p fandhe-silicon-core --doc -- launch_attributes::
cargo test -p fandhe-silicon-core --all-features --test scoped_device_forward --test scoped_device_strict --test validation_layer_forward
cargo test -p fandhe-silicon-contract --features backend-metal --test launch_attributes_without_support -- --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan --test launch_attributes_without_support -- --ignored
cargo test -p fandhe-silicon-contract --test subgroup_size_refusal_order --test backend_cuda_dispatch_gate
cargo test -p fandhe-silicon-contract --features backend-metal,backend-vulkan,backend-cuda --lib the_subgroup_size_request_is_short_for_every_capture
cargo test -p fandhe-silicon-contract --features backend-metal --lib a_subgroup_size_compiles_nothing -- --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib a_subgroup_size_leaves_the_table_unchanged -- --ignored
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib compute_extension
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::wgsl_input_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_record_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::declared_param_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::wgsl_dispatch_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib compute_extension_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_dispatch_threads -- --ignored
```

`launch_attributes_without_support` と `backend_cuda_dispatch_threads` の試験、`compute_extension_device_tests` の device に触る試験は、device が要るので `#[ignore]` を付けてある。
Metal の行は macOS で流す。
