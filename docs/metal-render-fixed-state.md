# Metal の背後実装の描画パスの固定機能の状態（TASK-858）の所在と本リポの現状

Metal の背後実装が、描画パスのビューポートとシザー矩形の値を受け付けるときの検査を、device にも Metal の API にも触れない純粋な関数として置く。
4 つの設定の操作（ビューポート・シザー矩形・ブレンド定数・ステンシルの参照値）は、照らす順の部品を通してから Metal の render encoder へ設定する（2/4）。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（TASK-858。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| ビューポートの検査 | `crates/contract/src/backend_metal.rs` の `check_viewport` | 下の「確かめ方」 |
| シザー矩形の検査 | 同ファイルの `check_scissor_rect` | 同上 |
| 検査を通った値の型 | 同ファイルの `MetalViewport`（`f64` の 6 欄）・`MetalScissorRect`（`usize` の 4 欄） | 同上 |
| 試験の module | `backend_metal::fixed_state_check_tests`（device に触らない） | 同上 |

部品は feature `graphics` の下にあり、`backend-metal` を有効にすればどの OS でも試験が流れる。型と関数は crate 内の可視性で、公開の面には出ない。

## ビューポートの値の検査（1/4）

関数は `Result<MetalViewport, ContractError>` を返し、最初に当たった原因だけを `InvalidArgument` で返す。文は英語で `{op}: viewport {欄の名前} ...` の形。
欄は比べる前に `f64` へ広げ、位置の和も `f64` で数えるので、`f32::MAX` のような大きい値でも panic しない。

| 段 | 内容 | 欄を見る順 |
| -- | ---- | ---------- |
| 1 | 有限でない値（NaN・±Inf） | `x`・`y`・`width`・`height`・`min_depth`・`max_depth` |
| 2 | 負の幅・高さ（`-0.0` は通る） | `width`・`height` |
| 3 | 幅・高さが `max_texture_size` を超える（ちょうどは通る） | `width`・`height` |
| 4 | 位置が `-2 * max` 以上 `2 * max - 1` 以下の外 | `x`・`y`・`x + width`・`y + height` |
| 5 | 深度が 0〜1 の外 | `min_depth`・`max_depth` |
| 6 | `min_depth` が `max_depth` を超える（等しいなら通る） | - |
| 7 | 全部通る | `MetalViewport`（`z_near` に `min_depth`、`z_far` に `max_depth`） |

## シザー矩形の値の検査（1/4）

関数は `Result<MetalScissorRect, ContractError>` を返す。`x + width` と `y + height` を `u32::checked_add` で数え、あふれるか描画先の幅・高さを超えると `InvalidArgument`（文は `{op}: scissor {欄の名前} ...`）。
幅・高さ 0 は、位置が描画先の端でも受け付ける。`usize` への変換の失敗も `InvalidArgument`。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib fixed_state_check_tests
```

| 試験 | 内容 |
| ---- | ---- |
| `viewport_covering_the_target_widens_to_f64` | 描画先の全体が通り、値が `f64` に広がる |
| `viewport_accepts_negative_origin_zero_size_and_negative_zero_width` | 範囲内の負の位置・幅高さ 0・`-0.0` の幅が通る |
| `viewport_non_finite_values_are_rejected_with_the_field_name` | 6 欄それぞれの NaN・±Inf の拒否と欄の名前 |
| `viewport_negative_width_or_height_is_rejected` | 負の幅・高さの拒否 |
| `viewport_size_limit_is_inclusive` | 幅・高さの上限ちょうどは通り、上限 + 1 は拒否 |
| `viewport_position_range_is_checked_on_origin_and_far_edge` | 位置の両端と `x + width`・`y + height` の境界 |
| `viewport_depth_range_and_order_are_checked` | 深度の範囲と逆転の拒否、等しい深度は通る |
| `viewport_reports_the_first_cause_and_survives_extreme_values` | 複数の原因のときの最初の拒否と、極端な値でも panic しない |
| `viewport_messages_start_with_the_operation_name` | 文が `{op}: ` で始まり、接頭辞が同じ別の操作名では通らない |
| `scissor_covering_the_target_and_zero_size_at_the_edge_pass` | 全体と、端の位置の幅・高さ 0 が通る |
| `scissor_far_edge_is_inclusive_and_one_more_is_rejected` | `x + width`・`y + height` が描画先ちょうどは通り、+1 は拒否 |
| `scissor_rect_overflow_is_rejected_without_panic` | `u32::MAX` の足し算のあふれの拒否 |

## 4 つの設定の操作の照らす順と返す値（2/4）

`set_viewport`・`set_scissor_rect`・`set_blend_constant`・`set_stencil_reference` は `fixed_state_request`（crate 内の関数）の順で受け付ける。先に当たった拒否の後の関数は呼ばない。

| 段 | 内容 | 返す値 |
| -- | ---- | ------ |
| 1 | device のロスト | `DeviceLost` |
| 2 | 記録先の device の識別子が違う | `DeviceMismatch` |
| 3 | 記録先が作成のときに保持した拒否 | その複製 |
| 4 | 記録先の表の引き（描画先の幅・高さも読む） | 表に無ければ `InvalidArgument`（`{op}: RenderEncoder is not in this device's table`） |
| 5 | 値の検査（ビューポートは `check_viewport`、シザー矩形は `check_scissor_rect`） | `InvalidArgument` |

