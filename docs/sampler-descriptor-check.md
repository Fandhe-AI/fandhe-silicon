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
| 8 | どれかの軸が `ClampToBorder` | 境界の鍵の不足 |
| 9 | 境界色が `Zero`（軸の有無を問わない。8 と併用なら 8、9 の順に両方を照らす） | `Zero` の鍵の不足 |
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
