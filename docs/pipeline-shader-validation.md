# パイプラインごとのシェーダーの検証の指定（TASK-1570）

パイプラインを作るときにシェーダーの検証を指定する口の、所在・返し・試験・確かめ方を置く。
feature `shader-validation`（テスト・診断専用。既定は無効）のビルドにある。

## 所在・口・値

| もの | 所在 |
| ---- | ---- |
| 指定の型 `PipelineShaderValidation` | `crates/core/src/execution/pipeline_shader_validation.rs` |
| 口 `ComputeOps::create_pipeline_with_validation`・`create_pipeline_checked_with_validation` | `crates/core/src/execution/compute.rs` |
| 鍵 `cap:PIPELINE_SHADER_VALIDATION` | `crates/core/src/debug_capability_key.rs` |
| Metal の作成と報告の読み取り | `crates/contract/src/backend_metal/imp/pipeline_validation.rs`・`pipeline_validation_report.rs` |
| 報告の判定と説明の組み立て | `crates/contract/src/backend_metal/validation_report.rs` |
| Vulkan・CUDA の断り | `crates/contract/src/no_pipeline_shader_validation.rs` |

- 値は `Default`（既定）と `Enabled`。型は `#[non_exhaustive]`
- 口の既定の本体は、`Default` なら指定の無い作成を 1 回呼び、結果を値のまま返す。`Enabled` は `UnsupportedExtensionDefault { op }` で、指定の無い作成へは落とさない
- feature が無いと型も口も無い。contract の同名の feature は core の feature へ転送する（定義の扱いは [contract-feature-check](contract-feature-check.md)）

## 包む型

| 型 | 動き |
| -- | ---- |
| `ScopedDevice` | 引数を変えずに、中の device の同じ口を呼ぶ |
| `ScopedDevice`（`STRICT_WEBGPU_COMPLIANCE` の旗あり） | `Enabled` は中へ届かず `Unsupported`。`Default` も、指定の無い作成と同じく WGSL でない入力は `Unsupported`（機能 ID は [instance-adapter](instance-adapter.md)） |
| 検証の層（`ValidationLayer`） | 指定を中の口へそのまま渡す |
| 呼び出しの記録 | 指定の有無が載り、ソースとエントリポイント名は載らない |
| 試験用の device | `Default` だけ通る |

## 鍵の値

開いた device の `cap:PIPELINE_SHADER_VALIDATION` の値。

| 背後実装 | 値 |
| -------- | -- |
| Metal | Apple の GPU family の世代 6 以上かつ macOS 15 以降で、device を開くときに試しに作ったパイプラインが有効と読み戻せれば `S2`。そうでなければ `Unsupported`（`NotSupported`）。能力の捕捉に失敗した device は `S0` |
| Metal（feature なし） | `NATIVE_PORT_NOT_BUILT` と同じ値 |
| Vulkan | `Unsupported`（`NotSupported`） |
| CUDA | `Unsupported`（`NoApi`） |

- Metal で `S2` になるには、利用する側がプロセスの開始の前に検証の環境変数を付ける。基盤は環境変数を読まず、書かない
- 変数の名前ごとの意味と試しの作成は [debug-labels](debug-labels.md) の「鍵」

## 作成の返し

| 背後実装 | `Default` | `Enabled` |
| -------- | --------- | --------- |
| Metal | 指定の無い作成と同じ | ロストなら `DeviceLost`。鍵が `S2` でなければ `Unsupported { op, backend }`。作った後にパイプラインの状態の値を 1 回読み戻し、有効でなければ handle を返さず `BackendFailure` |
| Vulkan・CUDA | 指定の無い作成と同じ | 入力を見る前に、ロストなら `DeviceLost`、そうでなければ `Unsupported { op, backend }` |

- Metal の `Enabled` の作成は、binary archive と pipeline cache を使わない

## 報告のあった投入の返し（Metal）

`Enabled` で作ったパイプラインを使う投入にだけ当たる。

| 口・場面 | 返し |
| -------- | ---- |
| 報告を確かめるまでの `poll_ex` など | 未完了（`Pending`） |
| `wait_blocking` | `ValidationFailed` |
| `poll`・`on_complete` | `Lost` |
| `poll_ex` | `RuntimeError` |
| バッファの読み戻し | 内容を渡さず、失敗を返す |
| 後ろに積んだ投入 | 失敗を引き継ぐ |
| 開いている検証の範囲 | 返した値が写る |
| 検証の受け口 | 渡らない |

