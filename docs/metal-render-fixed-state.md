# Metal の背後実装の描画パスの固定機能の状態（TASK-858）の所在と本リポの現状

Metal の背後実装が、描画パスのビューポートとシザー矩形の値を受け付けるときの検査を、device にも Metal の API にも触れない純粋な関数として置く。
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
