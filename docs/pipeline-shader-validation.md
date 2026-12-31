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
| 不正なカーネルの種類ごとに報告を調べる試験 | `crates/contract/src/backend_metal/imp/pipeline_validation_kinds.rs`（子プロセスの枠は `crates/contract/src/backend_metal/validation_child.rs`） |
| 検証の有無で時間を比べる試験 | [pipeline-shader-validation-cost](pipeline-shader-validation-cost.md) の「所在」。上の子プロセスの枠を使う |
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
| `backend_metal_pipeline_validation_source` の `only_enabled_takes_the_validated_path`・`the_capability_is_checked_before_the_creation_and_the_state_is_read_before_use`・`the_state_is_read_back_in_one_place_and_judged`・`the_validated_path_does_not_disable_nor_use_an_archive_nor_the_environment`・`the_device_value_comes_from_one_probe_at_creation` | Metal のつなぎの字句（同じファイルにある、時間を測る試験の字句の照らしは [pipeline-shader-validation-cost](pipeline-shader-validation-cost.md) の「試験」） | 不要 |
| `backend_metal_pipeline_validation` の `the_key_follows_the_validation_variable_of_the_process` | 環境変数の有無による鍵の値 | 要（Apple6 以上・macOS 15 以降） |
| 同 `metal_creates_validated_pipelines_where_the_key_is_available` | 鍵の値と作成の結果が合う | 要 |
| `imp/pipeline_validation/disabled_tests.rs` の `a_pipeline_disabled_by_label_is_rejected` | 記述子にラベルを足して打ち消しの変数の対象にしたパイプラインは、読み戻しの照らしで `BackendFailure` | 要（Apple6 以上・macOS 15 以降） |
| `pipeline_shader_validation_without_support` の `metal_answers_the_validation_as_its_key_says`・`vulkan_refuses_only_the_enabled_validation`・`cuda_refuses_only_the_enabled_validation` | 公開の口の返し | 要 |

`backend_metal_pipeline_validation` の `child` と `disabled_tests` の `child` は、ほかの試験が子のプロセスとして起動する。

### 投入の報告（`crates/contract/src/backend_metal/`）

| 試験 | 確かめること | device |
| ---- | ------------ | ------ |
| `validation_report` の `a_completed_buffer_stays_running_until_its_report_is_read`・`a_submission_is_pending_until_its_report_is_read_and_dependents_fail_with_it` | 読むまで未完了、後ろの投入は引き継ぐ | 不要 |
| 同 `a_report_turns_the_completed_buffer_into_a_failure`・`a_running_or_errored_buffer_and_an_unwatched_buffer_are_unchanged` | 状態の判定 | 不要 |
| 同 `an_expired_wait_and_a_callback_treat_an_unread_report_as_unfinished` | 期限が切れても状態は決まらない | 不要 |
| 同 `a_wait_that_returns_first_keeps_the_later_notification`・`an_expired_wait_for_the_notification_fails_the_submission`・`sealing_does_not_wait_for_a_written_or_unknown_entry` | 通知の結果の待ち | 不要 |
| 同 `reclaiming_releases_the_buffers_that_no_pending_group_holds`・`a_panic_in_a_later_group_leaves_no_registration_of_the_released_one`・`retain_keeps_only_the_referenced_buffers` | 登録の手放し | 不要 |
| 同 `the_message_keeps_the_kind_and_drops_names_addresses_and_paths`・`the_reported_sentences_end_before_names_addresses_and_paths`・`an_empty_log_is_no_report_and_an_unreadable_one_is_a_failure`・`the_message_is_bounded_in_entries_and_bytes` | 説明の組み立て | 不要 |
| `backend_metal` の `only_the_own_report_of_a_failed_submission_is_a_validation_failure` | 自分の報告だけが `ValidationFailed` | 不要 |
| `imp/pipeline_validation_report.rs` の `a_validation_report_fails_the_submission` | 待ち・`poll`・`on_complete`・バッファの読み戻し・引き継ぎ、通る投入 | 要（Apple6 以上・macOS 15 以降） |
| 同 `a_returned_report_reaches_the_scope_and_not_the_intake` | 検証の範囲と受け口 | 要（Apple6 以上・macOS 15 以降） |

同じ module の `child`・`report_child` は、上の 2 本が子のプロセスとして起動する。親は 180 秒を過ぎた子を止めて、失敗にする。
子の標準エラーは、子が失敗したときだけ、失敗の文に入れて出す。

### 種類ごとの報告を調べる試験（TASK-1571）

