# 深度とステンシルの比較・操作・深度バイアスの CPU の参照（TASK-2244）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2244。

## 所在

- 実装: `crates/core/src/parity/depth_stencil_reference.rs`
- 公開のパス: `fandhe_silicon_core::parity::depth_stencil_reference::…`（feature `test-support` と `graphics` の両方があるときだけ）
- 試験: `crates/core/tests/parity_depth_stencil_reference.rs`
- 使う型: `DepthStencilState` などは [depth-stencil-state-types](depth-stencil-state-types.md)、`parity` の全体は [parity-tool](parity-tool.md)

## 公開の名前

| 名前 | 内容 |
| ---- | ---- |
| `DepthStencilSample` | 1 サンプルの値。欄は `depth`（`f32`）と `stencil`（`u8`） |
| `reference_depth_compare(compare, new, stored)` | 深度の比較の結果を `Result<bool, ContractError>` で返す |
| `reference_stencil_compare(compare, read_mask, reference, stored)` | ステンシルの比較の結果を `bool` で返す |
| `reference_stencil_operation(operation, reference, stored)` | 操作を当てた値を `u8` で返す |
| `reference_stencil_write(write_mask, stored, value)` | 書き込みのマスクを当てた値を `u8` で返す |
| `reference_depth_stencil_update(state, face, reference, depth, stored)` | 1 サンプル分のステンシルテストと深度テストを流し、`Result<(DepthStencilSample, bool), ContractError>` を返す。`bool` は両方を通ったか |
| `DepthBiasRange` | 深度に足すバイアスの幅。欄は `min` と `max`（`f64`） |
| `reference_depth_bias(bias, depths, dzdx, dzdy)` | `Depth32Float` の三角形の深度バイアスを `Result<DepthBiasRange, ContractError>` で返す |

どの関数も値を受けて結果を返し、引数は書き換えない。

## 動き

### 比較

深度は新しい値が左で格納値が右。ステンシルは `(reference & read_mask)` が左で `(stored & read_mask)` が右。

| `CompareFunction` | 通る条件（左と右） |
| ----------------- | ------------------ |
| `Never` | 通らない |
| `Less` | 左 < 右 |
| `Equal` | 左 = 右 |
| `LessEqual` | 左 ≦ 右 |
| `Greater` | 左 > 右 |
| `NotEqual` | 左 ≠ 右 |
| `GreaterEqual` | 左 ≧ 右 |
| `Always` | 通る |

- 深度の値は `f32` のまま比べ、量子化しない。無限大や 0〜1 の外の値もそのまま比べる
- `reference_stencil_compare` は `read_mask` と `reference` の下位 8 ビットだけを使う。`StencilState::is_enabled` は見ない

### ステンシルの操作と書き込み

`reference` は下位 8 ビットを使う。`stored` はマスクを掛ける前の値。

| `StencilOperation` | 返す値 |
| ------------------ | ------ |
| `Keep` | `stored` |
| `Zero` | 0 |
| `Replace` | `reference` |
| `Invert` | `stored` の全ビットの反転 |
| `IncrementClamp` | `stored` + 1。255 は 255 のまま |
| `DecrementClamp` | `stored` - 1。0 は 0 のまま |
| `IncrementWrap` | `stored` + 1。255 は 0 |
| `DecrementWrap` | `stored` - 1。0 は 255 |

書き込みの値は `(stored & !write_mask) | (value & write_mask)`。`write_mask` は下位 8 ビットを使う。

### 1 サンプル分の更新

- `face` は `state.stencil` の `front` か `back` の値を呼び出し側が選んで渡す
- `StencilState::is_enabled` が `true` のときは、次の表の操作を当て、`write_mask` を通して書く
- `false` のときは、ステンシルの比較も操作もせず、ステンシルの値はそのまま。返す `bool` は深度の比較だけで決まる
- `read_mask` は比較だけに掛かり、操作の入力と `Replace` の参照値には掛からない

