# Metal の背後実装のコピーの指定の写し（TASK-388）の所在と本リポの現状

コピーの転送元・転送先の指定（`TextureCopySpec`）を Metal の level・slice・`MTLOrigin` へ写す純粋な関数の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-388。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 結果の型 | `crates/contract/src/backend_metal.rs` の `MetalCopyLocation`（`imp` の外。非公開） | 同ファイル |
| 写す関数 | 同ファイルの `texture_copy_location`（`imp` の外。非公開） | 同ファイル |
| cfg | 型・関数・試験とも `target_os = "macos"` と feature `graphics` の組（`MTLOrigin` が macOS 向けの依存の型のため） | 同ファイル |
| 試験の module | `backend_metal::texture_copy_location_tests`。device に触らない | 下の「確かめ方」 |
| 表への照らし | 同ファイルの `resolve_texture_copy`（`imp` の外。非公開。feature `graphics` だけで gate し、macOS 以外でも組める） | 同ファイル |
| device の口 | 同ファイルの `MetalDevice::texture_copy_location`（`imp` の中。非公開） | 同ファイル |
| 照らしの試験の module | `backend_metal::texture_copy_resolve_tests`。device に触らない | 下の「確かめ方」 |
| `unsafe` の個数 | `crates/contract/tests/backend_metal_unsafe_count.rs` の `EXPECTED`（この変更で増減しない） | 同ファイル |

## コピーの指定の写し（1/4）

- 値は `TextureHandle` の問い合わせ（段数・次元・幅・高さ・奥行きまたは層数）だけから決め、Metal を呼ばない。
- 写し:

| 次元 | level | slice | `MTLOrigin` |
| ---- | ----- | ----- | ----------- |
| 1 次元・2 次元 | mip の段 | 原点の z | `(x, y, 0)` |
| 3 次元 | mip の段 | 0 | `(x, y, z)` |

- 検査の順は、mip の段・z・x・y。外れたら `ContractError::InvalidArgument` を返す。文面は `texture_copy_location:` で始まり、外れた欄の名前（`mip_level`・`origin.z`・`origin.x`・`origin.y`）を含む。
    - mip の段は、段数以上で拒む。
    - 原点は、mip の段の大きさ `max(1, v >> mip)` 以上で拒む。1 次元の高さは 1。1 次元・2 次元の z は層数と比べ、段によらない。3 次元の z は mip の段の奥行きと比べる。
- シフトは `checked_shr` で行い、`u32::MAX` の欄でも panic しない。`usize` に収まらない値は切り詰めずに拒む。
- 試験: `whole_maps_to_level_zero_slice_zero_origin_zero`・`d2_mip_and_origin_map_to_level_and_origin`・`d2_array_origin_z_maps_to_slice`・`d3_origin_z_maps_to_origin_z`・`d1_maps_x_and_z_and_rejects_nonzero_y`・`out_of_range_fields_are_rejected_at_the_boundary`・`u32_max_fields_do_not_panic`・`same_descriptor_gives_same_location`。

### 確かめ方

- macOS: `cargo test -p fandhe-silicon-contract --lib --features backend-metal,graphics texture_copy_location_tests`
- Linux: `make darwin-clippy`（試験を含む型検査）

## device の表を引く照らし（2/4）

- `MetalDevice::texture_copy_location` は、コピーの指定を表に照らしてから 1/4 の `texture_copy_location` で写す。Metal の API は呼ばず、表は読むだけで変えない。
- 照らす順:
    1. ロストの後は `DeviceLost`。
    2. テクスチャの device の識別子が自 device と違えば `DeviceMismatch`。表は引かない。
    3. 表に無ければ `InvalidArgument`。文面は `texture_copy_location:` で始まり、欄の名前 `texture` を含む。
    4. 通ったときだけ 1/4 の写しと範囲の検査を行う。
- 試験: `foreign_device_is_a_mismatch_without_looking_up`・`missing_texture_is_invalid_argument_naming_the_operation`・`present_texture_passes`・`foreign_and_missing_is_a_mismatch_first`。

### 確かめ方

- どこでも: `cargo test -p fandhe-silicon-contract --lib --features backend-metal,graphics texture_copy_resolve_tests`
- Linux: `make darwin-clippy`

## device の要る試験（3/4）

- module `backend_metal::imp::texture_copy_device_tests`。すべて `#[ignore]` 付きで、device の要る専用の回でだけ流す。
- 2 次元（mip あり）・2 次元の配列・3 次元・1 次元のテクスチャを device で作り、`MetalDevice::texture_copy_location` の値を、1/4 の写しの規則から組んだ期待と比べる。あわせて、表の Metal のテクスチャの `mipmapLevelCount()`・`arrayLength()`・`depth()`・`width()` が handle の値と合うこと、範囲の外が `InvalidArgument` になることを確かめる。
- 試験: `d2_mip_levels_map_to_level`・`d2_array_layers_map_to_slice`・`d3_origin_z_maps_to_origin_z`・`d1_origin_x_maps_to_x`・`destroyed_texture_is_invalid_argument`（破棄の後は表に無いとして `InvalidArgument`）・`lost_device_is_device_lost`（feature `fault-injection` の下。ロストの後は範囲の外の指定でも `DeviceLost` が先）。

### 確かめ方

- 一覧: `cargo test -p fandhe-silicon-contract --lib --features backend-metal,graphics texture_copy_device_tests -- --list`
- Linux: `make darwin-clippy`
