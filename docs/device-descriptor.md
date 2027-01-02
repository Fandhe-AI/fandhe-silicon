# device の記述子（TASK-1422）の所在と本リポの現状

device の記述子の型・申告の検査・呼び出しの記録の所在と、本リポの現状の事実を置く。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1422。ポインタのみ）。
本書の事実は、本リポのコードと下の「確かめ方」のコマンドの出力から書いている。

## 所在

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/core/src/device_descriptor.rs` |
| 公開のパス | `fandhe_silicon_core::device_descriptor` |
| 公開の条件 | feature の条件なし（`crates/core/src/lib.rs`） |

## 記述子の型と値の検査（1/5）

`DeviceDescriptor` は `DeviceRequest` とは別の型で、`#[non_exhaustive]`。外の crate は `DeviceDescriptor::default()` から欄を書き換えて作る。

| 欄 | 型 | 既定 |
| -- | -- | ---- |
| `required_features` | `Vec<Requirement>`（機能と要る段階の組。並びの順に照らす） | 空 |
| `required_limits` | `Vec<(ValueKey, RequiredLimitValue)>`（値は `Integer`・`Extent`。小数は持たない） | 空 |
| `experimental_features` | `ExperimentalFeatures`（`disabled`・`enabled` で作り、`is_enabled` で読む） | 承諾なし |
| `memory_hints` | `MemoryHints`（`Performance`・`MemoryUsage`・`Manual { min_block_bytes, max_block_bytes }`） | `Performance` |
| `trace` | `Trace`（`Off`・`Directory(PathBuf)`） | `Off` |
| `pageable_device_memory` | `bool`（device のメモリを追い出してよいと頼むか。TASK-1826） | `false` |

`check_values` は能力の問合せを見ず、次の順で最初の誤りを `InvalidArgument` で返す。

| 順 | 誤り |
| -- | ---- |
| 1 | 承諾なしで、`feature:EXPERIMENTAL_` で始まる鍵を申告している |
| 2 | 要る段階が `S0`・`Unsupported` |
| 3 | `Manual` の下限が 0、または下限が上限より大きい |

`check_experimental_use` は、操作の要求の列に実験機能があり承諾が無いとき、最初のその要求の鍵を載せた `InvalidArgument` を返す。
`is_experimental_feature` は鍵の接頭辞だけを見る。

この module を呼ぶ背後実装の製品のコードは無い（`git grep -n device_descriptor -- crates/contract` が当たるのは `backend_cuda.rs` の試験の `use` の 1 件）。

## 対応するテスト

`crates/core/tests/device_descriptor_values.rs`（7 本）

| 名前 | 確かめること |
| ---- | ------------ |
| `the_default_declares_nothing_and_passes` | 既定の 6 つの欄と、検査を通ること |
| `declarations_keep_their_order_and_duplicates` | 申告の並びと重複を変えないこと |
| `every_level_is_accepted_or_rejected_by_one_rule` | 8 つの段階のうち `S1`〜`S6` だけが通る |
| `the_manual_range_needs_a_positive_minimum_not_above_the_maximum` | 境の値 25 組と、ほかの 2 値 |
| `experimental_keys_are_told_apart_by_their_prefix` | `FEATURE_QUERY_KEYS` の全部の鍵と、接頭辞の違う鍵 |
| `consent_decides_only_the_experimental_requirements` | 承諾の有無で変わるのは実験機能の要求だけ |
| `the_first_mistake_is_consent_then_level_then_range` | 照らす順 |

doctest は 11 本（うちコンパイルが通らないことを見るもの 5 本）。

## 申告を能力の問合せに当てる検査（2/5）

`DeviceDescriptor::check_requirements` は、`Capabilities` を満たす値を受け、機能の申告を並びの順に `query` で照らし、全部が満たされた後に上限の申告を並びの順に `query_value` で照らす。最後に、`pageable_device_memory` が `true` のときだけ `cap:PAGEABLE_DEVICE_MEMORY` を `query` で照らす。最初の 1 件で止め、後ろは問い合わせない。

