# 能力の拡張の鍵（TASK-2496）の所在と一覧

TASK-2496 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2496。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

- ファイル: `crates/core/src/capability_extension_key.rs`
- 公開のパス: `fandhe_silicon_core::capability_extension_key`（feature の条件なし）
- 鍵は静的な定数（`FeatureId`）で、能力問合せの口へ渡して使う。鍵があることは、その機能を使えることを意味しない

## 一覧

| 名前 | 長さ | 中身 |
| ---- | ---- | ---- |
| `SUBGROUP_SET_KEYS` | 7 | subgroup 演算の集合の鍵（`feature:SUBGROUP.` で始まる） |
| `CAPABILITY_EXTENSION_KEYS` | 93 | `cap:` で始まる鍵。`texture_extension_key`・`out_of_bounds_access` の既存の定数も同じ値のまま並ぶ |
| `CAPABILITY_ENTRY_KEYS` | 14 | `CAPABILITY_EXTENSION_KEYS` の部分列（順は同じ） |

既存の `FEATURE_QUERY_KEYS` とは重ならない。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib capability_extension_key
cargo test -p fandhe-silicon-core --doc -- capability_extension_key::
```
