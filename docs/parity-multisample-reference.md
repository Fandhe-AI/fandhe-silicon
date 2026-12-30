# マルチサンプルの書き込み・alpha to coverage の mask・解決の CPU の参照（TASK-2232）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2232。

## 所在

- 実装: `crates/core/src/parity/multisample_reference.rs`
- 公開のパス: `fandhe_silicon_core::parity::multisample_reference::{reference_multisample_write, reference_alpha_to_coverage_mask, alpha_to_coverage_counts_hold, ResolvedRange, reference_multisample_resolve}`（feature `test-support` と `graphics` の両方があるときだけ）
- 試験: `crates/core/tests/parity_multisample_reference.rs`
- 使う型: `MultisampleState` は [multisample-state-types](multisample-state-types.md)、`parity` の全体は [parity-tool](parity-tool.md)

## 公開の名前

| 名前 | 内容 |
| ---- | ---- |
| `reference_multisample_write(state, coverage, color, samples)` | `state.mask` と `coverage` の両方のビットが 1 のサンプルに `color` を書き、`Result<(), ContractError>` を返す |
| `reference_alpha_to_coverage_mask(count, alpha)` | alpha to coverage の mask を `Result<Option<u64>, ContractError>` で返す |
| `alpha_to_coverage_counts_hold(count, pixels, updated)` | （アルファ, 更新サンプル数）の列が両端と中間の性質を満たすかを `Result<bool, ContractError>` で返す |
| `ResolvedRange` | 1 画素の解決の値の範囲。欄は `floor` と `ceil`（どちらも 4 チャンネル） |
| `reference_multisample_resolve(count, samples)` | サンプルの列を画素ごとに解決し、`Result<Vec<ResolvedRange>, ContractError>` を返す |

## 動き

### 入力の並び

`samples` は画素の順、その中でサンプルの順。被覆は画素ごとの `u64` で、ビット i がサンプル i。サンプルの位置は引数に無い。

### 書き込み

- `state.mask` と被覆の両方のビットが 1 のサンプルだけに `color` を書く。ほかは元の値のまま
- `count` 以上のビットは見ない
- `count` が 2 以上で `mask` が 0 なら、何も書かない
- alpha to coverage の mask は計算しない。有効のときは、呼び出し側が mask を被覆に AND して渡す

### alpha to coverage の mask

| `alpha` | 返す値 |
| ------- | ------ |
| 0（`-0.0` を含む） | `Some(0)` |
| 1 | `Some`。下位 `count` ビットが 1 の値 |
| 0 と 1 の間 | `None` |

### 更新サンプル数の性質

前提は、`mask` が全ビット 1 で、`pixels` 個の画素の全サンプルが図形に覆われた描画の数。`updated` の値は全画素で足した更新サンプル数で、列の順は問わない。受ける入力のうち、次をすべて満たすとき `true`、ほかは `false`。

- アルファ 0 の数が 0
- アルファ 1 の数が `pixels * count`
- 中間のアルファの数がどれも `pixels * count` 以下
- 中間のアルファの数の少なくとも 1 つが、0 でも `pixels * count` でもない

### 解決

画素ごと・チャンネルごとのサンプルの平均の切り捨てを `floor`、切り上げを `ceil` に返す。値はそのまま平均し、色空間の変換はしない。空の `samples` は空の列を返す。

### 断る入力

次の入力は `Err(ContractError::InvalidArgument)` になる。

| 関数 | 入力 |
| ---- | ---- |
| `reference_multisample_write` | `state` が `check_multisample_state` を通らない。`samples` の長さが `coverage.len()` × `state.count` でない。どちらの場合も `samples` は変わらない |
| `reference_alpha_to_coverage_mask` | `count` が 1、または 1・2・4・8・16・32 のどれでもない。`alpha` が 0 から 1 の外、または NaN |
| `alpha_to_coverage_counts_hold` | `count` が 1、または 1・2・4・8・16・32 のどれでもない。`pixels` が 2 未満、または `pixels * count` が `usize` を超える。アルファが 0 から 1 の外、または NaN。`updated` にアルファ 0・1・中間のどれかが無い |
| `reference_multisample_resolve` | `count` が 1・2・4・8・16・32 のどれでもない。`samples` の長さが `count` の倍数でない |

## 外の crate からの試験

`crates/core/tests/parity_multisample_reference.rs`。公開のパスだけを使う。

