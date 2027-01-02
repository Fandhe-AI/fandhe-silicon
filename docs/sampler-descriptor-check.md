# サンプラーの記述子の検査（TASK-1945）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1945。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/sampler/descriptor_check.rs` |
| 公開のパス | `fandhe_silicon_core::sampler::check_sampler_descriptor`、`fandhe_silicon_core::sampler::ResolvedSampler` |
| feature | 条件なし |

型の所在は [sampler-types.md](sampler-types.md)（TASK-373）を参照。

## 署名

```rust
pub fn check_sampler_descriptor<C: Capabilities + ?Sized>(
    desc: &SamplerDescriptor<'_>,
    caps: &C,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Result<ResolvedSampler, ContractError>
```

- `required_level` は、要る段階を鍵ごとに返す関数。`S1`〜`S6` 以外を返すと、その鍵は常に満たされない。
- `ResolvedSampler` の欄は全部非公開で、`label` を除く 11 欄を同じ名前の読み出しの関数で読む。この関数だけが作る。

## 照らす順

上から照らし、最初に当たった 1 件を返す。1〜7 を全部照らしてから 8〜12 を照らし、1〜7 の間は `caps` を呼ばない。

| 順 | 場合 | 返し |
| -- | ---- | ---- |
| 1・2 | `lod_min_clamp`・`lod_max_clamp` が有限でない | `InvalidArgument` |
| 3 | `lod_min_clamp` が 0 より小さい（`-0.0` は通る） | `InvalidArgument` |
| 4 | `lod_max_clamp` が `lod_min_clamp` より小さい（等しいのは通る） | `InvalidArgument` |
| 5・6 | `anisotropy_clamp` が 0、または 16 を超える | `InvalidArgument` |
| 7 | `anisotropy_clamp` が 1 でなく、3 つのフィルタのどれかが `Linear` でない | `InvalidArgument` |
| 8 | どれかの軸が `ClampToBorder` で、境界色が `Zero` でない（無いを含む） | 境界の鍵の不足 |
| 9 | 境界色が `Zero`（軸の有無を問わない。`Zero` のときは 8 を照らさず、この鍵だけを照らす） | `Zero` の鍵の不足 |
| 10 | `anisotropy_clamp` が 2 以上 | 異方性の鍵の不足 |
| 11 | 比較関数がある | 比較サンプラーの鍵の不足 |
| 12 | `mag_filter` と `min_filter` が違う（`mipmap_filter` は見ない） | 違うフィルタの鍵の不足 |

8〜12 は当たる行の鍵だけを `required_level` の段階で問い合わせ、満たさなければ `CapabilityInsufficient`（`actual` は問合せの値のまま）を返す。

## 違うフィルタの鍵（TASK-373）

鍵は `fandhe_silicon_core::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER`。

- 足りないときは `CapabilityInsufficient` を返し、片方のフィルタに寄せない。
- Vulkan・Metal の問合せの値は、`API_DEVICE_CREATE_SAMPLER` と同じ。
- `STRICT_WEBGPU_COMPLIANCE` があっても、問合せの答えは変わらない。

## 境界色の解決

| 記述子 | `border_color()` |
| ------ | ---------------- |
| `ClampToBorder` の軸が無い | `None` |
| 軸があり、境界色が無い | `Some(TransparentBlack)` |
| 軸があり、境界色がある | その値 |

