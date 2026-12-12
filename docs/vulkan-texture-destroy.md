# Vulkan の背後実装のテクスチャの破棄（TASK-402）の所在と本リポの現状

TASK-402 の作業のうち、Vulkan の背後実装のテクスチャの破棄の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-402。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 破棄の入口 | `crates/contract/src/backend_vulkan/texture.rs` の `impl TextureOps for VulkanDevice` の `destroy_texture`。`TextureHandle` を値で受け、戻り値は無い | `git grep -n "fn destroy_texture" -- crates/contract/src/backend_vulkan/texture.rs` |
| 表 | `Buffers` の欄 `textures`（`TextureTable`）。バッファの表と同じ錠の中にあり、識別子は 1 から払い出して再利用しない | `git grep -n "struct TextureTable" -- crates/contract/src/backend_vulkan/texture.rs` |
| 確保の数 | `Buffers::in_use_allocations()`。テクスチャ 1 件で 1 つ数える | `git grep -n "fn in_use_allocations" -- crates/contract/src/backend_vulkan.rs` |
| 試験の module | `texture.rs` の末尾の `texture_destroy_device_tests` | `git grep -n "mod texture_destroy_device_tests" -- crates/contract/src/backend_vulkan/texture.rs` |
| unsafe の個数 | `backend_vulkan_unsafe_count` の期待は変わらない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` |

## テクスチャの破棄と device の要る試験（1/4）

### 破棄の動き

| 順 | 動き |
| -- | ---- |
| 1 | 錠を取る |
| 2 | handle の device の識別子が自分の device と同じかを照らす |
| 3 | 払い出しの世代と識別子が表の項目と一致するかを照らす |
| 4 | 表から外す |
| 5 | image を壊し（`destroy_image`）、メモリを解放する（`free_memory`） |

- 錠は解放が終わるまで持つ。
- 別の device の handle と表に無い handle は何もしない（panic しない）。
- `Result` を返さない。

### 観測の方法

各試験は自分の device を開く。表の件数（`textures.len()`）・識別子の有無（`map.contains_key`）・確保の数（`in_use_allocations()`）を、作る前・作った後・破棄の後に引いて比べる。
`create_texture` が `Unsupported` を返す device では、試験はそこで抜ける。

### 試験

どの試験も `#[ignore = "requires a Vulkan device"]` 付き。

| 試験 | 照らす値 |
| ---- | -------- |
| `destroyed_texture_leaves_the_table_and_releases_the_memory` | 作って破棄すると、表の件数と確保の数が 1 ずつ減り、その識別子が表に無い。件数と確保の数は作る前に戻る |
| `other_textures_stay_after_one_is_destroyed` | 2 つ作って 1 つを破棄すると、残した 1 つは表にあり、確保の数は 1 だけ減る。残した 1 つも破棄すると、表は空で、確保の数は作る前に戻る |

### 確かめ方

device のある環境だけで流す。通常の実行（`--ignored` なし）では数えられるだけで、流れない。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib texture_destroy_device_tests
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib texture_destroy_device_tests -- --list --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## 受け付けない handle の破棄と識別子の再利用の device の要る試験（2/4）

### 受け付けない handle の動き

`destroy_texture` は、次のどれでも表も確保の数も変えず、panic しない。

| handle | 外れる照らし |
| ------ | ------------ |
| 別の device の handle | device の識別子の照らし |
| 表に無い識別子（`u64::MAX`・0） | 世代と識別子の照らし |
| 払い出しの世代と違う世代 | 世代と識別子の照らし |
| 破棄した後の同じ識別子 | 世代と識別子の照らし（表に項目が無い） |

識別子は表の `last_id` から 1 ずつ払い出し、破棄しても再利用しない。このため、破棄した識別子の偽の handle は、後から作ったテクスチャの項目に当たらない。

### 試験