- ブレンド定数と参照値は値を検査しない（`NaN`・`u32::MAX` も通る）。ステンシルを持たない描画先でも参照値は `Ok(())`。
- 拒否したときは Metal を呼ばず、記録先の状態を変えない。続けて使える。
- 設定は記録先の表の錠を持つ間に行い、その間はほかの錠を取らない。
- 作った時点では Metal の設定を呼ばない（Metal の既定が、描画先の全体・深度 0〜1・ブレンド定数 0・参照値 0 のため）。

## Metal の API と渡す値（2/4）

どれも safe な呼び出しで、`unsafe` は足さない。

| 操作 | Metal の API | 渡す値 |
| ---- | ------------ | ------ |
| `set_viewport` | `setViewport` | `MetalViewport` の `origin_x`・`origin_y`・`width`・`height`・`z_near`・`z_far` を `MTLViewport` の `originX`・`originY`・`width`・`height`・`znear`・`zfar` へ |
| `set_scissor_rect` | `setScissorRect` | `MetalScissorRect` の `x`・`y`・`width`・`height` を `MTLScissorRect` へ |
| `set_blend_constant` | `setBlendColorRed_green_blue_alpha` | `[f32; 4]` の 4 成分を赤・緑・青・アルファの順に |
| `set_stencil_reference` | `setStencilReferenceValue` | `u32` |

## 試験専用の写し（2/4）

`RecordedFixedState`（ビューポート・シザー矩形・ブレンド定数・参照値）を `RenderRecording` が `#[cfg(test)]` で持ち、4 つの操作が Metal へ設定した後に更新する。`recorded_fixed_state` が読む。製品のビルドには無い。
作った時点の値は描画先の全体・深度 0〜1・ブレンド定数 0・参照値 0。Metal の render encoder には設定を読む口が無いので、これは設定した引数の記録で、Metal が受けた状態の読み戻しではない。

## 照らす順の試験（2/4）

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib fixed_state_request_tests
```

| 試験 | 内容 |
| ---- | ---- |
| `state_request_stops_at_lost` | ロストで止まり、後の関数を呼ばない |
| `state_request_stops_at_device_mismatch` | 識別子が違えば `DeviceMismatch` |
| `state_request_returns_the_rejected_value` | 保持した拒否の複製を返す |
| `state_request_checks_lost_before_rejected` | ロストが保持した拒否より先 |
| `state_request_checks_mismatch_before_rejected` | 識別子の食い違いが保持した拒否より先 |
| `state_request_stops_at_lookup_error` | 表に無ければ値の検査を呼ばない |
| `state_request_returns_the_value_check_error` | 値の検査の失敗をそのまま返す |
| `state_request_returns_the_looked_up_value` | すべて通れば引いた値を返す |

## device の要る試験（3/4）

`backend_metal::imp::fixed_state_device_tests`（feature `graphics` の試験の構成）は、4 つの設定の操作を Metal の device の上で呼び、`recorded_fixed_state` で記録した値を読む。どれも `#[ignore]` 付きで、`make verify` では流れない。
期待の値はリテラルで書き、device の結果や `RecordedFixedState::initial` から作らない。記録先は 64×48 の `Rgba8Unorm` の描画先から作る。

| 試験 | 内容 |
| ---- | ---- |
| `initial_viewport_covers_the_target_with_depth_zero_to_one` | 作った直後のビューポートが描画先の全体で、深度が 0〜1 |
| `initial_scissor_covers_the_target` | 作った直後のシザー矩形が描画先の全体 |
| `initial_blend_constant_is_zero` | 作った直後のブレンド定数が 0 |
| `initial_stencil_reference_is_zero` | 作った直後の参照値が 0 |
| `set_viewport_records_the_values_and_later_calls_replace_them` | 設定の記録と置き換え。`draw` を挟んでも値が変わらない |
| `set_scissor_rect_records_the_values` | シザー矩形の記録と置き換え |
| `set_blend_constant_records_the_values` | ブレンド定数の記録と置き換え |
| `set_stencil_reference_accepts_any_value_without_a_stencil_attachment` | `0`・`u32::MAX` が `Ok(())` で、値が写しに入る |
| `invalid_viewport_and_scissor_are_rejected_and_leave_the_state_unchanged` | 範囲外のビューポート（`NaN`・負の幅・上限超え）とシザー矩形（描画先の外・あふれ）が `InvalidArgument` で、値が変わらず、続けて通る設定が通る |
| `values_do_not_carry_to_another_encoder` | 一方の記録先に設定しても、他方と後から作った記録先は初期値のまま |
| `state_calls_reject_lost_foreign_and_unknown_encoders` | 4 つの操作で、別の device の記録先は `DeviceMismatch`、表に無い識別子は `InvalidArgument`、作成のときに保持した拒否は複製、ロストの後は `DeviceLost`。拒否のたびに値は変わらない |

device に触らない確かめ方:

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib fixed_state_check_tests
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib fixed_state_request_tests
cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count
make darwin-clippy
```

`make darwin-clippy` は上の試験の module を `aarch64-apple-darwin` の `--all-targets` で型検査する。