ほかの 10 欄は記述子の値をそのまま写す。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib sampler
cargo test -p fandhe-silicon-core --doc sampler
```

## 値の規則の試験

`crates/core/tests/sampler_descriptor_check.rs`。別の crate から公開のパスだけで、照らす順の 1〜7 を確かめる。feature は要らない。

試験の中だけの `Capabilities` の実装が、鍵ごとの段階の表（表に無い鍵は `S6`）と、`query` を呼んだ鍵の記録を持つ。記述子は `default()` の後に欄を書き換えて作る。拒否は `InvalidArgument` の種類と、文言に欄の名前が含まれることを照らす。

| 試験 | 照らすこと |
| ---- | ---------- |
| `default_descriptor_is_accepted` | 既定は通り、`query` は 0 回。11 個の読み出しは既定の値で、`border_color()` は `None` |
| `non_finite_lod_min_is_rejected` | `lod_min_clamp` の NaN・正負の無限大を拒む |
| `non_finite_lod_max_is_rejected` | `lod_max_clamp` の同じ 3 値を拒む |
| `negative_lod_min_is_rejected` | 負の下限を拒み、`-0.0`・`0.0` は通す |
| `lod_max_below_min_is_rejected` | 上限が下限より小さいと拒み、等しい・上限が最大は通す |
| `zero_anisotropy_is_rejected` | 異方性 0 を拒む |
| `anisotropy_above_16_is_rejected` | 17・`u16::MAX` を拒み、16 は通して読み出しも 16 |
| `anisotropy_requires_three_linear_filters` | 異方性 2・16 では 3 つのフィルタが全部 `Linear` の 1 組だけ通り、1 なら 8 組とも通る |
| `first_broken_value_rule_is_returned` | 規則を同時に破った記述子を上から 1 つずつ直し、返る規則が表の順になる |
| `value_errors_do_not_query_capabilities` | 値の誤りと、能力が要る指定を同時に持つ記述子は、全部 `Unsupported` の device でも `InvalidArgument` で、`query` は 0 回 |

```sh
cargo test -p fandhe-silicon-core --test sampler_descriptor_check
```

## 能力の不足と境界色の試験

同じ試験のファイルに、照らす順の能力の当て方と境界色の解決を足す（TASK-1945）。試験の中だけの `Capabilities` の実装は、鍵ごとに段階を指定でき、`query` を呼んだ鍵を順に記録する。不足は `CapabilityInsufficient` の `feature`・`required`・`actual` の全体を照らす。

| 試験 | 照らすこと |
| ---- | ---------- |
| `plain_address_modes_need_no_feature` | `ClampToEdge`・`Repeat`・`MirrorRepeat` の 3 軸の全組み合わせは、全部 `Unsupported` でも通り、`query` は 0 回 |
| `clamp_to_border_needs_border_feature` | 3 軸のどれか 1 つ × 境界色 4 通りで、境界の鍵だけを問い合わせ、不足なら返す。満たせば通り、境界色は解決の値 |
| `zero_border_needs_only_zero_feature` | 境界色 `Zero` は、軸の有無によらず `Zero` の鍵だけを問い合わせる。境界の鍵が `Unsupported` でも通る |
| `border_color_without_border_axis_is_ignored` | 軸が無いとき `Zero` 以外の 3 色は無視され、`query` は 0 回で `border_color()` は `None` |
| `anisotropy_needs_feature` | 2〜16 は異方性の鍵の不足になり、1 は `query` 0 回で通る |
| `compare_needs_feature` | 比較関数の 8 値は比較の鍵の不足になり、満たせば通って `compare()` がその値 |
| `first_missing_feature_is_returned` | 鍵を上から 1 つずつ満たすと、返る鍵が照らす順になり、問合せの並びも同じ。境界と `Zero` の 2 通り |
| `required_level_is_used_and_reported` | 鍵ごとに違う要る段階が `required` に載る。1 つ下の段階は不足、要る段階なら通る |
| `s0_and_unsupported_are_not_enough` | `actual` も `required` も `S0`・`Unsupported` は不足で、値がそのまま載る |
| `resolved_values_follow_descriptor` | 11 欄の読み出しは記述子の値。境界色なしで軸ありは `TransparentBlack` |
| `separate_filters_need_feature` | フィルタが違う 2 組は違うフィルタの鍵の不足になり、満たせば通って 2 つのフィルタは記述子の値 |
| `equal_filters_do_not_query_separate_filter_feature` | 同じフィルタの 2 組は、全部 `Unsupported` でも通り、`query` は 0 回 |
| `mipmap_filter_alone_does_not_need_separate_filter_feature` | `mipmap_filter` だけが違う記述子は通り、`query` は 0 回 |
| `separate_filter_feature_is_checked_last` | 境界（または `Zero`）・比較の次に照らし、前の鍵が不足なら問い合わせない |
| `value_errors_come_before_separate_filter_feature` | 値の誤りを同時に持つ記述子は `InvalidArgument` で、`query` は 0 回 |
| `separate_filter_key_string_is_fixed` | 鍵の文字列 |

```sh
cargo test -p fandhe-silicon-core --test sampler_descriptor_check
```

## 完了の条件の確かめ（6/6）

引く対象は `32673f07e0f7d35ea36a8532ceae7b72d25a3c59`（5/6 の squash）。件数は、このコミットに対する `git grep` の出力の行数と、`cargo test` の出力の件数。試験は HEAD `9b9a344a646b617eeae61381109841c1f51be7c0` で流した。

### 型・関数・試験の所在

型・関数は `git grep -nE '^ *pub (const )?(fn|struct) <名前>\b' <コミット> -- crates/core/src/sampler/descriptor_check.rs` を名前ごとに引いた。

| 種別 | 名前 | 件数 |
| ---- | ---- | ---- |
| 型 1 | `ResolvedSampler` | 1 |
| 関数 1 | `check_sampler_descriptor` | 1 |
| 読み出しの関数 11 | `address_mode_u`・`address_mode_v`・`address_mode_w`・`mag_filter`・`min_filter`・`mipmap_filter`・`lod_min_clamp`・`lod_max_clamp`・`compare`・`anisotropy_clamp`・`border_color` | 各 1 |

試験は `#[test]` の直後の `fn` の名前を引いた。