`imp/pipeline_validation_kinds.rs` の試験は、不正なカーネルを 1 種類ずつ流し、検証の報告が出るかを 1 行で標準出力に出す。
最初の 5 つ（`kind_1`〜`kind_4`）は、`returned=ValidationFailed`・報告 1 件・文の要の語（`validation_child.rs` の `expected_words`）も照らす。ほかは結果を出すだけで、期待を持たない。
どれも `#[ignore]` 付きで、対応する device（Apple6 以上・macOS 15 以降）が要る。名前の番号は影響の軽い順。

| 試験 | 種類 | 不正な形 |
| ---- | ---- | -------- |
| `kind_1_write_past_end` | `write-past-end` | 64 バイトのバッファの終わりより 16 バイト後ろの 4 バイトへ書く |
| `kind_2a_null_buffer` | `null-buffer` | 束縛していないバッファの引数を読む |
| `kind_2b_null_texture` | `null-texture` | 束縛していないテクスチャの引数を読む |
| `kind_3_texture_type`（feature `graphics` も要る） | `texture-type` | バッファに置いた 3D のテクスチャの識別子を、2D のテクスチャとして読む |
| `kind_4_non_resident` | `non-resident` | 別のバッファの中の番地からだけ届く、常駐の集合に入れていないバッファを読む |
| `kind_5a_mpp_row_stride` | `mpp/row-stride` | Metal Performance Primitives の行列の積に、行の間隔が行の長さより短い入力を渡す |
| `kind_5b_mpp_simdgroup_row_stride` | `mpp/simdgroup-row-stride` | 5a と同じ入力を、1 つの SIMD グループの全部のスレッドで分担する積に渡す |
| `kind_5c_mpp_alignment` | `mpp/alignment` | 同じ積に、先頭が要素の境目に揃わない入力を渡す |
| `kind_5d_mpp_inner_extent` | `mpp/inner-extent` | 同じ積に、列の数が相手の行の数と合わない入力を渡す |
| `kind_5e_mpp_past_end` | `mpp/past-end` | 同じ積に、後ろの 8 バイトがバッファの終わりを越える入力を渡す |
| `kind_6a_cast_keyword`・`kind_6b_cast_unqualified`・`kind_6c_cast_this` | `cast/keyword`・`cast/unqualified`・`cast/this` | `thread` の実体を指す総称のポインタを `device` のポインタへ変換する。総称のポインタの書き方だけが違い、変換したポインタは null と比べるだけで読み書きしない |

どの種類も次の守りを通らなければ失敗にする。期待を持たない種類の合否は守りだけで決める。

- 環境変数 `FS_TEST_VALIDATION_KINDS` が `1` のときだけ流す。違えば、子を起こさず、流し方を示す文で失敗にする
- 1 つの種類を子プロセス 1 つで流す。子に渡す Metal の変数は `MTL_SHADER_VALIDATION=1` と `MTL_SHADER_VALIDATION_DEFAULT_STATE=none` だけで、子も違えば流さない
- 親は 180 秒を過ぎた子を止める。子は、標準入力の管が閉じた（親が消えた）ときと、240 秒を過ぎたときに自分で終わる
- 子は、同じ device で既知の範囲外の読みが件数の読める `ValidationFailed` になった後にだけ、不正なカーネルを投入する。どのパイプラインも検証を `Enabled` にして作る
- 不正な投入の前と後に、正しいカーネルが通り、書いた値が合う。どの投入も 10 秒で終わらなければ失敗
- 3〜6 は、正しい形の対照（3D として読む投入、集合に入れたバッファを読む投入、正しい入力の積、`thread` への変換）が通った後にだけ、不正な形を投入する。対照の結果は合否にしない
- 守りを通らない種類が出ると、同じプロセスの残りの種類は流さずに失敗にする。守りを通り、期待にだけ合わない種類は、行を出してから失敗し、残りは流れる

出力の行は次の形。

```text
validation-kind: kind=<種類> msl=<言語の版> compiled=<yes|no> control=<ok・mismatch・エラーの種類の名前・-> returned=<Ok・エラーの種類の名前・-> report=<yes|no|unreadable|-> count=<件数・-> message=<説明・->
```

- `message` に出すのは、報告の説明の組み立て（`validation_report.rs`）を通した文だけ。コンパイルできなかったとき（`compiled=no`）は、コンパイラの最初の誤りの行を同じ処理に通して出し、投入しない
- `control` は、先に投入した正しい形の対照の結果。`-` は対照の無い種類かコンパイルできなかったとき、`mismatch` は書いた値が違ったとき。`ok` でなければ不正な形を投入せず、`returned` は `-`、`message` は対照の報告の説明になる
- `report=unreadable` は、`ValidationFailed` だが報告を読めなかったことを表す
- 守りを通らなければ、終わり方・始めた段・結果の行を出して失敗にする。子の標準エラーは捨てる

#### 種類ごとの結果

