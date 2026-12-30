# GL の背後実装の束縛の組（TASK-2655）

GL の背後実装の束縛の公開の口と、束縛の組の項目を照らして GL に渡す値を選ぶ関数、組を記録先に設定する関数の所在と、模擬で確かめた動きを置く。
対応は TASK-2655（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 組と項目の型 | `crates/contract/src/backend_gl/bind_group.rs` の `BindGroup`・`Entry`・`Resource`。共通の `BindingResource` はバッファだけなので、サンプラーとテクスチャの view（[gl-texture-view](gl-texture-view.md)）を足した型を GL の内側に持つ | 同ファイル |
| GL に渡す値 | 同じファイルの `Bound`。GL の名前でなく、device の表の識別子を持つ | 同ファイル |
| 作る関数 | `crates/contract/src/backend_gl/device/bind_groups.rs` の `GlDevice::create_bind_group` | 同ファイル |
| 設定する関数 | 同じファイルの `GlDevice::set_bind_group`。命令（[gl-command-encoder](gl-command-encoder.md)）を記録する | 同ファイル |
| GL の呼び出し | 無い。組は GL の物を持たないので、破棄する操作も、数を数える所も無い | `a_group_maps_each_kind_to_its_object_without_calling_gl` |
| 作る関数と設定する関数を呼ぶ所 | 試験だけ | `grep -rnE '\.(create\|set)_bind_group\(' crates/contract/src/backend_gl` |
| 照らさないもの | 束縛の数の上限（[binding-layout-limits-check](binding-layout-limits-check.md)） | 同ファイル |

## 公開の口

`Device::bindings` は `Some` を返し、束縛の組の配置・パイプラインの配置・束縛の組を共通の型で作る（`crates/contract/src/backend_gl/device/bind_groups.rs` の `BindingOps` の実装。本体は `crates/contract/src/binding_ops.rs`）。共通の動きは [contract-binding-types](contract-binding-types.md) の「値を作る操作の口」。GL を呼ばない。

上限と `offset` の整列は照らさない。

| 事実 | 試験 |
| ---- | ---- |
| 配置と組を作り、作成の 3 つの鍵は `S2` | `the_device_makes_a_layout_a_pipeline_layout_and_a_group` |
| 別の device の配置と、解放済みのバッファを断る | `a_freed_buffer_and_a_foreign_layout_are_refused` |
| 3 つの操作は GL を呼ばない | `the_port_calls_no_gl_function` |
| 描画の口が無く、`COMPUTE` 以外の段を含む配置は `Unsupported` | `a_device_without_graphics_offers_only_the_compute_stage` |
| 加速構造か外部テクスチャの束縛は、配置の作成でも組の作成でも、足りない機能を載せた `CapabilityInsufficient` | `the_port_names_the_feature_of_a_kind_gl_does_not_have` |
| ロストの後は `DeviceLost` | `a_lost_device_refuses_the_three_operations` |

GL だけの違い。

| 事実 | 試験 |
| ---- | ---- |
| 1 つの種類の slot が 255 個を超えるパイプラインの配置は `InvalidArgument` | `a_pipeline_layout_has_at_most_255_slots_of_one_kind` |
| GL の buffer を持たないバッファの組は `Unsupported` | `the_port_refuses_a_buffer_without_a_gl_name` |
| 所有形態が `Shared` の device は開けない（`Unsupported`） | `backend_gl::device::tests::a_request_it_cannot_serve_is_rejected_before_any_call` |

## GL に渡す値

試験は `backend_gl::device::bind_groups::tests`。並びは、宣言と項目の順によらず、束縛の番号の昇順。

| 種類 | 値 | 試験 |
| ---- | -- | ---- |
| バッファ | 識別子、`GL_UNIFORM_BUFFER` か `GL_SHADER_STORAGE_BUFFER`、`i32` の offset と大きさ。大きさの指定が無ければ、offset からバッファの末尾まで | `a_group_maps_each_kind_to_its_object_without_calling_gl` |
| サンプラー | 識別子 | 同上 |
| 標本化するテクスチャの view | 元のテクスチャの識別子、確保したときの target、view の aspect、最初と最後の mip の段 | 同上・`a_view_of_one_aspect_names_that_aspect` |
| storage texture の view | 元のテクスチャの識別子、view の最初の mip の段、層、読み書きの別、宣言の形式の GL の番号。層は、view の次元が 1 次元か 2 次元なら view の最初の 1 つ、ほかは全部 | `a_storage_texture_is_an_image_of_one_level` |

- 読み書きの別は、`ReadOnly` が `GL_READ_ONLY`、`WriteOnly` が `GL_WRITE_ONLY`、`ReadWrite` と `Atomic` が `GL_READ_WRITE`

## 断る組

