# instance と adapter の型と trait（TASK-2967）

## 所在

- 実装: `crates/core/src/instance.rs`
- 公開のパス: `fandhe_silicon_core::instance`
- 型と trait（feature の条件なし）: `InstanceDescriptor`・`MemoryBudgetThresholds`・`ShaderLogOptions`（[shader-log-request](shader-log-request.md)）・`GlBackendOptions`・`Gles3MinorVersion`・`GlDebugFns`・`BackendError`・`RequestAdapterCallback`・`RequestDeviceCallback`・`Adapter`・`Instance`
- 型と trait（feature `sync-request` の裏）: `SyncAdapter`・`AdapterList`・`SyncInstance`
- 試験: `crates/core/tests/instance_descriptor.rs`・`crates/core/tests/instance_traits.rs`
- 背後実装を束ねる型 `BundledInstance`（`contract-core` の裏）: `crates/contract/src/instance.rs`・`crates/contract/src/instance/part.rs`・`crates/contract/src/instance/select.rs`。公開のパスは `fandhe_silicon_contract::instance`
- 記述子を受ける device の要求 `request_with`（feature `sync-request` の裏）: `crates/contract/src/instance.rs`。公開のパスは `fandhe_silicon_contract::instance`
- `BundledInstance` と `request_with` の試験: `crates/contract/src/instance/tests.rs`・`crates/contract/tests/bundled_instance.rs`
- 頁が参照する、ほかの module の型: `BackendSet`（`fandhe_silicon_core::backend_set`）・`InstanceFlags`（`fandhe_silicon_core::instance_flags`）・`BackendKind`・`Capabilities`（`fandhe_silicon_core::capability`）・`ContractError`（`fandhe_silicon_core::error`）・`AdapterInfo`・`AdapterOptions`・`FeatureLevel`・`FeatureLevelSupport`・`NoSurface`（`fandhe_silicon_core::adapter`）・`Device`・`DeviceRequest`（`fandhe_silicon_core::device`）

## 記述子と閾値の型（2/8）

