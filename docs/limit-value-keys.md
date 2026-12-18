# 値を返す鍵と段階を返す鍵（TASK-2543）の所在と一覧

TASK-2543 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2543。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

- ファイル: `crates/core/src/limit_value.rs`
- 公開のパス: `fandhe_silicon_core::limit_value`（feature の条件なし）
- 値の鍵は `ValueKey`、段階の鍵は `FeatureId`。鍵があることは、その能力を使えることを意味しない

## 一覧（2/8）

| 名前 | 型 | 長さ | 中身 |
| ---- | -- | ---- | ---- |
| `XLIMIT_VALUE_KEYS` | `&[ValueKey]` | 47 | `xlimit:` で始まる値の鍵 |
| `SHADER_MODEL_KEYS` | `&[FeatureId]` | 3 | `downlevel:` で始まる段階の鍵 |
| `LIMIT_CAPABILITY_KEYS` | `&[FeatureId]` | 2 | `cap:` で始まる段階の鍵 |

既存の `LIMIT_VALUE_KEYS`・`LIMIT_QUERY_KEYS`・`DOWNLEVEL_QUERY_KEYS`・`FEATURE_QUERY_KEYS`・`CAPABILITY_EXTENSION_KEYS` とは重ならない（module の中の試験が確かめる）。

## 上限の値の型（3/8）

`LimitValue` は上限の値を表す enum で、形は `Integer(u64)`・`Extent { width: u32, height: u32 }`・`Float(f32)`・`Unlimited` の 4 つ。`Unlimited` は数の値を持たない。

- `#[non_exhaustive]` なので、外の crate の `match` にはワイルドカードの腕が要る
- 派生は `Debug`・`Clone`・`Copy`・`PartialEq` まで（`Float` を持つので `Eq` は無い）

## 段階と値の組の型（4/8）

`LimitValueQuery` は段階・非対応の理由・根拠・値の組で、欄は非公開。派生は `Debug`・`Clone`・`Copy`・`PartialEq` まで。

| 口 | 戻り | できる組 |
| -- | ---- | -------- |
| `with_value(level, evidence, value)` | `Result<Self, ContractError>` | 値を持つ組（理由は `None`） |
| `unsupported(reason, evidence)` | `Self` | 段階 `Unsupported`・理由あり・値なし |
| `capture_failed()` | `Self` | 段階 `S0`・ほかの 3 つは `None` |

`with_value` は次の順で最初に外れた 1 件を `InvalidArgument` で返す。

1. 段階が `S0`・`Unsupported`
2. 段階が `S3`〜`S6` で根拠が無い
3. 値が有限でない `Float`

根拠なしの `S1`・`S2`、`Integer(0)`・`Integer(u64::MAX)`、幅と高さが 0 の `Extent`、負の `Float` は通る。

読み出しは `level`・`unsupported_reason`・`evidence`・`value` の 4 つと、3 つの部分を `CapabilityQuery` で返す `query`。
`UNLISTED_LIMIT_VALUE_QUERY` の `query()` は `UNLISTED_FEATURE_QUERY` と等しい。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib limit_value
cargo test -p fandhe-silicon-core --doc limit_value
```
