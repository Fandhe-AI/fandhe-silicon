# multiview の view のマスクの型（TASK-2203）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2203。

## 所在

- 実装: `crates/core/src/graphics/multiview.rs`
- 公開のパス: `fandhe_silicon_core::graphics::ViewMask`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型

`ViewMask` は非公開の `u32` を 1 つ持つ。derive は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`。`Default` は無く、構造体式でも作れない。

| 口 | 振る舞い |
| -- | -------- |
| `from_bits(bits)` | ビットをそのまま持つ。失敗しない。0 も作れる |
| `from_view_count(count)` | `count` が 1 から 32 のとき下位 `count` ビットが立つ値（32 は `u32::MAX`）。0 と 33 以上は `InvalidArgument`（文言の頭は `view count must be in 1..=32`） |
| `bits()` | ビットの値 |
| `view_count()` | 立っているビットの数 |
| `highest_view()` | 立っている最上位のビットの位置。0 は `None` |
| `is_full()` | 0 でなく、下位から途切れずにビットが立つとき `true` |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --lib graphics::multiview
cargo test -p fandhe-silicon-core --features graphics --doc graphics::multiview
```