| 場合 | 返す値 |
| ---- | ------ |
| 機能の段階が足りない（`S0`・`Unsupported` を含む） | `CapabilityInsufficient { feature, required, actual }` |
| 上限の値が足りない | `LimitInsufficient { limit, required, actual: Some(値) }` |
| `pageable_device_memory` が `true` で、`cap:PAGEABLE_DEVICE_MEMORY` が `S2` に届かない | `CapabilityInsufficient { feature, required: S2, actual }` |
| 上限の値が得られない（段階が `S0`・`Unsupported`） | `LimitInsufficient { limit, required, actual: None }` |
| 申告の値の形が違う・adapter の値が小数・`xlimit:subgroup_min_size` の申告 | `InvalidArgument` |

- 整列の最小の 6 つの鍵（`limit:min_uniform_buffer_offset_alignment`・`limit:min_storage_buffer_offset_alignment`・`xlimit:min_texture_to_buffer_copy_alignment`・`xlimit:min_intersection_function_buffer_alignment`・`xlimit:min_intersection_function_stride_alignment`・`xlimit:min_map_offset_alignment`）は、申告の値が adapter の値以上なら満たす。ほかの鍵は、申告の値が adapter の値以下なら満たす
- `LimitValue::Unlimited` は、どの申告も満たす。幅と高さの組は、幅・高さの順に照らし、`required`・`actual` に満たさない成分の値を載せる。同じ鍵が 2 度あれば、どちらも照らす
- `ContractError::LimitInsufficient` の失敗の種類は `Capability`、エラーの範囲の種類は `Validation`

`crates/core/tests/device_descriptor_requirements.rs`（12 本）

| 名前 | 確かめること |
| ---- | ------------ |
| `an_empty_descriptor_passes_without_asking` | 申告が無ければ問い合わせない |
| `every_pair_of_levels_follows_the_order_from_s1_to_s6` | 段階の 48 組と、`query` の値が変わらないこと |
| `every_listed_limit_is_compared_in_its_own_direction` | `LIMIT_VALUE_KEYS` と `XLIMIT_VALUE_KEYS` の全部の鍵の向き |
| `an_extent_is_compared_by_width_then_height` | 組の成分ごとの照らし |
| `a_limit_without_a_value_is_insufficient` | 値の無い問合せ 2 通りと、一覧に無い鍵 |
| `every_level_with_a_value_is_compared` | `S1`〜`S6` |
| `shapes_must_match_unless_the_limit_is_unlimited` | 値の形の 8 組 |
| `features_come_before_limits_and_the_first_failure_stops` | 照らす順と、止まる位置 |
| `a_device_behind_dyn_can_be_checked` | `&dyn Capabilities` |
| `pageable_memory_needs_a_queried_level_when_it_is_requested` | 8 つの段階のうち `S2`〜`S6` だけが通ることと、頼まなければ問い合わせないこと |
| `pageable_memory_is_checked_after_the_features_and_the_limits` | 機能・上限の申告の後に照らすこと |
| `listing_the_pageable_key_does_not_request_pageable_memory` | 鍵を `required_features` に入れても欄は変わらないこと |

## 呼び出しの記録の書き出し（3/5）

`crates/core/src/device_trace.rs`（`#[doc(hidden)]`。背後実装のための口）。`__backend_begin_trace` が記録を始め、`TraceRecording::__backend_record` が操作 1 つを 1 行で書く。

| 項目 | 事実 |
| ---- | ---- |
| `Trace::Off` | `Ok(None)`。ファイルを作らない |
| ファイル | 指定のディレクトリの中の `fandhe-silicon-trace-<番号>.txt`。番号は 1 から順に試し、すでにある名前は上書きせず次へ進む（9,999 まで） |
| 始められないとき | `DeviceUnavailable`。ディレクトリが無い・ディレクトリでない・作れない・書けない・番号が尽きた、の場合。文字列は、呼び出しが失敗した場合はその名前とエラーの `Debug`、ディレクトリでない・番号が尽きた場合は固定の文。パスは入らない |
| 1 行目 | `fandhe-silicon-trace 1`（形式の名前と版） |
| 2 行目から | `<操作の名前> <結果> <名前>=<数>...`。結果は `ok` か `ContractError` の値の名前 |
| 載らないもの | バッファの中身・エラーの説明の文字列・パス・ホストの情報（引数の型が `&'static str` と `u64` だけ） |
| 途中で書けなくなったとき | 操作の結果は変えない。それより後は書かず、`write_error` が最初の失敗の種類を返す |

`crates/core/tests/device_trace_file.rs`（6 本）が実際のファイルで、`device_trace.rs` の `mod tests`（3 本）が行の形と書き込みの失敗を確かめる。

## 操作の記録（4/5）