| 型 | 欄 | 既定 | derive・`Default` | 作り方 |
| -- | -- | ---- | ----------------- | ------ |
| `InstanceDescriptor` | `backends: BackendSet`・`flags: InstanceFlags`・`memory_budget_thresholds: MemoryBudgetThresholds`・`shader_log: ShaderLogOptions`・`gl: GlBackendOptions` | `BackendSet::all()`・空・2 欄とも `None`・受け取らない・`GlBackendOptions` の既定 | `Debug`・`Clone`・`PartialEq`・`Eq`。`Default` は手書き | `default()` の後に欄へ代入する。構造体の式では作れない |
| `MemoryBudgetThresholds` | `for_resource_creation: Option<u8>`・`for_device_loss: Option<u8>` | 2 欄とも `None` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`・`Default` | `default()` の後に欄へ代入する。構造体の式では作れない |
| `GlBackendOptions` | `gles_minor_version: Gles3MinorVersion`・`debug_fns: GlDebugFns` | `Automatic`・`Auto` | `Debug`・`Clone`・`PartialEq`・`Eq`・`Default` | `default()` の後に欄へ代入する。構造体の式では作れない |
| `Gles3MinorVersion` | 値は `Automatic`・`Version0`・`Version2` | `Automatic` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`・`Default` | 値を名指す |
| `GlDebugFns` | 値は `Auto`・`ForceEnabled`・`Disabled` | `Auto` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Default`（`Hash` は無い） | 値を名指す |

どの型も値を持つだけで、背後実装を呼ぶ動きは持たない。

| 試験 | 確かめること |
| ---- | ------------ |
| `descriptor_defaults_to_all_backends_no_flags_no_thresholds` | `backends`・`flags`・`memory_budget_thresholds` の既定の値 |
| `thresholds_keep_every_assigned_value` | 閾値の 2 欄に 0・100・255・`None` を代入すると、その値がそのまま返り、もう一方の欄は変わらない |
| `values_differing_in_one_field_are_not_equal` | 欄が 1 つだけ違う値は等しくない |
| `the_gles_minor_version_is_automatic_by_default_and_keeps_an_assigned_value` | `gl.gles_minor_version` の既定は `Automatic` で、代入した値がそのまま返る |
| `the_debug_functions_are_automatic_by_default_and_keep_an_assigned_value` | `gl.debug_fns` の既定は `Auto` で、代入した値がそのまま返る |

## instance と adapter の trait（3/8）

| 型・trait | 中身 | feature |
| --------- | ---- | ------- |
| `BackendError` | `backend: BackendKind`・`error: ContractError`。`new` で作る。`Debug`・`Clone`・`PartialEq`・`Eq` | 条件なし |
| `RequestAdapterCallback`・`RequestDeviceCallback` | 結果を受ける `FnOnce`。native は `Send` が要り、wasm32 は要らない | 条件なし |
| `Adapter` | `Capabilities + Any + Send + Sync`。`info`・`feature_level_support`（既定の実装あり）・`request_device_then` | 条件なし |
| `Instance<S = NoSurface>` | `Any + Send + Sync`。`backends`・`backend_errors`・`request_adapter_then` | 条件なし |
| `SyncAdapter` | `Adapter` を継ぐ。`request_device` | `sync-request` |
| `AdapterList` | `adapters: Vec<Box<dyn SyncAdapter>>`・`errors: Vec<BackendError>`・`messages: Vec<DiagnosticMessage>`（失敗でない診断）。`new` と `with_messages` で作る | `sync-request` |
| `SyncInstance<S = NoSurface>` | `Instance<S>` を継ぐ。`enumerate_adapters`・`request_adapter` | `sync-request` |

`BackendError` と `AdapterList` は構造体の式では作れない。

trait を実装する側が守る振る舞いは次のとおり。

- device を作る 2 つの method は `&self` を取り、呼んだ後も adapter の値は呼び手に残る
- 作成が `Ok` を返した adapter は、以後の作成に `ContractError::InvalidArgument` を返す。`Err` で終わった作成は回数に数えない
- 元の `Instance` の値が破棄された後も、adapter から device を作れるようにする
- 返した device は、`Instance`・`Adapter` の値が破棄された後も使えるように保つ
- コールバックは 1 回だけ実行する。要求を見るだけで拒めるときは method が戻る前に実行し、渡す `Result` はその場で返す method の戻り値と揃える
- `feature_level_support` の既定の実装は `info().backend` から答える
- `dyn Adapter`・`dyn Instance` は `&dyn Any` へ変換でき、`downcast_ref` で実装の型を参照できる

試験は、外の crate に置いた模擬の実装で流す。

| 試験 | 確かめること |
| ---- | ------------ |
| `trait_objects_convert_and_keep_working` | `Box<dyn SyncInstance>` から `&dyn Instance`、`Box<dyn SyncAdapter>` から `Box<dyn Adapter>` への変換と、変換の後の呼び出し |
| `adapter_callback_is_called_once_with_the_sync_value` | adapter のコールバックは成功でも拒否でも 1 回で、操作から戻った時点で呼ばれ、値がその場で返す形と同じ |
| `device_callback_is_called_once_with_the_sync_value` | device のコールバックの同じ 3 点（成功・作成の失敗・背後実装の食い違い） |
| `adapter_creates_one_device_and_allows_retry_after_failure` | 食い違いは `InvalidCombination`、失敗の後は呼び直せ、成功の後は `InvalidArgument` |
| `adapter_works_after_the_instance_is_dropped` | instance を落とした後も device を作れ、adapter を落とした後もその device を使える |
| `trait_objects_are_send_and_sync` | 4 つの trait object が `Send + Sync` |
| `concrete_types_are_reachable_through_any` | `dyn Adapter`・`dyn Instance` から実装の型を参照できる |
| `default_feature_level_support_answers_from_the_adapter_backend` | 背後実装の種類 5 と段階 2 の 10 組の答え |
| `value_types_keep_the_given_fields` | `BackendError::new`・`AdapterList::new`・`AdapterList::with_messages` の欄が渡した値のまま |
| `wasm32` の module | wasm32 では `Send` でない関数がコールバックの 2 つの型に入る（型検査だけ） |

## 背後実装を束ねる instance の作成（4/8）

`BundledInstance::new` は `InstanceDescriptor` を受け、背後実装ごとの部品を作って 1 つに束ねる。
作るのは、記述子の `backends` と、ビルドが持つ集合（`enabled_backends`）の積だけで、順は `BackendSet::iter` の順。
`new` が部品を渡すのは GL だけ（`instance.rs` の `PARTS`。[gl-egl-context](gl-egl-context.md) の「公開の instance からの到達」）。積に GL が無いか、GL の部品を作れなければ `DeviceUnavailable` を返す。
`BundledInstance` は `Instance` を条件なしで、`SyncInstance` を feature `sync-request` の裏で実装する（列挙と選択は次の節）。

| 場合 | 戻り値 |
| ---- | ------ |
| 積が空 | `InvalidCombination`（`none of the requested backends [..] is included in this build`）。部品は作らない |
| 1 つも作れない | `DeviceUnavailable`（`no backend could be created (Metal: <理由>; Vulkan: <理由>)`） |
| 1 つ以上作れる | `Ok`。作れなかった背後実装は、種類と `DeviceUnavailable` の理由の組を作る順に保持する |

部品の無い背後実装は、理由 `adapter enumeration is not provided` の失敗になる。

単体の試験は、模擬の部品と、引数で渡す集合を使う。

| 試験 | 確かめること |
| ---- | ------------ |
| `partial_failure_keeps_the_others_and_records_the_reason` | 3 つのうち 1 つが失敗すると、残りが束ねられ、失敗は種類と理由の 1 件になる |
| `total_failure_reports_every_reason_in_order` | 全部失敗すると、理由が作る順に並ぶ `DeviceUnavailable` |
| `empty_intersection_is_rejected_without_building_parts` | 積が空なら `InvalidCombination` で、部品の作成は 0 回 |
| `backends_outside_the_descriptor_are_not_built` | 記述子に無い背後実装は作らない |
| `backend_without_a_part_is_reported` | 部品の無い背後実装は理由つきの失敗になる |
| `parts_are_built_in_declaration_order` | 渡す順に依らず、宣言の順に作る |

GL を除く公開の口の試験は次の 2 つ。

| 試験 | 確かめること |
| ---- | ------------ |
| `requests_outside_the_build_are_invalid` | 空の集合と `Dx12Compute` だけの指定は `InvalidCombination` |
| `default_descriptor_follows_the_build_set` | Apple 以外では GL を外した既定の記述子で、ビルドの集合との積が空なら `InvalidCombination`、ほかは `DeviceUnavailable` |

## 束ねた列挙と選択（5/8）

列挙は、束ねた部品を宣言の順に 1 回ずつ呼び、1 つの列にする。背後実装の中は部品が返す順で、`SyncInstance::enumerate_adapters` が返す列と選択の候補は同じ順になる。

| 場合 | `enumerate_adapters` の戻り値 |
| ---- | ----------------------------- |
| 失敗が無い | `Ok`。`errors` は空 |
| 一部の部品が失敗 | `Ok`。残りの adapter と、失敗した背後実装の種類と `DeviceUnavailable` の理由 |
| 全部の部品が失敗 | `DeviceUnavailable`（`no adapters could be enumerated (Metal: <理由>; Vulkan: <理由>)`） |
| adapter が 0 件 | 空の列の `Ok` |

`errors` に入るのは列挙の失敗だけで、作成の失敗は `backend_errors` が返す。
部品の警告は失敗に数えず、その背後実装の種類を出どころとする `Warning` として `messages` に載る。

選択（`request_adapter_then`・`SyncInstance::request_adapter`）は、次の順に候補を絞り、残った先頭を返す。

| 段 | 絞り方 | 候補が残らないときの句 |
| -- | ------ | ---------------------- |
| 1 | 列挙の結果の全部 | `no adapters found` |
| 2 | `force_fallback_adapter` なら種別 `Cpu` だけ | `no fallback adapter` |
| 3 | `compatible_surface`（`NoSurface` は値を作れないので、この instance では当たらない） | `no adapter compatible with the surface` |
| 4 | `feature_level_support` が `Supported` | `no adapter supporting the feature level` |
| 5 | 候補が 2 つ以上で `power_preference` が `None` でないときだけ、部品が合うと答えるもの | `no adapter matching the power preference` |

CUDA の adapter は性能の高低を見分ける手段が無く、`HighPerformance` では合うものと数えるので選ばれうる。

失敗はすべて `DeviceUnavailable` で、束ねた背後実装が 1 つなら `<句> (backend Metal)`、2 つ以上なら `<句> (backends Metal, Vulkan)`。
列挙に失敗した背後実装があるときは、後ろに `; Vulkan: <理由>` を列挙の順で並べる。

返す adapter の情報は部品の値と同じ。能力の問合せと device の作成は次の節に記す。

| 試験 | 確かめること |
| ---- | ------------ |
| `enumeration_follows_the_declaration_order_and_keeps_each_part_order`（`sync-request`） | 渡す順に依らず宣言の順で、部品の中は返した順 |
| `default_options_pick_the_first` | 条件を指定しないと先頭 |
| `partial_enumeration_failure_returns_the_rest_and_the_reason`（`sync-request`） | 残りの adapter と失敗の 1 件。作成の失敗は混ざらない |
| `total_enumeration_failure_reports_every_reason`（`sync-request`） | 理由が並ぶ `DeviceUnavailable` |
| `zero_adapters_is_an_empty_list`（`sync-request`） | 0 件は空の列 |
| `bundled_tests::the_reason_of_an_unlisted_adapter_is_a_warning`（`backend-gl`・`sync-request`） | GL の部品の警告が `messages` に載り、`errors` は空 |
| `each_stage_reports_its_own_miss_and_phrase` | 段ごとの句 |
| `each_stage_has_its_own_single_backend_failure` | 背後実装が 1 つのときの段ごとの失敗の値 |
| `fallback_and_surface_stages_keep_the_matching_candidates` | 種別 `Cpu` と表示先に合う候補だけが残り、その先頭が選ばれる |
| `preference_applies_only_to_two_or_more_candidates` | 好み 3 値・候補 0〜2・部品の答えの組と、問合せの回数 |
| `earlier_stages_win_over_later_ones` | 先の段の句になる。1 つに絞れたら好みを問わない |
| `a_cuda_adapter_that_fits_high_performance_can_be_picked` | `HighPerformance` に合うと答える CUDA の adapter が選ばれる |
| `failure_text_names_the_bundled_backends_and_enumeration_reasons` | 失敗の文字列の全文 |
| `callback_and_sync_forms_return_the_same_value`（`sync-request`） | コールバックは 1 回で、その場で返す形と同じ値 |
| `strict_compliance_flag_does_not_change_the_selection` | 旗 `STRICT_WEBGPU_COMPLIANCE` の有無で選択が同じ |
| `adapter_forwards_every_query_once` | 旗が空なら 10 の問合せが部品の答えのままで、部品へ 1 回ずつ届く |

## adapter からの device の作成（6/8）

`request_device_then` と `SyncAdapter::request_device` は同じ順で照らし、同じ値を返す。コールバックは戻る前に 1 回実行する。

| 順 | 照らすこと | 外れたときの戻り値 |
| -- | ---------- | ------------------ |
| 1 | `req.backend` が adapter の `info().backend` と同じ | `InvalidCombination`（`Metal adapter cannot serve backend Vulkan`）。部品は呼ばず、消費もしない |
| 1 の後 | `shader_log` の 2 欄のどちらかを既定から変えた記述子では、ログを受け取れる adapter | `Unsupported`（[shader-log-request](shader-log-request.md)）。部品は呼ばず、消費もしない |
| 2 | adapter の値が消費済みでも、別の作成の最中でもない | `InvalidArgument`（`request_device: adapter is already consumed`）。部品は呼ばない |
| 3 | 部品の device の作成が成功する | 部品の失敗の値そのまま。呼び直せる |

成功すると adapter の値は消費済みになる。消費の印は値ごとで、`request_adapter` を呼び直して得た別の値からは作れる。

部品には、要求の `DeviceRequest` と、記述子の `flags`・`memory_budget_thresholds`・`shader_log` を渡す。`flags` は、部品の作成にも device の作成にも `InstanceFlags::effective` を当てた値（`GPU_BASED_VALIDATION` があれば `VALIDATION` も立つ）を渡す。返す device は部品を共有所有で持ち、instance と adapter の値を破棄した後も使える。

adapter の能力の問合せには、記述子の `flags` を `StrictFeatureGate`（`fandhe_silicon_core::strict_gate`）で当てる。

| 問合せ | `STRICT_WEBGPU_COMPLIANCE` |
| ------ | -------------------------- |
| `query`・`query_ex`・`query_list`・`query_entries` | 絞る対象の機能 ID は非対応になる |
| `limits`・`texture_format_features`・`query_value`・`tile_entries`・`query_sync_combination`・`instance_flags_supported` | 部品の値のまま |

作った device には `flags` を持たせる（`fandhe_silicon_core::scoped_device`）。`STRICT_WEBGPU_COMPLIANCE` があると、次の操作と値を、部品の device を呼ばずに `Unsupported`（`op` は操作の名前、`backend` は device の背後実装）で拒む。旗が無ければ部品が返した device をそのまま返す。

| 操作・値 | 機能 ID |
| -------- | ------- |
| `Device::external_interop`（口が `None` になる）・`submit_exportable` の `exportable` が真の呼び出し・`BufferUsage::EXPORTABLE`・`EXPORTABLE_DMA_BUF` の確保 | `cap:EXTERNAL_INTEROP` |
| `Wgsl`・`WgslWithOptions` のほかの `PipelineInput` を渡す生成・検査・鍵の操作（`pipeline_cache_key` は `None`、`accepted_pipeline_inputs` からは除く） | `feature:PASSTHROUGH_SHADERS` |
| `PipelineCacheOps::create_cache`・`pipeline_cache_data` と、入れ物を渡した `ComputeOps::create_pipeline_reported` | `feature:PIPELINE_CACHE` |
| `BufferUsage::BLAS_INPUT`・`TLAS_INPUT` の確保 | `feature:EXPERIMENTAL_RAY_QUERY` |
| `BufferUsage::MAP_READ` に `UPLOAD` のほかの用途を付けた確保・`BufferUsage::MAP_WRITE` に `DOWNLOAD` のほかの用途を付けた確保 | `feature:MAPPABLE_PRIMARY_BUFFERS` |
| `QuerySetOps::write_timestamp` | `feature:TIMESTAMP_QUERY_INSIDE_ENCODERS` |
| `GraphicsOps::write_timestamp` | `feature:TIMESTAMP_QUERY_INSIDE_PASSES` |
| `pipeline_compile_info` | `cap:PIPELINE_COMPILE_INFO` |
| `pipeline_occupancy` | `cap:PIPELINE_OCCUPANCY` |
| `ComputeOps::create_pipeline_with_group_memory` | `cap:DYNAMIC_SHARED_MEMORY_OPT_IN` |
| `Enabled` を渡した `ComputeOps::create_pipeline_with_validation`・`create_pipeline_checked_with_validation`（feature `shader-validation`） | `cap:PIPELINE_SHADER_VALIDATION` |
| cluster の大きさを指定した `CommandQueue::dispatch_with_attributes` | `cap:WORKGROUP_CLUSTER` |
| 協調起動を指定した `CommandQueue::dispatch_with_attributes` | `cap:COOPERATIVE_LAUNCH` |
| `CommandQueue::begin_capture` | `cap:CAPTURE_REGION` |
| `Device::start_capture` | `cap:CAPTURE_DEVICE` |
| `MemoryOps::allocate_placed`・`is_write_combined`・`prefetch_buffer`・`advise_buffer`・`discard_buffer`・`discard_and_prefetch_buffer` | `cap:MEMORY_PLACEMENT` |
| `MemoryOps::create_heap`・`place_buffer`・`heap_max_available`・`heap_purgeable_state`・`buffer_requirements`・`dedicated_requirement` | `cap:MEMORY_HEAP` |

拒むかは、能力の問合せの絞りと同じ判定で決まる。操作の試験は `crates/core/tests/scoped_device_strict.rs`。

列挙と選択の結果は旗で変わらない。

| 試験 | 確かめること |
| ---- | ------------ |
| `backend_mismatch_is_rejected_before_the_part_and_does_not_consume` | 食い違いは部品を呼ばずに拒み、後の作成は成功する |
| `second_creation_is_rejected_without_calling_the_part` | 2 回目は拒み、別の adapter の値からは作れる |
| `part_failure_is_returned_as_is_and_allows_retry` | 部品の失敗の値がそのまま返り、呼び直せる |
| `concurrent_creations_make_only_one_device` | 作成の最中の別のスレッドの呼び出しは拒み、部品の作成は 1 回 |
| `gpu_based_validation_reaches_the_part_with_validation` | `GPU_BASED_VALIDATION` を含む記述子では、部品の作成と device の作成の両方に `VALIDATION` も届く。含まなければ旗は変わらない |
| `flags_and_thresholds_reach_the_part` | 選択した adapter から、旗と閾値が部品に届く |
| `flags_and_thresholds_reach_the_part_from_an_enumerated_adapter`（`sync-request`） | 列挙した adapter からも同じ値が届く |
| `strict_compliance_flag_narrows_the_adapter_queries` | 旗の有無で、許可の集合の外の機能 ID の答えだけが変わる |
| `strict_compliance_flag_reaches_the_operations_of_the_device` | 旗つきなら WebGPU に無い用途の確保を部品の device を呼ばずに拒み、旗なしなら部品の device がそのまま返る |
| `device_outlives_the_instance_and_the_adapter_and_drops_before_the_part` | instance と adapter を先に落としても device が使え、部品の破棄は device の破棄の後 |
| `device_callback_is_called_once_before_returning` | 食い違い・部品の失敗・成功・消費済みのどれでも、コールバックは戻る前に 1 回 |
| `sync_device_creation_returns_the_callback_values`（`sync-request`） | その場で返す形が、コールバックと同じ値の列を返す |

## 記述子を受ける request（7/8）

`request_with` は `InstanceDescriptor` と `DeviceRequest` を受け、`req.backend` の背後実装だけで device を 1 つ作る（feature `sync-request` の裏）。

| 順 | 照らすこと | 外れたときの戻り値 |
| -- | ---------- | ------------------ |
| 1 | `req.backend` が記述子の `backends` にある | `InvalidCombination`（`backend Metal is not included in the descriptor`）。部品は作らない |
| 2 | `req.backend` がビルドの集合にある | `InvalidCombination`（`backend Metal is not included in this build`）。部品は作らない |
| 2 の後 | `shader_log` を受けられる | `InvalidArgument` か `Unsupported`（[shader-log-request](shader-log-request.md)）。部品は作らない |
| 3 | 名指した背後実装の部品を作れる（ほかの部品は作らない） | `DeviceUnavailable`（`no backend could be created (Metal: <理由>)`） |
| 4 | 列挙に adapter がある | `DeviceUnavailable`（`no adapters found (backend Metal)`。列挙の失敗は後ろに `; Metal: <理由>`） |
| 5 | 列挙の先頭の adapter で device を作れる | adapter からの device の作成（6/8）と同じ値 |

先頭の adapter には、選択の条件（段階・好みなど）を当てない。
記述子の `flags`・`memory_budget_thresholds`・`shader_log` は部品に届く。
`request_with` が渡す部品の表は `new` と同じ。GL のほかを名指すと、順 1・2 と `shader_log` の照らしを通った後に `DeviceUnavailable`（理由は `adapter enumeration is not provided`）を返す。

単体の試験は模擬の部品を使い、すべて `sync-request` の裏にある。

| 試験 | 確かめること |
| ---- | ------------ |
| `named_backend_failure_reports_the_reason_and_builds_no_other_part` | 名指しの作成の失敗と部品の無い場合の理由。ほかの部品は作らない |
| `named_backend_outside_the_descriptor_is_rejected` | 記述子に無い名指しは部品を作らずに拒む |
| `named_backend_outside_the_build_is_rejected` | ビルドの集合に無い名指しは部品を作らずに拒む |
| `named_backend_without_adapters_or_with_a_failed_listing_is_unavailable` | 0 件と列挙の失敗の文字列 |
| `request_uses_the_first_adapter_and_passes_flags_and_thresholds` | 先頭の adapter だけを使い、旗と閾値が届く。作成の失敗の値はそのまま |
| `adapter_of_another_backend_from_the_named_part_is_rejected` | 部品が別の背後実装の adapter を返すと、device を作らずに拒む |
| `named_device_keeps_its_part_alive` | 戻った後も部品が残り、破棄は device の後 |

公開の口の試験は次の 2 つ（`sync-request`）と、[shader-log-request](shader-log-request.md) の 1 つ。

| 試験 | 確かめること |
| ---- | ------------ |
| `named_backend_outside_the_descriptor_is_invalid` | 全種類について、記述子に無い名指しは `InvalidCombination` |
| `named_backend_in_the_build_is_unavailable` | ビルドの集合の各種類（Apple 以外は GL を除く）の名指しは `DeviceUnavailable` |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test instance_descriptor
cargo test -p fandhe-silicon-core --test scoped_device_strict
cargo test -p fandhe-silicon-core --all-features --test scoped_device_strict
cargo test -p fandhe-silicon-core --features test-support --test instance_traits
cargo test -p fandhe-silicon-core --doc src/instance.rs
cargo test -p fandhe-silicon-core --features sync-request --doc src/instance.rs
cargo test -p fandhe-silicon-contract --lib instance::
cargo test -p fandhe-silicon-contract --features sync-request --lib instance::
cargo test -p fandhe-silicon-contract --test bundled_instance
cargo test -p fandhe-silicon-contract --features sync-request --test bundled_instance
cargo test -p fandhe-silicon-contract --doc src/instance.rs
cargo test -p fandhe-silicon-contract --features sync-request --doc src/instance.rs
make wasm-verify
```