| ステンシル | 深度 | 当てる操作 | 返す `bool` |
| ---------- | ---- | ---------- | ----------- |
| 落ちる | どちらでも | `fail_op` | `false` |
| 通る | 落ちる | `depth_fail_op` | `false` |
| 通る | 通る | `pass_op` | `true` |

- 深度の値は、両方を通り、`depth_write_enabled` が `Some(true)` のときだけ `depth` に置き換わる
- `depth_compare` の `None` は `Always`、`depth_write_enabled` の `None` は書かないとして扱う
- `state.bias` は使わない。`depth` にはバイアスを足した後の値を渡す。`depth` は切り詰めない

### 深度バイアス

Vulkan の仕様の Depth Bias Computation の式で求める。

| 項 | 値 |
| -- | -- |
| 一定の項 | `bias.constant` × 単位。単位は、3 頂点の深度の最大の指数の 2 の冪に `f32::EPSILON` を掛けた値（最大が 1.0 なら `2^-23`、0.5 なら `2^-24`）。最大が非正規化数なら、指数は `f32::MIN_POSITIVE` と同じ |
| 傾きの項 | m × `bias.slope_scale`。m は、絶対値の最大 `max(\|dzdx\|, \|dzdy\|)` と、2 乗和の平方根の 2 通り |
| 制限 | 2 つの項の和に当てる。`bias.clamp` が正なら上限、負なら下限、0（`-0.0` を含む）は制限なし |
| 返す幅 | m の 2 通りで得た 2 つの値の、小さいほうが `min`、大きいほうが `max` |

- `slope_scale` が負だと、平方根の m の値が `min` になる
- `dzdx` と `dzdy` の片方が 0 で、もう片方が有限なら、`min` と `max` は一致する
- `dzdx`・`dzdy` が `depths` と合うかは確かめない

### 断る入力

次の入力は `Err(ContractError::InvalidArgument)` になる。ほかの 3 つの関数は値をそのまま受け、`Result` を返さない。

| 関数 | 入力 |
| ---- | ---- |
| `reference_depth_compare` | `new` か `stored` が NaN（比較関数によらない） |
| `reference_depth_stencil_update` | `state` が `check_depth_stencil_state` を通らない。`face` の値が `front` とも `back` とも違う。`depth` か `stored.depth` が NaN（ステンシルの合否によらない） |
| `reference_depth_bias` | `depths`・`dzdx`・`dzdy`・`slope_scale`・`clamp` のどれかが有限でない（結果に効かない入力も照らす）。`depths` に負の値がある。`depths` の最大が 0 |

## 外の crate からの試験

`crates/core/tests/parity_depth_stencil_reference.rs`。公開のパスだけを使う。

| 試験 | 確かめること |
| ---- | ------------ |
| `depth_compare_puts_the_new_value_on_the_left` | 比較 8 値で、新しい値が格納値より小さい・等しい・大きいときの結果（隣の `f32` の値も見分ける） |
| `stencil_compare_puts_the_reference_on_the_left` | 比較 8 値で、参照値が格納値より小さい・等しい・大きいときの結果 |
| `stencil_operation_covers_both_ends` | 操作 8 値の、格納値 0・90・255 の結果 |
| `stencil_compare_ignores_bits_outside_the_read_mask` | 読みのマスクの外のビットと上位のビットは、比較の結果を変えない |
| `update_applies_each_mask_to_its_own_step` | 更新で、読みのマスクは比較に、書きのマスクは書き込みに当たる |
| `update_picks_the_operation_from_both_results` | 2 つのテストの結果で 3 つの操作が選び分けられ、深度は両方を通ったときだけ書かれる |
| `update_keeps_the_stencil_when_ignored_or_disabled` | `IGNORE` の面と、マスクが 0 の状態は、ステンシルの値を変えない |
| `bias_constant_keeps_its_sign_and_scales_with_the_largest_depth` | 一定の項は `constant` の符号を保ち、最大の深度で大きさが決まる |
| `bias_constant_unit_changes_at_powers_of_two` | 一定の項の単位は、0.5 と 1.0 の所で変わる |
| `bias_slope_spans_both_formulas_and_meets_on_one_axis` | 傾きの項は 2 通りの幅を返し、片方の軸だけの傾きでは一致する |
| `bias_clamp_limits_the_sum_by_its_sign` | `clamp` は符号に応じて、2 つの項の和を制限する |
| `bias_rejects_bad_inputs_even_when_unused` | 有限でない入力、負の深度、全部 0 の深度を断る |