`crates/core/src/scoped_device.rs` の `__backend_scoped_with_trace` が、device を包む型に記録を付ける。`__backend_scoped` は記録なしで包む。

| 項目 | 事実 |
| ---- | ---- |
| 書く操作 | `Result` を返す操作の全部と、資源を作る・手放す `Result` を返さない操作（`download_async`・`free`・`destroy`・`release_residency_set`・`release_heap`・`create_encoder`・`destroy_texture`・`destroy_view`・`destroy_external_texture`・問合せの組の `destroy`・`destroy_offscreen_target`・`create_render_encoder`・`create_render_encoder_with_depth`）と、device の破棄 |
| 書かない操作 | 能力の問合せ・`poll` 系・`on_complete`・`gpu_timing` など、状態を読むだけの操作 |
| 操作の名前 | `<口>.<method>`（`memory.allocate`・`queue.submit`・`compute.create_pipeline`・`textures.create_texture`・`query_sets.write_timestamp`・`external_interop.import_memory`・`native_kernels.run`・`graphics.draw`・`device.destroy` など） |
| 欄 | 識別子・大きさ・オフセット・個数。同じ名前の欄は並べて繰り返す（束縛の `slot`・`buffer`・`offset`、投入の `encoder`・`wait`・`after`） |
| 欄にしないもの | 定数・`upload` のバイト列・シェーダーのソース・ラベル・小数の値・外部のハンドルの値・device の識別子の値 |
| 書く時点 | 中の device が答えた後、エラーの範囲への写しの後、報告の配送の前。`download_async` は結果が届いた時点で、呼び手の関数を呼ぶ前 |
| 拒否つきの描画の記録先 | 持っているエラーの値の名前を結果に書く |
| 記録が無いとき | 欄を組み立てない |

`begin_create_pipeline` が返した仕事の `run` は包みを通らず、行を書かない。

`crates/core/tests/device_trace_ops.rs`（28 本。表は主な 18 本）

| 名前 | 確かめること |
| ---- | ------------ |
| `every_operation_that_returns_a_result_writes_one_line` | 操作の表の全行の、成功と失敗の 1 行ずつと、名前が重ならないこと |
| `a_missing_port_is_written_as_unsupported` | 中の口が無くなった操作 |
| `only_operations_that_make_or_release_a_resource_write_among_the_others` | `Result` を返さない操作のうち書くもの |
| `the_numbers_of_a_line_come_from_the_arguments_and_the_result` | 9 つの操作の行の全文 |
| `a_checked_set_is_written_when_it_is_made_and_when_it_is_used` | `queue.check_bindings`・`queue.dispatch_prechecked` の行の全文 |
| `a_failed_download_is_written_with_the_value_the_callback_receives` | `download_async` の失敗 |
| `a_line_is_written_before_the_functions_of_the_caller_run` | 報告を受ける関数と `download_async` の呼び手の関数が呼ばれた時点で、行が書かれていること |
| `a_rejected_render_encoder_is_written_by_the_name_of_its_error` | 拒否つきの記録先 |
| `waiting_for_the_device_is_written` | `wait_device` |
| `a_recorded_wrapper_can_be_taken_off` | `__backend_unscoped` |
| `an_indirect_dispatch_is_written_with_its_arguments_buffer` | `queue.dispatch_indirect_ex` の行の全文 |
| `launch_attributes_are_written_only_when_they_are_given` | `queue.dispatch_with_attributes` の行の全文（起動の属性の欄は渡したときだけ） |
| `residency_operations_are_written_with_their_numbers` | 常駐の操作と、集合を付ける投入の行の全文 |
| `an_encoder_label_is_written_without_its_text` | `queue.set_encoder_label` の行の全文（名前は書かない） |
| `a_capture_is_written_without_its_destination` | `queue.begin_capture`・`device.start_capture` の行の全文（出力先は書かない） |
| `a_thread_grid_and_the_maximum_are_written_under_their_own_names` | `queue.dispatch_threads_ex`・`compute.pipeline_max_threads` の行の全文 |
| `options_are_written_only_when_they_are_given` | 指定を受ける dispatch と作成の行の全文（時刻の欄は指定したときだけ） |
| `the_identifiers_are_written_without_their_values` | `device.registry_entry_id`・`device.fingerprint` の行の全文（値は書かない） |

