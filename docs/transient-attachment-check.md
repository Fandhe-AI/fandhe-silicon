# 一時的な描画先を描画パスに置くときの検査（TASK-1942）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1942。

## 所在

- 実装: `crates/core/src/graphics/transient_attachment.rs`
- 試験: `crates/core/tests/graphics_transient_attachment.rs`
- 公開のパス: `fandhe_silicon_core::graphics::check_transient_attachments`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）
- 描画パスの記述子の型は [render-pass-descriptor.md](render-pass-descriptor.md)、テクスチャの作成の記述子の検査は [texture-descriptor-check.md](texture-descriptor-check.md)

## 入力と返し

- 引数は `&RenderPassDescriptor` と、対象（`&AttachmentSource`）ごとの `TextureUsage` を返す関数 `usage`。返しは `Result<(), ContractError>`。
- 対象が一時的な描画先かは、`usage` が返した値に `TextureUsage::TRANSIENT_ATTACHMENT` が含まれるかで決まる。handle の `usage()` の値では決まらない。
- 照らすのは一時的な描画先の対象だけ。状態を持たない。
- `usage` の `Err` はそのまま返し、以後は `usage` を呼ばない。

## 照らす順

色（枠の順）、深度、ステンシル、解決先（枠の順）の順に照らす。

- `usage` は置いた対象ごとに 1 回呼ぶ。深度とステンシルに同じ handle を置くと 2 回呼ぶ。`None` の枠では呼ばない。
- 最初に当たった 1 件で返す。
- 1 つの対象の中では load を store より先に照らす。

## 拒む入力と文の頭

どれも `InvalidArgument`。

| 対象 | 一時的な描画先で拒む場合 | 文の頭 |
| ---- | ------------------------ | ------ |
| 色・深度・ステンシル | load が `Clear`・`DontCare` のどちらでもない | `transient attachment must be cleared or marked as don't care on load` |
| 色・深度・ステンシル | store が `Discard` でない | `transient attachment must be discarded on store` |
| 深度・ステンシル | 操作（`depth_ops`・`stencil_ops`）が `None` | `transient attachment must have load and store operations` |
| 色の解決先 | 解決先が一時的な描画先（色の load・store に依らない） | `transient attachment must not be a resolve target` |

文の頭の後ろには `: ` と対象が続く（`color attachment N`・`depth attachment`・`stencil attachment`・`resolve target N`。N は枠の番号）。

通る入力の例は次のとおり。

- load が `Clear` か `DontCare` で、store が `Discard`
- 一時的な描画先を解決の元にし（load と store は上の組）、解決先は一時的でない
- 一時的でない対象は、load・store のどの組でも通る

## 試験

`crates/core/tests/graphics_transient_attachment.rs`（feature `graphics`）。公開のパスだけを使う。

| 試験 | 確かめること |
| ---- | ------------ |
| `color_load_store_combinations` | 一時的な色で load 3 値と store 2 値の 6 組。通るのは `Clear`・`DontCare` と `Discard` の 2 組で、ほかは表の文で拒む |
| `depth_load_store_combinations` | 一時的な深度で同じ 6 組 |
| `stencil_load_store_combinations` | 一時的なステンシルで同じ 6 組 |
| `transient_depth_and_stencil_require_operations` | 一時的な深度・ステンシルは、操作が `None` だと拒む |
| `only_the_transient_side_of_depth_and_stencil_is_checked` | 深度とステンシルの片方だけが一時的なとき、他方の操作が `Load`・`Store` の組でも `None` でも通る |
| `transient_resolve_target_is_rejected` | 解決先が一時的な描画先だと、色の load・store の 2 通りのどちらでも拒む |
| `transient_resolve_source_is_allowed` | 一時的な色を解決の元にし、解決先が一時的でないと通る |
| `non_transient_attachments_accept_every_combination` | 一時的でない色・深度・ステンシルは、描画先の handle と texture の view の両方で、load・store の全部の組が通る。深度・ステンシルは `None` も通る |
| `the_first_violation_wins` | load と store の両方に当たると load の文。複数の対象に当たると、色、深度、ステンシル、解決先の順で最初の 1 件 |
| `usage_is_called_once_per_target_in_order` | `usage` が色、深度、ステンシル、解決先の順に、置いた対象ごとに 1 回呼ばれる |
| `a_usage_error_is_returned_as_is_and_stops_the_check` | `usage` の `Err` がそのまま返り、以後は呼ばれない |
| `the_returned_usage_decides_not_the_handle_usage` | handle の `usage()` と `usage` の返す値が食い違うとき、返す値で決まる |
| `empty_and_none_slots` | 色が空の記述子では `usage` を呼ばずに通る。`None` の枠が混ざるとき、文の枠の番号は記述子の枠の番号 |
| `the_same_input_gives_the_same_result` | 同じ入力を 2 回照らすと同じ結果 |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_transient_attachment
cargo test -p fandhe-silicon-core --features graphics --doc transient_attachment
```

## 完了の条件の確かめ（12/12）

引くコミットは `1c87f7316b8777320efedfae028a56964f26b75b`。実装と試験の 2 ファイルは、11/12 の squash `2eb040aac514690c00615c6de838ee2342b61940` との差が無い。

| 確かめる項目 | 方法 | 結果 |
| ------------ | ---- | ---- |
| 関数の定義と再公開 | `git grep -nE '^pub fn check_transient_attachments\b' -- crates`、`grep -n 'transient_attachment' crates/core/src/graphics.rs` | 定義 1 件。`mod` と `pub use` が各 1 件 |
| 外の crate からの試験 | `--test graphics_transient_attachment` | 14 passed・0 failed・0 ignored |
| doctest | `--doc transient_attachment` | 2 passed・0 failed・0 ignored |
| `unsafe` | `grep -c unsafe`（2 ファイル） | 2 ファイルとも 0 件 |
| `#[ignore]` | `grep -cE '^ *#\[ignore'`（2 ファイル） | 2 ファイルとも 0 件 |
| 依存の差 | `git show --stat 2eb040aa`、`git show 2eb040aa -- crates/core/Cargo.toml` | ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml` は差 0。`crates/core/Cargo.toml` は `[[test]]` の 1 項目の追加 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 11/12 の PR | #22855 |
| 11/12 の squash | `2eb040aac514690c00615c6de838ee2342b61940` |
| 11/12 を祖先に持つ main の push の run | `51085731230` |
| run の head | `e3bde0d7ab4ce794c7182788822a5c1ba8e2f57d` |
| 結論 | success |

11/12 の squash 自身の push の run（`51070153932`）の結論は cancelled。
