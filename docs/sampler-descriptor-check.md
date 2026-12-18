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

上から照らし、最初に当たった 1 件を返す。1〜7 を全部照らしてから 8〜11 を照らし、1〜7 の間は `caps` を呼ばない。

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

8〜11 は当たる行の鍵だけを `required_level` の段階で問い合わせ、満たさなければ `CapabilityInsufficient`（`actual` は問合せの値のまま）を返す。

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
