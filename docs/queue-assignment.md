# 列の割り当て方針と本数の上限（TASK-1880）

割り当て方針・本数の上限の型と、番号を求める状態を持たない関数の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/queue_assignment.rs`。公開のパスは `fandhe_silicon_core::queue_assignment`（feature の条件なし）
- `Device`・`DeviceRequest` はこの module の型を参照しない

## 型と関数

| 名前 | 内容 |
| ---- | ---- |
| `QueueAssignmentPolicy` | `#[non_exhaustive]` の enum。`PerThread`・`PerTask`（既定）・`Single` |
| `QueueAssignmentInputs` | 欄 `creation_index`・`thread_index`（どちらも `u64`） |
| `QueueAssignmentPolicy::key(self, inputs) -> u64` | `PerTask` は `creation_index`、`PerThread` は `thread_index`、`Single` は 0 |
| `QueueAssignment` | 欄 `policy`・`max_lanes: NonZeroU64`。`Default` は `PerTask`・128 |
| `QueueAssignment::lane_count(self, available: Option<NonZeroU64>) -> NonZeroU64` | 上限と `available` の小さい方。`None` は上限 |
| `lane_index(key: u64, count: NonZeroU64) -> u64` | `key % count`。戻り値は常に `count` より小さい |

- 上限・下位の数は `NonZeroU64` で、0 は型で表せない
- 関数は状態を持たず、時刻・スレッドの id・乱数を読まない。採番・計数もしない（番号は呼び手が引数で渡す）
- 失敗する入力が型に無いので `Result` を返さない

## 試験の入力と期待

所在は `crates/core/tests/queue_assignment.rs`。期待はリテラルか、`%` を使わず 0 から数えて下位の数に達したら 0 に戻す数え方で書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 既定 | `QueueAssignment::default()` → `PerTask`・128 |
| 0 を表せない | `NonZeroU64::new(0)` は `None`。上限・下位の数・`available` の型は `NonZeroU64` |
| 方針の型 | 3 値は互いに異なる。全値の後の `_` の腕が `unreachable_patterns` にならない |
| 鍵 | 0・1・127・128・`u64::MAX` の全組 → 方針ごとの欄、`Single` は 0。使わない欄を変えても変わらない |
| 下位の数 | 上限 1..=64 × `available`（`None` と 1..=64）→ 小さい方。片方だけ `u64::MAX` の組も |
| 余りの総当たり | 下位の数 1..=256 × 鍵 0..=1024 → 数え方と一致し、下位の数より小さい |
| 余りの端の値 | 数 128・1・2・3・10・`u64::MAX` の端の鍵をリテラルで照らす |
| 上限を超える列 | 既定で作った順 0..=300 → 0〜127 は互いに異なり、128 は 0 と、129 は 1 と同じ |
| スレッドごと | 作った順を変えても同じ番号 |
| 1 本 | `Single` はどの入力・上限でも 0 |
| 組ごとの数え | 組ごとに 0 から数え、互いに影響しない |
| 決まった値 | 同じ入力を 2 回 → 同じ番号 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test queue_assignment
cargo test -p fandhe-silicon-core --doc queue_assignment
make public-name-check
```