## 完了の条件の確かめ（8/8）

この節は 7/8 のマージ時点の記録。今の形は「背後実装を束ねる instance の作成（4/8）」の節。

private spec 側の記録に従う（ポインタのみ）。
時点のコミットは `67278dfd14bbb7f9f8b6ad68ea4a431dda372df3`。手元の確かめは、このコミットそのままの作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/8〜7/8 の squash と PR | 各 squash に `git merge-base --is-ancestor <squash> <時点のコミット>` | 7 件とも終了コード 0（下の表） |
| 2 | 一部の失敗・全部の失敗・名指しの失敗・並びの試験 | 下の表の名前と、下のコマンドの出力を照らす | 表の名前がすべて `ok` |
| 3 | 実物のビルドの `BundledInstance::new` の戻り値 | 公開の試験 `default_descriptor_follows_the_build_set` | 下の記述のとおり |
| 4 | 品質ゲート | 各コマンドの終了コード | すべて 0（下の表） |
| 5 | 7/8 を含む main の push の CI | `gh run view 51423848061 --json status,conclusion,headSha,event,headBranch` | `completed`・`success`・`push`・`main`。headSha は 7/8 の squash と同じ |

| 段 | squash | PR |
| -- | ------ | -- |
| 1/8 | `c144a14c` | #22931 |
| 2/8 | `12841369` | #22937 |
| 3/8 | `1566333b` | #22944 |
| 4/8 | `0de3df46` | #22946 |
| 5/8 | `bbc33a51` | #22953 |
| 6/8 | `12df555a` | #22954 |
| 7/8 | `67278dfd` | #22956 |

