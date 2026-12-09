# 描画パスのデバッグ用のマーカーとグループの操作（TASK-840）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-840。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| 3 操作の宣言 | `crates/core/src/graphics.rs` の `GraphicsOps`（feature `graphics` の裏） |
| 名前の検査 `check_debug_label` | `crates/core/src/graphics/debug_marker.rs`（`graphics` モジュールから公開） |
| 開いたグループの数え | `crates/core/src/graphics.rs` の `RenderEncoder`（非公開の欄と `__backend_open_groups`・`__backend_push_group`・`__backend_pop_group`） |
| 試験用の device の実装 | `crates/core/src/stub_device.rs` の `impl GraphicsOps for StubGraphics` |
| 問合せの添字の照らし `check_query_index`・遮蔽の offset の計算 `occlusion_offset` | `crates/core/src/graphics/render_query.rs`（`graphics` モジュールから公開） |
| Metal・Vulkan の実装 | `crates/contract/src/backend_metal.rs`・`crates/contract/src/backend_vulkan/graphics.rs` |

## 操作

どれも既定の本体を持たない。実装する側が 3 操作とも実装する。

| 操作 | 引数の型 | 戻り値の型 |
| ---- | -------- | ---------- |
| `insert_debug_marker` | `&mut RenderEncoder`・`&str` | `Result<(), ContractError>` |
| `push_debug_group` | `&mut RenderEncoder`・`&str` | `Result<(), ContractError>` |
| `pop_debug_group` | `&mut RenderEncoder` | `Result<(), ContractError>` |

## 名前の検査

`check_debug_label` は NUL を含む名前を `InvalidArgument` で拒む。空の名前と ASCII 以外の文字は通す。

## 開いたグループの数え

- 数えは記録先ごとで、作った時点は 0。push で 1 増え、pop で 1 減る。
- 開いたグループの無い記録先の pop は `InvalidArgument` で拒み、数えは変わらない。
- ある記録先の pop は、その記録先の push だけを閉じる。

## 試験用の device の返し

3 操作とも、先に記録先を照らし（拒否の値を持つ記録先はその値、別の device の記録先は `DeviceMismatch`、破棄した描画先の記録先は `InvalidArgument`）、次に名前を検査し、数えを更新して `Ok(())` を返す。何も記録しない。拒んだ呼び出しは数えを変えない。

Metal・Vulkan は 3 操作とも引数を照らさず `Unsupported` を返す。

## 問合せの添字と遮蔽の offset

- `check_query_index(set_count, index)` は `index >= set_count` を `InvalidArgument` で拒む。`set_count` が 0 のときは常に拒む。
- `occlusion_offset(index, max_offset)` は `index * QUERY_SIZE`（8）を返す。`max_offset` を超えると `InvalidArgument`、等しいときは通す。数えるときのあふれも `InvalidArgument`。
- どちらも device・状態に触れない。

## 試験

| 内容 | 場所 |
| ---- | ---- |
| 問合せの添字と遮蔽の offset | `crates/core/src/graphics/render_query.rs` の `mod tests` と rustdoc の例 |
| 名前の検査と数え | `crates/core/src/graphics/debug_marker.rs` の `mod tests` |
| 試験用の device の返し | `crates/core/src/stub_device.rs` の `mod tests`（`debug_ops_*`） |
| 3 操作それぞれを欠く `compile_fail,E0046` の例 | `crates/core/src/graphics.rs` の rustdoc、`crates/core/tests/graphics_ops_doctest_shape.rs` |

## 外の crate からの試験

| ファイル | feature | 確かめること |
| -------- | ------- | ------------ |
| `crates/core/tests/graphics_debug_types.rs` | `graphics` | 3 操作と `check_debug_label`・`check_query_index`・`occlusion_offset` の引数と戻り値の型、問合せの 2 関数の境界の入力 |
| `crates/core/tests/graphics_debug_stub.rs` | `test-support` と `graphics` | 試験用の device の 3 操作の返し（生きた記録先・開いたグループの無い pop・NUL を含む名前・別の device の記録先・破棄した描画先の記録先）と記録先ごとの数え |

```bash
cargo test -p fandhe-silicon-core --features graphics --test graphics_debug_types
cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_debug_stub
```

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features test-support,graphics
cargo test -p fandhe-silicon-core --features graphics --doc graphics
make doctest-error-code-check
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan -- -D warnings
```

- 関連: 描画パスの問合せの操作は [render-query-ops.md](render-query-ops.md)（TASK-840）。