次は 1 台の Mac で、環境変数 `MTL_SHADER_VALIDATION=1`・`MTL_SHADER_VALIDATION_DEFAULT_STATE=none` を付け、MSL 4.0 でコンパイルした結果。
ほかの計算機・OS・言語の版・変数の組で同じになるとは限らない。

| 結果 | 種類 | 報告の文 |
| ---- | ---- | -------- |
| 報告が出た | `write-past-end` | `Invalid store in 'device' or 'constant' address space at offset 80` |
| 同上 | `null-buffer` | `Invalid load in 'device' or 'constant' address space` |
| 同上 | `null-texture` | `Null texture access` |
| 同上 | `texture-type` | `Invalid texture type MTLTextureType3D bound to shader, expected MTLTextureType2D` |
| 同上 | `non-resident` | `Invalid load in 'device' or 'constant' address space at offset 0` |
| 投入したが、報告が出ず `Ok` が返った | `mpp/row-stride`・`mpp/alignment`・`mpp/inner-extent`・`mpp/past-end` | — |
| コンパイルできず、投入しなかった | `mpp/simdgroup-row-stride`・`cast/keyword`・`cast/unqualified`・`cast/this` | — |

- 文は、今の組み立て（終わりの句点と、値を失った `at GPU address` を外す）を通した形
- 報告が出ずに `Ok` が返ったことは、その使い方が正しいことを意味しない。この 4 つの `Ok` を期待として固定する試験は無い
- コンパイルできなかった 4 つは、検証が報告するかを確かめられていない。コンパイラが誤用を見分けたかどうかも、この結果からは言えない。`cast` のうち 2 つは総称のポインタの書き方そのものが通らず、`mpp/simdgroup-row-stride` はヘッダーのどの条件の `static_assert` で止まったかが分からない

枠の試験は `validation_child.rs` にあり、device は要らない。枠は、子に Metal の変数を 1 つも渡さない指定も持つ（使うのは時間を測る試験だけ）。

| 試験 | 確かめること |
| ---- | ------------ |
| `a_child_over_its_limit_is_stopped_and_keeps_its_output`・`dropping_a_running_child_stops_it` | 期限を過ぎた子と、親が手放した子を止める |
| `a_child_leaves_when_its_parent_is_killed`・`a_child_ends_at_its_own_limit` | 親が消えた子と、自分の期限を過ぎた子は終わる |
| `a_finished_child_returns_its_result_line`・`a_failed_child_keeps_its_code_and_output`・`a_child_that_writes_more_than_the_kept_output_still_finishes`・`a_piped_stderr_is_returned_and_stays_out_of_the_judgement` | 終わり方と、標準出力・標準エラー |
| `the_kinds_run_only_on_request` | 流すことを求める変数の判定 |
| `only_the_two_validation_variables_reach_the_child`・`the_child_refuses_any_other_metal_variable` | 子の環境（変数を渡さない指定も含む） |
| `only_a_counted_message_is_a_report`・`the_result_line_has_one_form_and_hides_unprocessed_texts`・`a_compile_reason_is_one_line_without_names_and_paths`・`only_an_expired_submission_is_a_timeout`・`the_guards_need_one_result_and_the_done_line` | 報告の読み取り・出力の行・守りの判定 |
| `a_reported_kind_needs_one_report_with_its_words`・`a_kind_without_an_expectation_passes_with_any_result` | 期待を持つ種類の照らしと、持たない種類 |

## 確かめ方

device の要らない試験。

```sh
cargo test -p fandhe-silicon-core --all-features --test pipeline_shader_validation --test scoped_device_forward --test scoped_device_strict --test validation_layer_forward --test device_trace_ops --test stub_device_dispatch_checked
cargo test -p fandhe-silicon-contract --features backend-metal,backend-vulkan,backend-cuda,native-blocking-wait,shader-validation --lib -- pipeline_validation_tests backend_metal::validation_report backend_metal::validation_child no_pipeline_shader_validation shader_validation_key only_the_own_report
cargo test -p fandhe-silicon-contract --features backend-metal --lib the_validation_key_is_unsupported_without_the_feature
cargo test -p fandhe-silicon-contract --features backend-metal,shader-validation --test backend_metal_pipeline_validation_source
cargo test -p fandhe-silicon-contract --features shader-validation --test feature_gate_enabled shader_validation_gate_is_visible
cargo test -p fandhe-silicon-contract --test feature_default_scope
cargo test -p fandhe-silicon-contract --doc ShaderValidationGate
```