場合と試験の対応。試験は `crates/contract/src/instance/tests.rs` にあり、「公開」は `crates/contract/tests/bundled_instance.rs` にある。

| 場合 | 試験 |
| ---- | ---- |
| 一部の失敗 | `partial_failure_keeps_the_others_and_records_the_reason`・`backend_without_a_part_is_reported`・`partial_enumeration_failure_returns_the_rest_and_the_reason` |
| 全部の失敗 | `total_failure_reports_every_reason_in_order`・`total_enumeration_failure_reports_every_reason` |
| 名指しの失敗 | `named_backend_failure_reports_the_reason_and_builds_no_other_part`・`named_backend_outside_the_descriptor_is_rejected`・`named_backend_outside_the_build_is_rejected`・`named_backend_without_adapters_or_with_a_failed_listing_is_unavailable`。公開は `named_backend_outside_the_descriptor_is_invalid`・`named_backend_in_the_build_is_unavailable` |
| 並び | `parts_are_built_in_declaration_order`・`enumeration_follows_the_declaration_order_and_keeps_each_part_order` |

時点のコミットの `BundledInstance::new` は部品を 1 つも渡さない（`from_parts(descriptor, enabled_backends(), &[])`）。
記述子の `backends` とビルドの集合の積が空でなければ `DeviceUnavailable`、空なら `InvalidCombination` を返す。
公開の試験 `default_descriptor_follows_the_build_set` は、既定の feature では集合が空の側を通り、`backend-vulkan,backend-cuda` を付けた実行ではもう一方の側を通る。

