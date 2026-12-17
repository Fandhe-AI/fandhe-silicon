# テクスチャまわりの拡張の能力の鍵（TASK-1950）の所在と本リポの現状

TASK-1950 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1950。ポインタのみ）。内容・理由・経緯は本書に置かない。

## サンプラーの鍵

- ファイル: `crates/core/src/texture_extension_key.rs`
- 公開のパス: `fandhe_silicon_core::texture_extension_key`（feature の条件なし）
- 鍵は `FeatureId` の `pub const`。一覧は `SAMPLER_EXTENSION_KEYS`（長さ 12・下の表の順）
- 文字列は `cap:` ＋ 英大文字・数字・`_`。定数名は接頭辞を除いた部分と同じ

| 定数 | 文字列 |
| ---- | ------ |
| `SAMPLER_EXTENDED_REDUCTION_MIN_MAX` | `cap:SAMPLER_EXTENDED_REDUCTION_MIN_MAX` |
| `SAMPLER_EXTENDED_LOD_BIAS` | `cap:SAMPLER_EXTENDED_LOD_BIAS` |
| `SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE` | `cap:SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE` |
| `SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR` | `cap:SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR` |
| `SAMPLER_EXTENDED_CUBIC_FILTER` | `cap:SAMPLER_EXTENDED_CUBIC_FILTER` |
| `SAMPLER_EXTENDED_VIEW_MIN_LOD` | `cap:SAMPLER_EXTENDED_VIEW_MIN_LOD` |
| `BORDER_COLOR_VIEW_SWIZZLE` | `cap:BORDER_COLOR_VIEW_SWIZZLE` |
| `SAMPLING_INSTRUCTIONS_QUERY_LOD` | `cap:SAMPLING_INSTRUCTIONS_QUERY_LOD` |
| `SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT` | `cap:SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT` |
| `SAMPLING_INSTRUCTIONS_READ_EXTENDED` | `cap:SAMPLING_INSTRUCTIONS_READ_EXTENDED` |
| `SAMPLING_INSTRUCTIONS_U16_COORDINATES` | `cap:SAMPLING_INSTRUCTIONS_U16_COORDINATES` |
| `SAMPLER_YCBCR_TO_RGB` | `cap:SAMPLER_YCBCR_TO_RGB` |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib texture_extension_key
cargo test -p fandhe-silicon-core --doc -- texture_extension_key::
```
