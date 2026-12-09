# 描画パスの問合せの組の種類と添字の照らしと記録先の数え（TASK-840）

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

## タイムスタンプの書き込みとパイプライン統計の開始の操作（6/8）

### 所在

| 内容 | 場所 |
| ---- | ---- |
| 必須の 2 操作 `write_timestamp`・`begin_pipeline_statistics_query`（既定の本体は無い） | `crates/core/src/graphics.rs` の `GraphicsOps` |
| 試験用の device の返し・`submit_render` の組の生存の照らし | `crates/core/src/stub_device.rs` の `StubGraphics` |
| Metal・Vulkan の返し | `crates/contract/src/backend_metal.rs`・`crates/contract/src/backend_vulkan/graphics.rs` |

2 操作とも `(&self, &mut RenderEncoder, &QuerySetHandle, u32) -> Result<(), ContractError>`。`QuerySetOps::write_timestamp`（`CommandEncoder` を受ける別の trait の操作）とは別で、互いに数えない。

### 試験用の device

- 問合せの組の表は device の `query_sets()` と描画の口で共有する。`StubGraphics::new` だけで作ったときは自分の空の表を持つ。
- `write_timestamp` は、記録先（拒否の値・別の device・破棄した描画先）、組（別の device は `DeviceMismatch`、世代・表・種類・個数の違いは `InvalidArgument`）、`check_query_use`（種類は `Timestamp`）、同じ（組, 添字）の 2 回目の順に照らし、通れば何も記録せず `Ok(())` を返す。拒んだ呼び出しは数えを変えない。
- `begin_pipeline_statistics_query` は記録先を照らした後、組と添字を見ずに `Unsupported` を返す。
- `submit_render` は、既存の照らしの後に、記録先が使った組が表に無ければ印を払い出さず `InvalidArgument` を返す。表の錠は印の払い出しの後まで持つ。

### Metal・Vulkan

2 操作とも引数を照らさず `Unsupported { op: <操作名>, .. }` を返す。

### 試験

`crates/core/src/stub_device.rs` の `mod tests` が上の照らしの順・数え・拒否で印が進まないことを確かめる。`crates/core/tests/graphics_ops_doctest_shape.rs` が必須の操作の数（28）と `compile_fail,E0046` の例の数（17）を確かめ、`GraphicsOps` の rustdoc に 2 操作それぞれを欠く例がある。

```bash
cargo test -p fandhe-silicon-core --features test-support,graphics --lib stub_device
cargo test -p fandhe-silicon-core --features graphics --test graphics_ops_doctest_shape --test graphics_types
cargo test -p fandhe-silicon-core --features graphics --doc graphics
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan -- -D warnings
make darwin-clippy
```

## 外の crate からの試験（7/8）

公開のパスだけを使う統合テスト 2 本で、2 操作と `check_query_use` の型と返しを外から固定する。

| ファイル | feature | 確かめること |
| -------- | ------- | ------------ |
| `crates/core/tests/graphics_query_ops_types.rs` | `graphics` | 2 操作と `check_query_use` の引数と戻りの型、種類違い・添字の境界の入力 |
| `crates/core/tests/graphics_query_ops_stub.rs` | `test-support`・`graphics` | 書き込みの受理と 2 回目の拒否、別の device の記録先と組の拒否、破棄した組・描画先の拒否、統計の開始の `Unsupported`、破棄した組を使った記録の投入の拒否 |

```bash
cargo test -p fandhe-silicon-core --features graphics --test graphics_query_ops_types
cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_query_ops_stub
```