| 試験 | 確かめること |
| ---- | ------------ |
| `updates_the_samples_in_both_mask_and_coverage` | `count` 1・2・4・8・16・32 で、`mask` と被覆の両方にあるサンプルだけが更新される |
| `bits_at_and_above_count_do_not_change_the_result` | `mask` と被覆の `count` 以上のビットは結果を変えない |
| `single_bits_update_only_when_they_name_the_same_sample` | 1 ビットの `mask` と 1 ビットの被覆は、同じサンプルを指すときだけ更新する |
| `all_ones_update_every_sample_and_zero_coverage_updates_none` | 全ビット 1 は全サンプルを更新し、被覆 0 の画素は更新しない |
| `zero_mask_updates_none_or_is_rejected_when_count_is_one` | `mask` 0 は、`count` が 2 以上なら何も更新せず、1 なら何も書かずに断る |
| `alpha_to_coverage_mask_is_empty_at_zero_and_full_at_one` | mask はアルファ 0（`-0.0` を含む）で 0、1 で下位 `count` ビットが 1 |
| `alpha_to_coverage_mask_is_combined_with_mask_and_coverage` | 両端のアルファの mask を被覆に AND して書くと、`mask` と合わせた 3 つの AND になる |
| `alpha_to_coverage_mask_is_not_fixed_between_the_ends` | 中間のアルファは `None` |
| `written_counts_hold_for_ends_and_partial_values_between` | 書き込みで数えた更新数が、両端と中間の性質を満たせば `true` |
| `written_counts_do_not_hold_when_a_property_is_broken` | 性質を破る更新数は `false` |
| `resolving_uniform_samples_returns_their_color` | 全サンプルが同じ色なら、`floor` と `ceil` はその色 |
| `resolving_half_written_samples_brackets_the_middle` | 半分ずつの 2 色は、`floor` と `ceil` が中央を挟む |
| `resolving_one_written_sample_returns_each_pixel_in_order` | 1 サンプルだけ書いた画素と書いていない画素が、順に解決される |
| `alpha_to_coverage_mask_rejects_invalid_input` | mask の関数が、受けない `count` とアルファを断る |
| `counts_hold_rejects_invalid_input` | 性質の関数が、受けない `count`・画素の数・列を断る |
| `resolve_rejects_invalid_input` | 解決が、受けない `count` と長さを断る |
| `write_rejects_invalid_input_without_writing` | 書き込みが、受けない状態と長さを断り、`samples` を変えない |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_multisample_reference
cargo test -p fandhe-silicon-core --features test-support,graphics --lib parity::multisample_reference
cargo test -p fandhe-silicon-core --features test-support,graphics --doc parity::multisample_reference
make public-api-check
```

## 確かめ（6/6）

対象は次の 4 つの squash。試験と `make public-api-check` は、5/6 の squash の版で流した。

| 段 | squash |
| -- | ------ |
| 2/6 | `14afae99588d551254f0ef6a5fcc92d02ae7927f` |
| 3/6 | `ceb0aa1a6e92335d4356a93412e28fe159947730` |
| 4/6 | `0d34e135321d96b11a04b432bf35d29ea9a64b03` |
| 5/6 | `b80b99d434c139d72ce5d9fb7cc12e7cebd0bbfe` |

### 試験の件数

| コマンド | 終了コード | passed | failed | ignored |
| -------- | ---------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_multisample_reference` | 0 | 17 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --lib parity::multisample_reference` | 0 | 16 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --doc parity::multisample_reference` | 0 | 4 | 0 | 0 |

「外の crate からの試験」の表の 17 の名前は、すべて 1 つ目のコマンドの出力にあり、`ok`。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

各段の squash そのものの差（`c^..c`）で測った。4/6 が `crates/core/Cargo.toml` に足したのは `[[test]]` の 1 項目（`name = "parity_multisample_reference"`・`required-features = ["test-support", "graphics"]`）だけで、依存の行ではない。

| 段 | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/6 | 0 行 | 0 | 0 |
| 3/6 | 0 行 | 0 | 0 |
| 4/6 | 0 行 | 0 | 0 |
| 5/6 | 0 行 | 0 | 0 |

### 品質の検査

5/6 の squash の版に、本書と索引の変更を足した状態で流した。`make build-profiles` は 2 つの分担に分けて流し、分担の検査も通した。

| コマンド | 終了コード |
| -------- | ---------- |
| `make check` | 0 |
| `make verify` | 0 |
| `make deny` | 0 |
| `make build-profiles-shard-check` | 0 |
| `make build-profiles-shard-1` | 0 |
| `make build-profiles-shard-2` | 0 |
