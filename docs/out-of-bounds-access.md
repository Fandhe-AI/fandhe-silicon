# 範囲外のアクセスの保証の鍵と階の型（TASK-1586）の所在と本リポの現状

TASK-1586 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1586。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 鍵と階の型（2/6）

### 所在

- ファイル: `crates/core/src/out_of_bounds_access.rs`
- 公開のパス: `fandhe_silicon_core::out_of_bounds_access`（feature の条件なし）
- 鍵は `FeatureId` の `pub const` で 5 件。一覧は `OUT_OF_BOUNDS_ACCESS_KEYS`（長さ 5・下の表の順）
- 一覧は `FEATURE_QUERY_KEYS`（79 件）とは別で、重ならない

| 定数 | 文字列 |
| ---- | ------ |
| `OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED` | `cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED` |
| `OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO` | `cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO` |
| `OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO` | `cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO` |
| `OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING` | `cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING` |
| `OUT_OF_BOUNDS_ACCESS_PER_PIPELINE` | `cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE` |

### 階の型

| 型 | 値（弱い順） |
| -- | ------------ |
| `BufferOutOfBoundsTier` | `Baseline`・`ZeroOrDiscard` |
| `ImageOutOfBoundsTier` | `Baseline`・`ZeroRead` |

- 2 つとも `non_exhaustive` で、`Ord` は宣言の順
- `is_at_least(self, floor)` は `self >= floor`
- バッファ側と画像側は別の型で、互いの比較・変換は無い
- `Baseline` より弱い値は無い

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib out_of_bounds_access
cargo test -p fandhe-silicon-core --doc -- out_of_bounds_access::
```
