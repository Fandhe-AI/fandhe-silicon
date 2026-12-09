# 描画パスのタイムスタンプの書き込みとパイプライン統計の開始の操作（TASK-840）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-840。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| 問合せの組の種類と添字の照らし `check_query_use` | `crates/core/src/graphics/render_query.rs`（`graphics` モジュールから公開） |
| 使った問合せの数え | `crates/core/src/graphics.rs` の `RenderEncoder`（非公開の欄 `used_queries` と `__backend_use_query`・`__backend_used_query_set_ids`） |

## 種類と添字の照らし

`check_query_use(query_set, expected, index)` は、組の種類が `expected` と違うとき `InvalidArgument` で拒む。種類が合うときは `check_query_index` に組の個数と添字を渡した結果をそのまま返す。種類の照らしが先で、添字が範囲外でも種類が違えば種類の食い違いで拒む。device・状態には触れない。

## 記録先の数え

- `RenderEncoder` は使った（組の識別子, 添字）の対を非公開の欄で持つ。作った時点は空で、`__backend_new_rejected` で作った記録先も空から始まる。
- `__backend_use_query` は対を登録する。同じ対が既にあるときは `InvalidArgument` で拒み、数えは変わらない。同じ組の別の添字、別の組の同じ添字は別の対。
- `__backend_used_query_set_ids` は使った組の識別子を、重ならない形の昇順で返す。
- 数えは記録先ごとで、ある記録先の登録はほかの記録先に影響しない。

## 試験

`crates/core/src/graphics/render_query.rs` の `mod tests` が、種類の違い・添字の境界・2 回目の拒否と数えの不変・記録先ごとの独立・識別子の一覧を確かめる。`check_query_use` の rustdoc に通る例が 1 本ある。

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features graphics --lib graphics::render_query
cargo test -p fandhe-silicon-core --features graphics --doc graphics
make doctest-error-code-check
```
