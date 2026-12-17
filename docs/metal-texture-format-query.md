# Metal の背後実装の形式の鍵の問合せの値（TASK-1315）の所在と本リポの現状

TASK-1315 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` が形式の鍵（`texformat:`）に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1315。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 形式の鍵の表 | `crates/contract/src/backend_metal.rs` の `METAL_TEXTURE_FORMAT_TABLE`（114 行）。機能の表 `METAL_FEATURE_TABLE` とは別の静的な表 | `grep -n 'METAL_TEXTURE_FORMAT_TABLE' crates/contract/src/backend_metal.rs` |
| 引き分け | 同じファイルの `metal_capability_of`。鍵は `FeatureId` の完全一致で引く | `grep -n 'fn metal_capability_of' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate`（`MetalRule::AppleFamily`・`MetalRule::BcCompression`） | `grep -n 'fn metal_evaluate' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `texture_format_key_tests` module の 3 本（どの OS でも流れる） | [8 ビット系の頁](metal-texture-format-query-8bit.md)の「確かめ方」 |
| 15 鍵の値の device に触らない試験（2/4） | `backend_metal.rs` の `texture_format_capture_tests` module（どの OS でも流れる） | [8 ビット系 15 鍵の値の device に触らない試験（2/4）](metal-texture-format-query-8bit.md) |
| 15 鍵の問合せと作成の device の要る試験（3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（`[[test]]` の feature は `backend-metal`・`graphics`・`test-support`。cfg は `target_os = "macos"`） | [8 ビット系 15 鍵の問合せと作成の device の要る試験（3/4）](metal-texture-format-query-8bit.md) |
| 13 鍵の値の device に触らない試験（TASK-1317 の 2/4） | `backend_metal.rs` の `texture_format_wide_packed_capture_tests` module（どの OS でも流れる） | [32 ビット系・詰め形式 13 鍵の値の device に触らない試験（TASK-1317 の 2/4）](metal-texture-format-query-32bit-packed.md) |
| 16 ビット系 15 鍵の値の device に触らない試験（TASK-1316 の 2/4） | `backend_metal.rs` の `texture_format_sixteen_bit_capture_tests` module（どの OS でも流れる。作成の計画との一致の試験は feature `graphics` のとき） | [16 ビット系 15 形式の鍵の表と値の device に触らない試験（TASK-1316 の 2/4）](metal-texture-format-query-16bit.md) |
| BC 14 鍵の値の device に触らない試験（TASK-1319 の 2/4） | `backend_metal.rs` の `texture_format_bc_capture_tests` module（どの OS でも流れる。作成の計画との一致の試験は feature `graphics` のとき） | [BC 14 形式の鍵の表と値の device に触らない試験（TASK-1319 の 2/4）](metal-texture-format-query-bc.md) |
| ETC2・EAC 10 鍵と ASTC 42 鍵の値の device に触らない試験（TASK-1320 の 2/4） | `backend_metal.rs` の `texture_format_etc2_eac_astc_capture_tests` module（どの OS でも流れる。作成の計画との一致の試験は feature `graphics` のとき） | [ETC2・EAC 10 形式と ASTC 42 組の鍵の表と値の device に触らない試験（TASK-1320 の 2/4）](metal-texture-format-query-etc2-eac-astc.md) |
| depth-stencil 5 鍵の値の device に触らない試験（TASK-1321 の 2/4） | `backend_metal.rs` の `texture_format_depth_stencil_capture_tests` module（どの OS でも流れる。作成の計画との一致の試験は feature `graphics` のとき） | [depth-stencil 5 形式の鍵の表と値の device に触らない試験（TASK-1321 の 2/4）](metal-texture-format-query-depth-stencil.md) |
| 13 鍵の問合せと作成の device の要る試験（TASK-1317 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | [32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験（TASK-1317 の 3/4）](metal-texture-format-query-32bit-packed.md) |
| 16 ビット系 15 鍵の問合せと作成の device の要る試験（TASK-1316 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | [16 ビット系 15 鍵の問合せと作成の device の要る試験（TASK-1316 の 3/4）](metal-texture-format-query-16bit.md) |
| BC 14 鍵の問合せと作成の device の要る試験（TASK-1319 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | [BC 14 鍵の問合せと作成の device の要る試験（TASK-1319 の 3/4）](metal-texture-format-query-bc.md) |
| ETC2・EAC 10 鍵と ASTC 42 鍵の問合せと作成の device の要る試験（TASK-1320 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | [ETC2・EAC 10 鍵と ASTC 42 鍵の問合せと作成の device の要る試験（TASK-1320 の 3/4）](metal-texture-format-query-etc2-eac-astc.md) |
| depth-stencil 5 鍵の問合せと作成の device の要る試験（TASK-1321 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | [depth-stencil 5 鍵の問合せと作成の device の要る試験（TASK-1321 の 3/4）](metal-texture-format-query-depth-stencil.md) |

## 主題ごとの頁

形式の組ごとの鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめは、次の頁に分けてある。

| 頁 | 内容 |
| -- | ---- |
| [metal-texture-format-query-8bit](metal-texture-format-query-8bit.md) | 8 ビット系 15 形式の表・試験・完了の条件の確かめ |
| [metal-texture-format-query-32bit-packed](metal-texture-format-query-32bit-packed.md) | 32 ビット系・詰め形式 13 形式の表・試験・完了の条件の確かめ |
| [metal-texture-format-query-16bit](metal-texture-format-query-16bit.md) | 16 ビット系 15 形式の表・試験・完了の条件の確かめ |
| [metal-texture-format-query-bc](metal-texture-format-query-bc.md) | BC 14 形式の表・試験・完了の条件の確かめ |
| [metal-texture-format-query-etc2-eac-astc](metal-texture-format-query-etc2-eac-astc.md) | ETC2・EAC 10 形式と ASTC 42 組の表・試験・完了の条件の確かめ |
| [metal-texture-format-query-depth-stencil](metal-texture-format-query-depth-stencil.md) | depth-stencil 5 形式の表・試験・完了の条件の確かめ |

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 8 ビット系 15 形式の鍵の表 | #6722 |
| 2/4 | 8 ビット系 15 鍵の値の device に触らない試験 | #6723 |
| 3/4 | 8 ビット系 15 鍵の問合せと作成の device の要る試験 | #6724 |
| 4/4 | 8 ビット系の完了の条件の確かめ | #6726 |
