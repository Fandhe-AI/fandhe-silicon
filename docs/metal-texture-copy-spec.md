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