`scoped_device.rs` の `mod tests`（2 本）が、記録なしで欄を組み立てないことと、記録が止まっても操作の結果が変わらないことを確かめる。

## 記述子を受ける口と、記録の状態を読む口（TASK-1423）

どちらも `crates/core/src/device.rs` にあり、既定の中身を持つ。

```rust
// trait DeviceProvider（feature `sync-request`）
fn request_with_descriptor(req: DeviceRequest, descriptor: &DeviceDescriptor)
    -> Result<Box<dyn Device>, ContractError>;

// trait Device
fn trace_status(&self) -> TraceStatus;
```

`request_with_descriptor` の既定の中身は、次の順に照らす。

| 順 | 場合 | 返す値 |
| -- | ---- | ------ |
| 1 | `check_values` が誤りを返す | その `InvalidArgument` |
| 2 | 記述子が `DeviceDescriptor::default()` と等しい | `request(req)` の結果 |
| 3 | ほか | `Unsupported { op: "request(device descriptor)", backend }`（`backend` は要求の値。`request` は呼ばない） |

`TraceStatus` は `#[non_exhaustive]`。`trace_status` は読むだけで、記録の行を書かない。

| 値 | 場合 |
| -- | ---- |
| `NotRecording` | 記録していない（`Device` の既定） |
| `Recording` | 記録つきの包みで、書き込みが失敗していない |
| `Stopped(kind)` | 記録つきの包みで、書き込みが失敗した。`kind` は最初の失敗の種類。操作の結果は変わらない |

記録なしの包みと、検査の層（`ValidationLayer`）・共有の device の包みは、中の device の値を返す。

| 確かめること | 試験 | 場所 |
| ------------ | ---- | ---- |
| 既定の記述子は `request` と同じ結果 | `the_default_descriptor_gives_the_same_result_as_request` | `crates/core/tests/device_trait_shape.rs` |
| 既定でない記述子は `Unsupported` | `a_non_default_descriptor_is_unsupported_by_default` | 同上 |
| 値の誤りが先に返る | `a_value_error_of_the_descriptor_is_returned_before_anything_else` | 同上 |
| 上書きしない device は `NotRecording` | `default_trace_status_is_not_recording` | 同上 |
| 記録つきの包みは `Recording` で、行を増やさない | `the_trace_status_of_a_recorded_wrapper_is_read_without_writing_a_line` | `crates/core/tests/device_trace_ops.rs` |
| 記録が止まっても操作の結果が変わらない | `a_stopped_recording_does_not_change_the_results` | `crates/core/src/scoped_device.rs` の `mod tests` |
| 包みが中の値を返す | `values_are_returned_unchanged`・`identity_and_capability_values_are_unchanged`・`the_trace_status_comes_from_the_inner_device` | `scoped_device_forward.rs`・`validation_layer_forward.rs`・`crates/contract/src/shared_device.rs` |

```sh
cargo test -p fandhe-silicon-core --features sync-request --test device_trait_shape
cargo test -p fandhe-silicon-core --all-features --test device_trace_ops --test scoped_device_forward --test validation_layer_forward
cargo test -p fandhe-silicon-core --features test-support --lib scoped_device
cargo test -p fandhe-silicon-contract --all-features --lib shared_device
```

## 完了の条件の確かめ（5/5）

TASK-1422 の 1/5（`1c87f731`）・2/5（`46adb51c`）・3/5（`065e9406`）・4/5（`211a2154`）が足した型・関数・試験を、base `211a21541c0993720bca4ce9706c235d01e58642` で引いた出力を置く。

### 型・関数・試験の所在

宣言は次の 3 つのコマンドで引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。

```sh
git grep -nE '^ *(pub )?(fn|struct|enum) (DeviceDescriptor|RequiredLimitValue|ExperimentalFeatures|MemoryHints|Trace|check_values|check_requirements|check_experimental_use|__backend_begin_trace|__backend_record|write_error|__backend_scoped_with_trace)\b' <base> -- crates/core/src/device_descriptor.rs crates/core/src/device_trace.rs crates/core/src/scoped_device.rs
git grep -nE '^ +LimitInsufficient \{' <base> -- crates/core/src/error.rs
git grep -nE 'pub mod (device_descriptor|device_trace|scoped_device)' <base> -- crates/core/src/lib.rs
```

