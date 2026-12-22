# 名前を付けた group と rank

TASK-1801。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 型と単体試験 | `crates/core/src/collective.rs` |
| 公開テスト | `crates/core/tests/collective_group.rs` |
| 公開のパス | `fandhe_silicon_core::collective::{CollectiveGroup, CollectiveParticipant}` |
| feature | 型は条件なし。公開テストは `test-support` |

## 口

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `CollectiveGroup::new` | `&str`・`&[&dyn Device]` | group。rank はスライスの添字 |
| `CollectiveGroup::name` | group | 名前 |
| `CollectiveGroup::size` | group | device の数（`u32`） |
| `CollectiveGroup::participant` | rank | `CollectiveParticipant` |
| `CollectiveParticipant::rank` | 参加者 | rank |
| `CollectiveParticipant::group_size` | 参加者 | device の数 |

- `CollectiveGroup<'d>` のフィールドは `&'d dyn Device` の列。借用中の `destroy` は `E0505`（rustdoc の例）。
- `name` の一意性は調べない。`participant` は `&self` を取る（`ranks_and_names_may_be_repeated`）。
- `Metal` と `Cuda` が混じる列を受ける（`equal_generations_on_different_backends_are_distinct_devices`）。
- 重複の判定の鍵は `(backend(), generation())`（同上・`the_same_device_twice_is_rejected`）。
- `Debug` の出力のフィールドは `name` と `size`（`debug_shows_only_the_name_and_the_size`）。

## 拒否

`errors_follow_the_check_order` が示す重なりの順は、`Unsupported`・`DeviceLost`・重複の `InvalidArgument` の 3 つの間（この順に先のものが返る）。

| 条件 | 返し |
| ---- | ---- |
| `name.is_empty()` | `InvalidArgument` |
| `devices.is_empty()` | `InvalidArgument` |
| `u32::try_from(devices.len())` が失敗 | `InvalidArgument` |
| `backend()` が `Vulkan`・`Dx12Compute` | 添字が最小のものの `Unsupported { op: "collective_group", backend }` |
| 2 回の `generation()` が不一致 | `DeviceLost`（2 回目の値） |
| `(backend(), generation())` が一致する 2 要素 | `InvalidArgument`（文言に 2 つの添字） |

`participant` は `rank >= size` に `InvalidArgument` を返す。空の名前を除き、`InvalidArgument` の文言には group の名前が入る。

## 試験

| 試験 | 示す動き |
| ---- | -------- |
| `ranks_follow_the_given_order` | rank が渡した並びの順になる |
| `empty_name_and_empty_list_are_rejected` | 空の名前と空の並びを拒む |
| `the_same_device_twice_is_rejected` | 同じ device の重複を拒み、その後は同じ device で作れる |
| `vulkan_and_dx12_devices_are_unsupported` | `Vulkan`・`Dx12Compute` が混じると `Unsupported` |
| `equal_generations_on_different_backends_are_distinct_devices` | 背後実装が違えば、世代が同じでも別の device |
| `a_generation_that_changes_is_device_lost` | 世代が変わる device は `DeviceLost` |
| `a_rank_not_less_than_the_size_is_rejected` | `rank >= size` を拒み、文言に名前が入る |
| `ranks_and_names_may_be_repeated` | 同じ rank と同じ名前を繰り返せる |
| `debug_shows_only_the_name_and_the_size` | `Debug` に adapter の名前が出ない |
| `errors_follow_the_check_order` | 重複より `Unsupported`・`DeviceLost` が先に返る |
| `separately_created_stub_devices_are_distinct` | 別々に作った `StubDevice` は別の device |

長さの変換の境界は `collective.rs` の単体試験で確かめる。

## 確かめ方

- `cargo test -p fandhe-silicon-core --features test-support --test collective_group`
- `cargo test -p fandhe-silicon-core --lib collective`
- `cargo test -p fandhe-silicon-core --doc collective`
