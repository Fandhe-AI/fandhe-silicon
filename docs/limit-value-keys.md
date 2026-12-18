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

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib limit_value
cargo test -p fandhe-silicon-core --doc -- limit_value::
```