| 入力 | 返す値 | 試験 |
| ---- | ------ | ---- |
| 配置に無い番号・重なった番号・項目の無い宣言・違う種類の資源・配列の宣言・番号の重なった配置 | `InvalidArgument`（束縛の番号を載せる） | `entries_must_match_the_layout_one_to_one` |
| 加速構造か外部テクスチャの宣言がある | 足りない機能を載せた `CapabilityInsufficient`。配置を作るとき（[gl-binding-slots](gl-binding-slots.md)）と同じ値 | `kinds_gl_does_not_have_are_named_by_their_feature` |
| バッファの範囲・整列・大きさ・用途が合わない。整列と大きさの限界は、引数で受けた値で照らす | `InvalidArgument` | `ranges_and_usages_outside_the_rules_are_refused` |
| GL の buffer を持たないバッファ（[gl-buffer-create](gl-buffer-create.md)） | `Unsupported`。設定するときも同じ | `a_buffer_without_a_gl_name_is_neither_bound_nor_recorded` |
| サンプラーか view が宣言に合わない | `InvalidArgument` | `samplers_and_views_must_match_their_declarations` |
| 標本化するテクスチャの view が、全部の層を指さないか、確保したときの target に合わない次元を持つ | `Unsupported`。GL は、どちらもそのままでは見せられない | `a_view_gl_cannot_show_is_refused` |
| 標本化するテクスチャの view が、面を選ばずに、テクスチャと違う形式を持つ。`create_view` はこの view を作らないので、値を選ぶ関数だけで照らす | `Unsupported` | `a_sampled_view_of_another_format_is_refused` |
| storage texture の view が、全部の層を指さない配列か cube | `Unsupported` | `a_storage_texture_is_an_image_of_one_level` |
| storage texture の配列・cube・3 次元の view が、確保したときの target に合わない次元を持つ（cube で確保したテクスチャの 2 次元の配列の view を含む） | `Unsupported` | 同上 |
| storage texture のテクスチャか宣言の形式が、context で画像に束縛できない | `Unsupported` | `a_format_gl_cannot_bind_as_an_image_is_refused`・`backend_gl::format::tests::image_formats_depend_on_the_context` |
| renderbuffer か既定の framebuffer の view を渡した | `InvalidArgument` | `images_that_are_no_gl_texture_are_refused` |
| ほかの device の配置か資源 | `DeviceMismatch` | `handles_the_device_does_not_hold_are_refused` |
| 表に無いハンドル（破棄した物・前の世代の物・破棄したテクスチャの view を含む） | `InvalidArgument` | 同上 |
| ロストの後 | `DeviceLost` | `a_lost_device_makes_no_group` |

- バッファの長さ、view の値、テクスチャの層の数・標本数・形式は、渡された値でなく device の表から読む（`ranges_and_usages_outside_the_rules_are_refused`・`a_view_is_checked_against_the_texture_the_device_made`）
- device の形式の問い合わせ（`texture_format_features`）は、どの形式にも「対応しない」と答える。このため、filter を通す小数の標本（`Float { filterable: true }`）の宣言は断る。同じ view でも `filterable: false` は通る（`samplers_and_views_must_match_their_declarations`）

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::bind_groups`。

## 記録先への設定

パイプラインの配置・その中の組の番号・組・動的なオフセットを受け、項目 1 つにつき命令を 1 つ、束縛の番号の昇順に記録する。

| 事実 | 試験 |
| ---- | ---- |
| 命令は、パイプラインの配置が割り当てた slot（[gl-binding-slots](gl-binding-slots.md)）と、GL に渡す値を持つ。GL を呼ばない | `a_set_group_is_recorded_at_the_slots_of_the_pipeline_layout` |
| 動的なオフセットは、宣言の並びでなく、束縛の番号の昇順に受けて、範囲の始まりに足す。数・整列・足した後の範囲が合わなければ `InvalidArgument` | `dynamic_offsets_are_added_in_the_order_of_the_binding_numbers` |
| パイプラインの配置のその番号に、組の配置と等しい配置が無ければ `InvalidArgument` | `a_group_is_set_only_where_the_pipeline_layout_has_its_layout` |
| ほかの device のパイプラインの配置は `DeviceMismatch`、ほかの device の記録先は `InvalidArgument` | 同上 |
| 組の項目をもう 1 回照らす。組を作った後に破棄した資源は `InvalidArgument`、ロストの後は `DeviceLost` | `a_group_is_checked_again_when_it_is_set` |
| 断ると、命令を 1 つも記録しない | `dynamic_offsets_are_added_in_the_order_of_the_binding_numbers`・`a_group_is_set_only_where_the_pipeline_layout_has_its_layout`・`a_group_is_checked_again_when_it_is_set` |
| 設定した後に破棄した資源は、投入が `InvalidArgument` で断る。view だけの破棄は、投入に影響しない | `a_submission_with_a_set_group_is_refused_without_calling_gl` |
| 命令を GL へ送る所が無いので、命令を含む投入は `Unsupported`（[gl-submit](gl-submit.md)） | 同上 |

- サンプラーの命令が持つのは、sampler の slot。テクスチャの slot とは別に数えたもの

## 関連

- [gl-binding-slots](gl-binding-slots.md)
- [bind-group-buffer-check](bind-group-buffer-check.md)
- [binding-type-check](binding-type-check.md)
- [gl-buffer-create](gl-buffer-create.md)
- [gl-texture-create](gl-texture-create.md)
- [gl-texture-view](gl-texture-view.md)
- [gl-sampler-create](gl-sampler-create.md)