`wait_blocking` の待ちは 2 つに分かれる。

- 期限つき: 報告を確かめる前に期限が来れば `Timeout`
- 期限なし: 完了の後、通知の結果を待つ列ごとに最大 10 秒待つ。来なければ、報告を読めなかったという説明の `ValidationFailed`

ほかの事実は次のとおり。

- 範囲の中だけを触る投入と、指定の無いパイプラインの投入は通る
- dispatch を含む投入が通るのは、契約の crate の単体試験のビルドだけ。上の表を device で確かめる試験は crate の中にある
- 説明の中身・件数の上限・通知の仕組みは [debug-labels](debug-labels.md)、`on_complete` への影響は [metal-device-request-supplements](metal-device-request-supplements.md)

## 試験

device の列の「要」は、`#[ignore]` 付きで対応する device が要る試験。

### core（`crates/core/tests/`）

| 試験 | 確かめること | device |
| ---- | ------------ | ------ |
| `pipeline_shader_validation` の `the_default_value_is_default` | 既定の値 | 不要 |
| 同 `default_validation_calls_the_existing_creation_once` | 既定の本体の `Default` | 不要 |
| 同 `enabled_validation_is_an_extension_default_on_a_type_that_does_not_override`・`enabled_validation_does_not_fall_back_to_a_plain_pipeline` | 既定の本体の `Enabled` | 不要 |
| `scoped_device_forward` の `the_validation_creations_reach_the_inner_device_with_their_arguments` | 引数がそのまま届く | 不要 |
| `scoped_device_strict` の `strict_gates_the_enabled_shader_validation` | 旗の有無による返し | 不要 |
| `validation_layer_forward` の `an_enabled_shader_validation_reaches_the_inner_port` | 検証の層の転送 | 不要 |
| `device_trace_ops` の `creations_with_a_shader_validation_are_written_without_the_source` | 記録の行 | 不要 |
| `stub_device_dispatch_checked` の `shader_validation_is_refused_only_when_enabled` | 試験用の device の返し | 不要 |

### feature の区切り（`crates/contract`）

| 試験 | 確かめること | device |
| ---- | ------------ | ------ |
| `src/cfg_gate_doctest.rs` の `ShaderValidationGate` の doctest | feature が無いと型と口が無い | 不要 |
| `feature_gate_enabled` の `shader_validation_gate_is_visible` | feature があると型と口がある | 不要 |
| `feature_default_scope` | 既定と本番の組に入らない | 不要 |

### 鍵と作成（`crates/contract`）

| 試験 | 確かめること | device |
| ---- | ------------ | ------ |
| `backend_metal` の `the_validation_key_needs_apple6_and_msl_3_2`・`the_device_value_needs_both_the_rule_and_the_probe` | 鍵の値と作成の前の照らし | 不要 |
| `backend_metal` の `a_state_that_does_not_read_back_enabled_is_rejected` | パイプラインの状態の値の読み戻しが有効でなければ断る | 不要 |
| `backend_metal` の `the_validation_key_is_unsupported_without_the_feature` | feature の無いビルドの鍵 | 不要 |
| `backend_vulkan` の `the_shader_validation_key_is_unsupported_outside_every_table` | Vulkan の鍵 | 不要 |
| `backend_cuda` の `the_shader_validation_key_answers_no_api_for_every_capture_and_probe` | CUDA の鍵 | 不要 |
| `no_pipeline_shader_validation` の `default_passes_without_checking_the_loss`・`enabled_is_refused_after_the_loss_check` | 断りの順 | 不要 |
| `backend_metal_pipeline_validation_source` の `only_enabled_takes_the_validated_path`・`the_capability_is_checked_before_the_creation_and_the_state_is_read_before_use`・`the_state_is_read_back_in_one_place_and_judged`・`the_validated_path_does_not_disable_nor_use_an_archive_nor_the_environment`・`the_device_value_comes_from_one_probe_at_creation` | Metal のつなぎの字句 | 不要 |
| `backend_metal_pipeline_validation` の `the_key_follows_the_validation_variable_of_the_process` | 環境変数の有無による鍵の値 | 要（Apple6 以上・macOS 15 以降） |
| 同 `metal_creates_validated_pipelines_where_the_key_is_available` | 鍵の値と作成の結果が合う | 要 |
| `pipeline_shader_validation_without_support` の `metal_answers_the_validation_as_its_key_says`・`vulkan_refuses_only_the_enabled_validation`・`cuda_refuses_only_the_enabled_validation` | 公開の口の返し | 要 |

