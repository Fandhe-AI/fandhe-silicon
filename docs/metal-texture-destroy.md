# Metal の背後実装の描画先の破棄（TASK-387）の所在と本リポの現状

Metal の背後実装の `destroy_offscreen_target` が、描画先を device の表から外して資源を手放す動きの、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-387。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 破棄の実装 | `crates/contract/src/backend_metal.rs` の `imp` の中の `impl GraphicsOps for MetalDevice` の `destroy_offscreen_target` | 同ファイル |
| 描画先の表 | 同ファイルの `TargetTable`（識別子から項目への表と、次に払い出す識別子）。device の `lock_targets` で引く | 同ファイル |
| device の要る試験 | `imp::texture_destroy_device_tests`（`#[cfg(all(test, feature = "graphics"))]`。各試験は `#[ignore]` 付き） | 下の「確かめ方」 |

## 描画先の破棄の試験（1/5）

`destroy_offscreen_target` は、handle の device の識別子を自分のものと照らし、一致したときだけ自分の表から識別子の項目を外して落とす。
識別子は再利用しない。表の項目はテクスチャを 1 つ持つので、項目を落とすとその参照が 1 つ減る。

観測は次の 2 つで行う。

- 表の件数と、識別子の有無（`map.len()`・`contains_key`）
- 破棄の前に表の項目のテクスチャを `clone()` で取り、破棄の前後の `retainCount()` の差（絶対値は見ない）

| 試験 | 確かめる動き |
| ---- | ------------ |
| `destroyed_target_leaves_the_table_and_releases_the_texture` | 64×64・`Rgba8Unorm` の描画先を破棄すると、表の件数が 1 減り、識別子が表から消え、テクスチャの参照が 1 減る |
| `destroyed_target_is_rejected_and_others_stay_usable` | 破棄した描画先の handle で `create_render_encoder` を呼ぶと、`create_render_encoder: ` で始まる文言の `InvalidArgument` で拒まれ、識別子は 0、記録先の表の件数は変わらない。残した描画先では通る |

## 受け付けない handle の破棄の試験（2/5）

`destroy_offscreen_target` は、handle の device の識別子が自分のものと違えば何もしない。同じでも、表に無い識別子なら何も外さない。どちらも panic しない。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `foreign_target_handle_changes_nothing` | 識別子が同じ 2 つの device で、別の device の handle を破棄に渡しても、両方の表の件数・項目・テクスチャの参照の数は変わらない。元の device で記録先を作れる |
| `unknown_and_repeated_destroy_changes_nothing` | 識別子 `u64::MAX`・0、破棄済みの識別子の handle を破棄しても、件数と次に払い出す識別子は変わらない。後から作った描画先の項目とテクスチャの参照の数も変わらず、記録先を作れる |

## 色と深度の組の破棄と識別子の払い出しの試験（3/5）

色と深度は表の別々の項目で、`destroy_offscreen_target` は渡した handle の項目だけを外す。表は識別子を戻さないので、次に払い出す識別子は破棄で変わらない。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `color_and_depth_pair_are_destroyed_one_by_one` | 色を破棄すると件数が 1 減って深度は残り、テクスチャの参照は色だけ 1 減る。破棄した色の handle と深度で `create_render_encoder_with_depth` を呼ぶと、`create_render_encoder_with_depth: ` で始まる文言の `InvalidArgument` で拒まれ、識別子は 0、記録先の表の件数は変わらない。深度を破棄するとさらに 1 減り、深度の参照も 1 減る |
| `target_ids_are_not_reused_after_destroy` | 破棄の前後で次に払い出す識別子は変わらず、後から作った描画先の識別子は前のものより大きい |

## テクスチャの破棄の試験（4/5）

`impl TextureOps for MetalDevice` の `destroy_texture` は、handle の device の識別子を自分のものと照らし、一致したときだけ device の `lock_textures` の表から識別子の項目を外して落とす。
識別子は再利用しない。表の項目はテクスチャそのものなので、項目を落とすとその参照が 1 つ減る。

観測は、件数・`contains_key`・次に払い出す識別子（`next_id`）と、破棄の前に `clone()` で取ったテクスチャの `retainCount()` の差で行う。テクスチャは 8×8・`Rgba8Unorm`・`TEXTURE_BINDING` の 2 次元で作る。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `destroyed_texture_leaves_the_table_and_releases_the_texture` | 破棄すると、表の件数が 1 減り、識別子が表から消え、テクスチャの参照が 1 減る |
| `foreign_unknown_and_repeated_texture_destroy_changes_nothing` | 識別子が同じ 2 つの device で、別の device の handle、識別子 `u64::MAX`・0、破棄済みの識別子の handle を破棄しても、件数と次に払い出す識別子・項目・参照の数は変わらず panic しない。元の device の本物の handle は破棄できる |
| `texture_ids_are_not_reused_after_destroy` | 破棄の前後で次に払い出す識別子は変わらず、後から作ったテクスチャの識別子は前のものより大きい |

## 確かめ方

device の要る試験は device に触る。宣言の一覧は device を使わずに出せる。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_destroy_device_tests -- --list --ignored
```

device の要る試験を流すコマンド（device の要る試験の流し方に従う回でだけ流す）。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_destroy_device_tests -- --ignored
```

Linux では `imp` が cfg で外れるので、新しい module の型検査は `make darwin-clippy` で行う。