## 実装の中の試験

次の振る舞いは、実装のファイルの中の試験（`parity::depth_stencil_reference::tests`）が確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `depth_compare_takes_values_outside_unit_range` | 無限大と 0〜1 の外の深度の比較 |
| `depth_compare_rejects_nan` | 深度の比較が NaN を断る |
| `stencil_write_keeps_bits_outside_mask` | `reference_stencil_write` のマスクと下位 8 ビット |
| `update_applies_operation_to_unmasked_value` | 操作はマスクする前の格納値に当たる |
| `update_replace_ignores_read_mask` | `Replace` に読みのマスクは掛からない |
| `update_without_depth_aspect_applies_pass_op` | `Stencil8` で `depth_compare` と `depth_write_enabled` が `None` の更新 |
| `update_uses_given_face` | 渡した面の操作が当たる |
| `update_writes_depth_as_given` | `state.bias` を使わず、0〜1 の外の深度もそのまま書く |
| `update_rejects_invalid_arguments` | 更新が、受けない面・状態・NaN の深度を断る |
| `bias_constant_unit_at_exponent_boundaries` | 非正規化数の最大の深度の単位 |
| `bias_constant_extremes_are_not_rounded` | `constant` が `i32` の最大と最小の一定の項 |
| `bias_clamp_limits_by_sign` | `clamp` の `-0.0` は制限なし |
| `bias_accepts_zero_vertices_and_depth_above_one` | 深度 0 の頂点と 1 を超える深度を受ける |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_depth_stencil_reference
cargo test -p fandhe-silicon-core --features test-support,graphics --lib parity::depth_stencil_reference
cargo test -p fandhe-silicon-core --features test-support,graphics --doc parity::depth_stencil_reference
make public-api-check
```

## 確かめ（8/8）

対象は次の 6 つの squash。下のコマンドは、7/8 の squash の版に本書と索引の行を足した状態で流した。

| 段 | squash |
| -- | ------ |
| 2/8 | `bfd657e8bc410a739bf861c2cc19fb0d21bd562b` |
| 3/8 | `cffd0c50f3745439b7a83b95877614d1fbe57eea` |
| 4/8 | `868b4e6afd893cd5a55e5a68dbb7206dccea6b5f` |
| 5/8 | `1c1b275fddda1a29fed6c97a667cfec587f9e3ae` |
| 6/8 | `88751427a51715175dc5fd77947f5f99066b4610` |
| 7/8 | `2d6a5998897138d5ab436a244c8fb55f879e6c86` |

### 試験の件数

| コマンド | 終了コード | passed | failed | ignored |
| -------- | ---------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_depth_stencil_reference` | 0 | 12 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --lib parity::depth_stencil_reference` | 0 | 28 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --doc parity::depth_stencil_reference` | 0 | 6 | 0 | 0 |

`make public-api-check` の終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

各段の squash そのものの差（`c^..c`）で測った。5/8 が `crates/core/Cargo.toml` に足したのは `[[test]]` の 1 項目（`name = "parity_depth_stencil_reference"`・`required-features = ["test-support", "graphics"]`）だけで、依存の行ではない。

| 段 | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/8〜7/8 のそれぞれ | 0 行 | 0 | 0 |

### 品質の検査

| コマンド | 終了コード |
| -------- | ---------- |
| `make check` | 0 |
| `make verify` | 0 |
| `make deny` | 0 |
| `make build-profiles` | 0 |