| ファイル | 段 | 件数 |
| -------- | -- | ---- |
| `crates/core/src/sampler/descriptor_check.rs` | 3/6 | 13 |
| `crates/core/tests/sampler_descriptor_check.rs` | 4/6 | 10 |
| `crates/core/tests/sampler_descriptor_check.rs` | 5/6 | 10 |

4/6 と 5/6 の試験の名前の重なりは 0。上の 13 本のうち `border_axis_with_zero_color_queries_only_the_zero_key` は、後の修正で改めた名前（改める前は `border_axis_with_zero_color_queries_both_keys`）。

### 試験の件数

結果の行（`test result:`）を全部足した。`--doc sampler` は結果の行が 2 つ（8 と 7）。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --locked --test sampler_descriptor_check` | 20 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --locked --lib sampler` | 25 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --locked --doc sampler` | 15 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --locked --test sampler_types` | 15 | 0 | 0 |

`--lib sampler` と `--doc sampler` は名前の部分一致で絞るので、このモジュールの外の試験も入る。

`crates/core/tests/sampler_types.rs` は、3/6 の前（`b29c1ab5^`）と 5/6 の squash で `git diff --stat` が空。`#[test]` の数はどちらも 15。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`crates/core` で 3/6 の前と 5/6 の squash のどちらも 2 件。`descriptor_check.rs` と `sampler_descriptor_check.rs` の中は 0。

### 依存と unsafe の差

各段の squash そのもの（`<c>^..<c>`）の差で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`crates/*/Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 3/6 | `b29c1ab5` | 0 行 | 0 | 0 |
| 4/6 | `3eb1d485` | 0 行 | 0 | 0 |
| 5/6 | `32673f07` | 0 行 | 0 | 0 |
| 修正 | `2fdfc4f9` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 5/6 の squash | `32673f07e0f7d35ea36a8532ceae7b72d25a3c59` |
| 5/6 を祖先に持つ main の push の run | `50196165000` |
| run の head | `32673f07e0f7d35ea36a8532ceae7b72d25a3c59` |
| 結論 | success |