試験を引き直すコマンドと結果は次のとおり。

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-contract --features sync-request --lib instance::` | 38 passed・0 failed |
| `cargo test -p fandhe-silicon-contract --test bundled_instance` | 2 passed・0 failed |
| `cargo test -p fandhe-silicon-contract --features backend-vulkan,backend-cuda --test bundled_instance` | 4 passed・0 failed |

品質ゲートは次のとおりで、終了コードはすべて 0。

| コマンド | 出力の件数 |
| -------- | ---------- |
| `make verify` | 8175 passed・0 failed・679 ignored |
| `make build-profiles` | 29584 passed・0 failed・1503 ignored |
| `make doctest-error-code-check` | 2987 passed・0 failed |

件数を控えていないコマンドは次のとおり。

- `make check`・`make deny`・`make deps-check`・`make profile-test-count-check`
- `make public-api-check`・`make public-name-check`・`make public-api-webgpu-check`・`make public-api-sdk-check`
- `make wasm-backend-check`・`make wasm-verify`

次の 6 組は、`cargo clippy --all-targets -- -D warnings` と `cargo test` に各行の `-p` と `--features` を付けて流し、いずれも終了コード 0。

| package | feature の指定 | `cargo test` の件数 |
| ------- | -------------- | ------------------- |
| `fandhe-silicon-core` | なし | 2114 passed・0 failed |
| `fandhe-silicon-core` | `sync-request` | 2117 passed・0 failed |
| `fandhe-silicon-core` | `fault-injection` | 2278 passed・0 failed |
| `fandhe-silicon-contract` | なし | 228 passed・0 failed |
| `fandhe-silicon-contract` | `sync-request` | 246 passed・0 failed |
| `fandhe-silicon-contract` | `fault-injection` | 234 passed・0 failed |