Metal の device のある macOS（Apple6 以上・macOS 15 以降）では、次を足す。検証の環境変数は、親の試験が子のプロセスにだけ付ける。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,shader-validation --lib -- --ignored --test-threads=1 --nocapture a_validation_report_fails_the_submission a_returned_report_reaches_the_scope_and_not_the_intake a_pipeline_disabled_by_label_is_rejected
cargo test -p fandhe-silicon-contract --features backend-metal,shader-validation --test backend_metal_pipeline_validation --test pipeline_shader_validation_without_support -- --ignored --nocapture
```

種類ごとの報告は、1 つの試験の名前を指定して 1 回ずつ、上の番号の順に流す。失敗したら後の種類を流さない。
変数 `FS_TEST_VALIDATION_KINDS=1` を付けなければ、どの種類も流れずに失敗する。

```sh
FS_TEST_VALIDATION_KINDS=1 cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,shader-validation,graphics --lib -- --ignored --test-threads=1 --nocapture kind_1_write_past_end
```

Vulkan・CUDA の device では、次を流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,shader-validation --test pipeline_shader_validation_without_support -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-cuda,shader-validation --test pipeline_shader_validation_without_support -- --ignored --nocapture
```

## 完了の条件の確かめ（TASK-1570 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `8c22aa346271ab6ce487f7b4dfa4b8cf5513f1d1`。手元の確かめは Linux で、このコミットにこの頁と索引 2 件の変更を当てた作業木で流した。

段の squash は次のとおり。どれも `git merge-base --is-ancestor <squash> <時点のコミット>` の終了コードが 0。

| 段 | squash（PR） |
| -- | ------------ |
| 2/6 | `a37dd4e1`（#23494） |
| 3/6 | `b7ee805c`（#23511）・`f1257f0a`（#23534）・`36cfe187`（#23560）・`e263e1df`（#23581） |
| 5/6 | `8c22aa34`（#23594） |

1/6（#15870）と 4/6（#15873）の Issue は not planned で閉じていて、この 2 つの段に当たる squash は無い。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | device の要らない試験の件数 | 「確かめ方」の最初の 7 行の命令を順に流し、最後の doctest は `--features shader-validation` を足した形でも流す | どれも終了コード 0、failed・ignored は 0。順に 108（`device_trace_ops` 22・`pipeline_shader_validation` 4・`scoped_device_forward` 25・`scoped_device_strict` 17・`stub_device_dispatch_checked` 8・`validation_layer_forward` 32）、22、1、5、1、23、1、1 passed |
| 2 | 頁の試験の名前と main の一致 | 段の squash の差分が足した `#[test]` の関数の名前を main と「試験」の表に照らし、表の名前を main に照らす。device の要らない試験は 1 の出力にも照らす | 段が足して main に残る試験の関数は 48（表の 45 と、子のプロセス用の `child` 2・`report_child` 1）で、すべて頁にある。表の名前はすべて main にある。`a37dd4e1` の `metal_refuses_only_the_enabled_validation` は `b7ee805c` で `metal_answers_the_validation_as_its_key_says` に置き換わった |
| 3 | device の要る試験の属性の数 | 行頭の `#[ignore` の属性を数える | `backend_metal_pipeline_validation` 3、`pipeline_shader_validation_without_support` 3、`imp/pipeline_validation_report.rs` 4。手元では流していない |
| 4 | `unsafe` の個数 | `cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count` と表の行 | 終了コード 0、1 passed。`imp/pipeline_validation.rs` は block 1、`imp/pipeline_validation_report.rs` は block 2、`validation_report.rs` は 0 |
| 5 | feature の定義と依存の記録 | `git grep -n '^shader-validation'` を contract と core の `Cargo.toml` に当てる。squash ごとに `git diff --name-only <squash>^ <squash> -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github`。`make deps-check` | core は `[]`。contract は core への転送と `objc2-metal` の `MTLPipeline`・`MTLFunctionLog`。`Cargo.lock` と `.github` はどの squash の一覧にも無い。`deps-approved.toml` は `b7ee805c` と `e263e1df` の一覧にあり、差はどちらも既にある `objc2-metal` の記録の書き換え（`b7ee805c` は `approval_ref` と `purpose`、`e263e1df` は `purpose`）。`make deps-check` は終了コード 0 |
| 6 | この段の差 | `git diff --name-only origin/main...HEAD` | この頁・`README.md`・`docs/repo-structure/docs-contract-types.md` の 3 件。コード・試験・`unsafe`・依存の差は無い |
| 7 | main の push の CI | `gh run view <run> --json status,conclusion,headSha,jobs` と `git merge-base --is-ancestor e263e1df ceb0aa1a` | run `52818088739`（headSha `ceb0aa1a`）は completed / success で、macOS の `make verify + build-profiles` も success。祖先の確かめは終了コード 0。時点のコミットの run `52826915364` は、確かめた時に pending |
| 8 | 全体の検査（手元） | この頁の節を書いた作業木で `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles-shard-1`・`make build-profiles-shard-2`・`make build-profiles-shard-check` | どれも終了コード 0。`make build-profiles` は分担の 2 つに分けて流し、`make build-profiles-shard-check` は分担が全部の命令を重複なく含むことを示した |