```text
crates/core/src/device_descriptor.rs:72:pub struct DeviceDescriptor {
crates/core/src/device_descriptor.rs:105:    pub fn check_values(&self) -> Result<(), ContractError> {
crates/core/src/device_descriptor.rs:198:    pub fn check_requirements<C: Capabilities + ?Sized>(
crates/core/src/device_descriptor.rs:297:pub enum RequiredLimitValue {
crates/core/src/device_descriptor.rs:324:pub struct ExperimentalFeatures {
crates/core/src/device_descriptor.rs:360:pub enum MemoryHints {
crates/core/src/device_descriptor.rs:387:pub enum Trace {
crates/core/src/device_descriptor.rs:433:pub fn check_experimental_use(
crates/core/src/device_trace.rs:59:pub fn __backend_begin_trace(trace: &Trace) -> Result<Option<TraceRecording>, ContractError> {
crates/core/src/device_trace.rs:101:    pub fn __backend_record(
crates/core/src/device_trace.rs:112:    pub fn write_error(&self) -> Option<ErrorKind> {
crates/core/src/scoped_device.rs:48:pub fn __backend_scoped_with_trace(
crates/core/src/error.rs:125:    LimitInsufficient {
crates/core/src/lib.rs:80:pub mod device_descriptor;
crates/core/src/lib.rs:176:pub mod scoped_device;
crates/core/src/lib.rs:179:pub mod device_trace;
```

試験の名前は、`git show <base>:<ファイル>` の出力から `#[test]` の付いた関数の行を抜いた。試験の補助の関数は載せていない。

```text
crates/core/tests/device_descriptor_values.rs:39:fn the_default_declares_nothing_and_passes() {
crates/core/tests/device_descriptor_values.rs:50:fn declarations_keep_their_order_and_duplicates() {
crates/core/tests/device_descriptor_values.rs:70:fn every_level_is_accepted_or_rejected_by_one_rule() {
crates/core/tests/device_descriptor_values.rs:83:fn the_manual_range_needs_a_positive_minimum_not_above_the_maximum() {
crates/core/tests/device_descriptor_values.rs:107:fn experimental_keys_are_told_apart_by_their_prefix() {
crates/core/tests/device_descriptor_values.rs:129:fn consent_decides_only_the_experimental_requirements() {
crates/core/tests/device_descriptor_values.rs:161:fn the_first_mistake_is_consent_then_level_then_range() {
crates/core/tests/device_descriptor_requirements.rs:99:fn an_empty_descriptor_passes_without_asking() {
crates/core/tests/device_descriptor_requirements.rs:109:fn every_pair_of_levels_follows_the_order_from_s1_to_s6() {
crates/core/tests/device_descriptor_requirements.rs:136:fn every_listed_limit_is_compared_in_its_own_direction() {
crates/core/tests/device_descriptor_requirements.rs:171:fn an_extent_is_compared_by_width_then_height() {
crates/core/tests/device_descriptor_requirements.rs:193:fn a_limit_without_a_value_is_insufficient() {
crates/core/tests/device_descriptor_requirements.rs:224:fn every_level_with_a_value_is_compared() {
crates/core/tests/device_descriptor_requirements.rs:243:fn shapes_must_match_unless_the_limit_is_unlimited() {
crates/core/tests/device_descriptor_requirements.rs:277:fn features_come_before_limits_and_the_first_failure_stops() {
crates/core/tests/device_descriptor_requirements.rs:312:fn a_device_behind_dyn_can_be_checked() {
crates/core/tests/device_trace_file.rs:49:fn off_begins_nothing() {
crates/core/tests/device_trace_file.rs:54:fn a_recording_has_the_header_and_one_line_per_operation() {
crates/core/tests/device_trace_file.rs:72:fn an_existing_file_is_kept_and_the_next_number_is_used() {
crates/core/tests/device_trace_file.rs:91:fn a_missing_directory_a_file_and_an_empty_path_are_refused_without_a_path() {
crates/core/tests/device_trace_file.rs:110:fn nothing_is_created_when_the_numbers_run_out() {
crates/core/tests/device_trace_file.rs:127:fn lines_from_several_threads_are_not_mixed() {
crates/core/tests/device_trace_ops.rs:100:fn every_operation_that_returns_a_result_writes_one_line() {
crates/core/tests/device_trace_ops.rs:119:fn a_missing_port_is_written_as_unsupported() {
crates/core/tests/device_trace_ops.rs:132:fn only_operations_that_make_or_release_a_resource_write_among_the_others() {
crates/core/tests/device_trace_ops.rs:151:fn the_numbers_of_a_line_come_from_the_arguments_and_the_result() {
crates/core/tests/device_trace_ops.rs:210:fn a_failed_download_is_written_with_the_value_the_callback_receives() {
crates/core/tests/device_trace_ops.rs:238:fn a_line_is_written_before_the_functions_of_the_caller_run() {
crates/core/tests/device_trace_ops.rs:280:fn a_rejected_render_encoder_is_written_by_the_name_of_its_error() {
crates/core/tests/device_trace_ops.rs:306:fn waiting_for_the_device_is_written() {
crates/core/tests/device_trace_ops.rs:318:fn a_recorded_wrapper_can_be_taken_off() {
```