どの試験も `#[ignore = "requires a Vulkan device"]` 付き。偽の handle は破棄の前に取り出した世代・識別子・device の識別子から `__backend_new` で作る。

| 試験 | 照らす値 |
| ---- | -------- |
| `foreign_and_unknown_texture_destroy_changes_nothing` | 2 つの device に 1 つずつ作る（識別子は同じで device の識別子が違う）。一方に他方の handle・表に無い識別子・世代違いの handle を渡しても、両方の表の件数と確保の数が変わらない。後始末で作る前に戻る |
| `repeated_texture_destroy_changes_nothing` | 破棄した識別子の偽の handle での再度の破棄で、表と確保の数が変わらない。破棄の後に作った別のテクスチャは識別子が違い、同じ偽の handle の破棄の後も表に残る |
| `texture_ids_are_not_reused_after_destroy` | 作る → 破棄 → 作るで、2 つ目の識別子が 1 つ目より大きい |

### 確かめ方

1/4 の確かめ方と同じコマンドで、`-- --list --ignored` が module の 5 本を数える。

## 描画先の破棄のロストの後の device の要る試験（3/4）

### 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 破棄の入口 | `crates/contract/src/backend_vulkan/graphics.rs` の `destroy_offscreen_target`。`RenderTargetHandle` を値で受け、戻り値は無い | `git grep -n "fn destroy_offscreen_target" -- crates/contract/src/backend_vulkan/graphics.rs` |
| 表 | `Buffers` の欄 `targets`（`TargetTable`）。識別子は 1 から払い出して再利用しない | `git grep -n "struct TargetTable" -- crates/contract/src/backend_vulkan/graphics.rs` |
| 確保の数 | `Buffers::in_use_allocations()`。描画先 1 件で 1 つ数える | `git grep -n "fn in_use_allocations" -- crates/contract/src/backend_vulkan.rs` |
| 試験の module | `graphics.rs` の末尾の `target_destroy_lost_device_tests`。cfg は `graphics` と `fault-injection` の両方が有効なとき | `git grep -n "mod target_destroy_lost_device_tests" -- crates/contract/src/backend_vulkan/graphics.rs` |

### 破棄の動き

錠を取り、device の識別子を照らし、払い出しの世代と識別子を照らして、表から外し、view・image・メモリを解放する。
照らす世代は払い出したときの世代で、device の今の世代は見ない。このため、ロストの後も、ロストの前に作った描画先を解放する。
別の device の handle と表に無い handle は何もしない。`Result` を返さない。

### ロストのさせ方と観測の方法

ロストは `inject(fault_hooks(), HookFault::DeviceLost(DeviceLostReason::Unknown))` で起こす。
各試験は `Profile::Graphics` で自分の device を開き、表の件数・`map.contains_key`・`in_use_allocations()` を、作る前・ロストの後・破棄の後に引いて比べる。件数は作る前の値との差で照らす。
描画先を作れない device（`Unsupported`）では、試験はそこで抜ける。

### 試験

どの試験も `#[ignore = "requires a Vulkan device"]` 付き。

| 試験 | 照らす値 |
| ---- | -------- |
| `target_made_before_the_loss_is_released_by_destroy_after_it` | 作った後にロストにし、破棄すると、表の件数と確保の数が 1 ずつ減って作る前に戻り、その識別子が表に無い |
| `destroying_after_the_loss_twice_changes_nothing` | ロストの後、同じ値の handle で 2 回破棄しても、2 回目は表も確保の数も変えず panic しない。色と深度の組は、ロストの後に 1 つずつ破棄すると 1 ずつ減り、色の識別子が表から消えても深度は残り、両方で作る前に戻る |

### 確かめ方

device のある環境だけで流す。通常の実行（`--ignored` なし）では数えられるだけで、流れない。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib target_destroy_lost_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib target_destroy_lost_device_tests -- --list --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

`-- --list --ignored` は module の 2 本を数える。