`backend_metal_pipeline_validation` の `child` は、ほかの試験が子のプロセスとして起動する。

### 投入の報告（`crates/contract/src/backend_metal/`）

| 試験 | 確かめること | device |
| ---- | ------------ | ------ |
| `validation_report` の `a_completed_buffer_stays_running_until_its_report_is_read`・`a_submission_is_pending_until_its_report_is_read_and_dependents_fail_with_it` | 読むまで未完了、後ろの投入は引き継ぐ | 不要 |
| 同 `a_report_turns_the_completed_buffer_into_a_failure`・`a_running_or_errored_buffer_and_an_unwatched_buffer_are_unchanged` | 状態の判定 | 不要 |
| 同 `an_expired_wait_and_a_callback_treat_an_unread_report_as_unfinished` | 期限が切れても状態は決まらない | 不要 |
| 同 `a_wait_that_returns_first_keeps_the_later_notification`・`an_expired_wait_for_the_notification_fails_the_submission`・`sealing_does_not_wait_for_a_written_or_unknown_entry` | 通知の結果の待ち | 不要 |
| 同 `reclaiming_releases_the_buffers_that_no_pending_group_holds`・`a_panic_in_a_later_group_leaves_no_registration_of_the_released_one`・`retain_keeps_only_the_referenced_buffers` | 登録の手放し | 不要 |
| 同 `the_message_keeps_the_kind_and_drops_names_addresses_and_paths`・`an_empty_log_is_no_report_and_an_unreadable_one_is_a_failure`・`the_message_is_bounded_in_entries_and_bytes` | 説明の組み立て | 不要 |
| `backend_metal` の `only_the_own_report_of_a_failed_submission_is_a_validation_failure` | 自分の報告だけが `ValidationFailed` | 不要 |
| `imp/pipeline_validation_report.rs` の `a_validation_report_fails_the_submission` | 待ち・`poll`・`on_complete`・バッファの読み戻し・引き継ぎ、通る投入 | 要（Apple6 以上・macOS 15 以降） |
| 同 `a_returned_report_reaches_the_scope_and_not_the_intake` | 検証の範囲と受け口 | 要（Apple6 以上・macOS 15 以降） |

同じ module の `child`・`report_child` は、上の 2 本が子のプロセスとして起動する。

## 確かめ方

device の要らない試験。

```sh
cargo test -p fandhe-silicon-core --all-features --test pipeline_shader_validation --test scoped_device_forward --test scoped_device_strict --test validation_layer_forward --test device_trace_ops --test stub_device_dispatch_checked
cargo test -p fandhe-silicon-contract --features backend-metal,backend-vulkan,backend-cuda,native-blocking-wait,shader-validation --lib -- pipeline_validation_tests backend_metal::validation_report no_pipeline_shader_validation shader_validation_key only_the_own_report
cargo test -p fandhe-silicon-contract --features backend-metal --lib the_validation_key_is_unsupported_without_the_feature
cargo test -p fandhe-silicon-contract --features backend-metal,shader-validation --test backend_metal_pipeline_validation_source
cargo test -p fandhe-silicon-contract --features shader-validation --test feature_gate_enabled shader_validation_gate_is_visible
cargo test -p fandhe-silicon-contract --test feature_default_scope
cargo test -p fandhe-silicon-contract --doc ShaderValidationGate
```

Metal の device のある macOS（Apple6 以上・macOS 15 以降）では、次を足す。検証の環境変数は、親の試験が子のプロセスにだけ付ける。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,shader-validation --lib -- --ignored --test-threads=1 --nocapture a_validation_report_fails_the_submission a_returned_report_reaches_the_scope_and_not_the_intake
cargo test -p fandhe-silicon-contract --features backend-metal,shader-validation --test backend_metal_pipeline_validation --test pipeline_shader_validation_without_support -- --ignored --nocapture
```

Vulkan・CUDA の device では、次を流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,shader-validation --test pipeline_shader_validation_without_support -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-cuda,shader-validation --test pipeline_shader_validation_without_support -- --ignored --nocapture
```