### 確かめたことと試験の対応

| 確かめたこと | 試験 |
| ------------ | ---- |
| 機能の申告の照らし | `every_pair_of_levels_follows_the_order_from_s1_to_s6`・`features_come_before_limits_and_the_first_failure_stops` |
| 上限の申告の照らし | `every_listed_limit_is_compared_in_its_own_direction`・`an_extent_is_compared_by_width_then_height`・`a_limit_without_a_value_is_insufficient`・`every_level_with_a_value_is_compared`・`shapes_must_match_unless_the_limit_is_unlimited` |
| 実験機能の承諾 | `experimental_keys_are_told_apart_by_their_prefix`・`consent_decides_only_the_experimental_requirements`・`the_first_mistake_is_consent_then_level_then_range` |
| 記録なし | `off_begins_nothing` |
| 記録の書き出しと、始められないとき | `a_recording_has_the_header_and_one_line_per_operation`・`an_existing_file_is_kept_and_the_next_number_is_used`・`every_operation_that_returns_a_result_writes_one_line`・`a_missing_directory_a_file_and_an_empty_path_are_refused_without_a_path`・`nothing_is_created_when_the_numbers_run_out` |

### 試験の結果

`cargo test -p fandhe-silicon-core --all-features` のうち、上の 4 ファイルの `test result` の行。

| ファイル | 結果 |
| -------- | ---- |
| `crates/core/tests/device_descriptor_values.rs` | `test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| `crates/core/tests/device_descriptor_requirements.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| `crates/core/tests/device_trace_file.rs` | `test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.12s` |
| `crates/core/tests/device_trace_ops.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/device_descriptor.rs` | 0 |
| `crates/core/src/device_trace.rs` | 0 |
| `crates/core/src/scoped_device.rs` | 0 |
| `crates/core/tests/device_descriptor_values.rs` | 0 |
| `crates/core/tests/device_descriptor_requirements.rs` | 0 |
| `crates/core/tests/device_trace_file.rs` | 0 |
| `crates/core/tests/device_trace_ops.rs` | 0 |

### 依存と unsafe の差

4 つの squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 1/5 | `1c87f731` | 0 | 0 | 0 | 0 |
| 2/5 | `46adb51c` | 0 | 0 | 0 | 0 |
| 3/5 | `065e9406` | 0 | 0 | 0 | 0 |
| 4/5 | `211a2154` | 0 | 0 | 0 | 0 |

### CI の run

4/5 のマージ（`211a21541c0993720bca4ce9706c235d01e58642`）を祖先に持つ main の push の run は `51191465069`（head は `211a21541c0993720bca4ce9706c235d01e58642`）、結論は `success`。

### 背後実装からの呼び出し

記述子と記録を呼ぶ背後実装のコードは無い（`git grep -nE 'device_descriptor|device_trace|__backend_scoped_with_trace' <base> -- crates/contract | wc -l` が 0）。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test device_descriptor_values
cargo test -p fandhe-silicon-core --test device_descriptor_requirements
cargo test -p fandhe-silicon-core --test device_trace_file
cargo test -p fandhe-silicon-core --lib device_trace
cargo test -p fandhe-silicon-core --all-features --test device_trace_ops
cargo test -p fandhe-silicon-core --features test-support --lib scoped_device
cargo test -p fandhe-silicon-core --doc device_descriptor
```

## 今の値の補い（base c0bb6723）

`shapes_must_match_unless_the_limit_is_unlimited` の値の形は 10 組。足した 2 組は adapter の値が `LimitValue::ArrayLayout` のもの（申告が整数と、幅と高さの組。どちらも `InvalidArgument`。[limit-value-keys](limit-value-keys.md)）。
