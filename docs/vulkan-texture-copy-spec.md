# Vulkan の背後実装のコピーの指定の写し（TASK-403）の所在と本リポの現状

テクスチャをコピーの転送元・転送先として指す値（ハンドル・mip の段・原点）を、Vulkan のコピーの指定の値（mip の段・`base_array_layer`・`Offset3D`）へ写す純粋な関数の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-403。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 写しの値 | `crates/contract/src/backend_vulkan/texture.rs` の `VulkanCopyLocation`（`mip_level`・`base_array_layer`・`offset: vk::Offset3D`）。crate 内の可視性 | `grep -n 'struct VulkanCopyLocation' crates/contract/src/backend_vulkan/texture.rs` |
| 写しの関数 | 同じファイルの `texture_copy_location(texture, mip_level, origin)`。`TextureHandle` の記述子の問い合わせだけで決まり、device・錠・表・Vulkan の関数に触れない | 同ファイル |
| cfg | feature `backend-vulkan`、かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 試験 | `backend_vulkan::texture::texture_copy_location_tests`。device に触らない | 下の「確かめ方」 |
| unsafe の個数 | `crates/contract/tests/backend_vulkan_unsafe_count.rs` の期待の個数は変わらない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` |

## 写しの関数と試験（1/4）

### 写しの表

| 次元 | `mip_level` | `base_array_layer` | `offset.x` | `offset.y` | `offset.z` |
| ---- | ----------- | ------------------ | ---------- | ---------- | ---------- |
| 1 次元・2 次元（配列を含む） | 引数のまま | 原点の z | 原点の x | 原点の y | 0 |
| 3 次元 | 引数のまま | 0 | 原点の x | 原点の y | 原点の z |

`whole`（`TextureCopySpec::whole`）の値は mip 0・層 0・offset (0, 0, 0) に写る。

### 照らす順と返す値

外れたら Vulkan の値を作らず `ContractError::InvalidArgument` を返す。文面は英語で、操作の名前 `texture_copy_location` と外れた欄の名前・値・上限を載せる。

| 順 | 照らし | 欄の名前 |
| -- | ------ | -------- |
| 1 | `mip_level` が `mip_level_count()` 以上 | `mip_level` |
| 2 | 原点の z が、1 次元・2 次元は `depth_or_array_layers()` 以上、3 次元は mip の段の奥行き以上 | `origin.z` |
| 3 | 原点の x が mip の段の幅以上 | `origin.x` |
| 4 | 原点の y が mip の段の高さ以上（1 次元の高さは 1） | `origin.y` |
| 5 | x・y（3 次元は z も）が `i32` に収まらない | 該当の欄 |

mip の段の 1 辺は `max(1, 大きさ >> mip_level)`。シフトは `checked_shr` で行い、段が 32 以上でも panic しない。どの欄が `u32::MAX` でも panic しない。

### 試験

`texture_copy_location_tests` の 9 本。期待の値は写しの表から手で書く。

| 試験 | 内容 |
| ---- | ---- |
| `whole_maps_to_zero` | `whole` の値が mip 0・層 0・原点 0 に写る |
| `d2_mip_and_origin_map` | 2 次元（mip 4 段）の mip 1・原点 (3, 2, 0) |
| `d2_array_z_maps_to_layer` | 2 次元の配列（4 層）の原点 z = 3 が `base_array_layer` |
| `d3_z_maps_to_offset` | 3 次元（8×8×8）の mip 1・原点 z = 3 が `offset.z` |
| `d1_maps_x_and_layer_and_rejects_y` | 1 次元の x と層、y が 1 以上は拒む |
| `out_of_range_is_rejected_at_the_boundary` | 段数・層数・mip の段の奥行き・幅・高さのちょうどで拒み、1 つ手前は通る |
| `extreme_values_do_not_panic` | `u32::MAX` の欄と、段数を偽った記述子の 32 以上の段 |
| `i32_overflow_is_rejected` | `i32::MAX` は通り、1 つ上は拒む |
| `result_depends_only_on_the_descriptor` | 同じ入力で同じ値。世代・識別子・device の識別子が違っても同じ値 |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib texture_copy_location_tests
cargo test -p fandhe-silicon-contract --all-features --lib texture_copy_location_tests
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## device の表を引く照らし（2/4）

### 所在

`crates/contract/src/backend_vulkan/texture.rs` の `resolve_texture_copy`・`TextureTable::contains_issued`・`VulkanDevice::texture_copy_location`。どれも crate 内の可視性で、公開の面には出ない。

### 照らす順と返す値

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | device がロストしている | `DeviceLost` |
| 2 | ハンドルの device の識別子が違う（表は引かない） | `DeviceMismatch` |
| 3 | 表に無い識別子、または払い出しの世代が違う | `InvalidArgument`（文面に `texture_copy_location`） |
| 4 | 上を通った | 1/4 の写しの関数の結果 |

表は変えない。ロスト確認（未回収の投入があれば `vkGetFenceStatus`）のほかに Vulkan の関数は呼ばない。

### 試験

`texture_copy_resolve_tests` の 5 本。

| 試験 | 内容 |
| ---- | ---- |
| `foreign_device_is_mismatch_without_lookup` | 識別子が違うと `DeviceMismatch` で、表を引かない |
| `missing_texture_is_invalid_argument` | 表に無いと `InvalidArgument` |
| `stale_generation_is_invalid_argument` | 世代違い・別の識別子は `InvalidArgument`、表の件数は変わらない |
| `issued_texture_resolves` | 払い出した識別子・世代・同じ device は通り、表は変わらない |
| `mismatch_comes_before_lookup` | 別の device で表にも無いときは `DeviceMismatch` |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib texture_copy_resolve_tests
cargo test -p fandhe-silicon-contract --all-features --lib texture_copy_resolve_tests
```

## device の要る試験（3/4）

module `backend_vulkan::texture::texture_copy_device_tests`。すべて `#[ignore = "requires a Vulkan device"]` 付き。device は `Profile::ComputeOnly` で開き、テクスチャは形式 `Rgba8Unorm`・用途 `COPY_SRC | COPY_DST | TEXTURE_BINDING` で作る。`create_texture` が `Unsupported` を返す device では、試験はそこで抜ける。作った handle は、`dimension`・`width`・`height`・`depth_or_array_layers`・`mip_level_count` が記述子と等しいことを確かめてから使う。期待の値は device の結果から作らず、1/4 の写しの表から組む。

| 試験 | 内容 |
| ---- | ---- |
| `d2_mip_levels_map_to_level` | 2 次元（8×8・mip 4 段）。mip 0〜3 が `mip_level` に写り、mip 4 と、mip 3 の幅（1）を超える x は `InvalidArgument` |
| `d2_array_layers_map_to_base_array_layer` | 2 次元の配列（4 層）。原点 z 0〜3 が `base_array_layer` に写り `offset.z` は 0。z 4 は `InvalidArgument` |
| `d3_origin_z_maps_to_offset_z` | 3 次元（4×4×4・mip 3 段）。原点 z が `offset.z` に写り `base_array_layer` は 0。mip 1 は z 2、mip 2 は z 1 から `InvalidArgument` |
| `d1_origin_x_maps_to_offset_x` | 1 次元（8×1×1）。原点 x 0〜7 が `offset.x` に写り、x 8 と y 1 は `InvalidArgument` |
| `destroyed_or_foreign_texture_is_rejected` | 別の device の handle は `DeviceMismatch`。`destroy_texture` の後の同じ値の handle は `InvalidArgument` |
| `lost_device_is_device_lost` | feature `fault-injection` の下。ロストにした後は、範囲の中でも外でも `DeviceLost` |

### 確かめ方

流すのは device のある環境で、通常の実行（`--ignored` なし）では数えられるだけ。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib texture_copy_device_tests -- --list
cargo test -p fandhe-silicon-contract --all-features --lib texture_copy_device_tests -- --list
```

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-403。ポインタのみ）。

時点のコミット: `8c0e075c`

1/4・2/4・3/4 はそれぞれ squash `3d480d44`・`adc5a356`・`da7e9143`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 写しの値・関数の所在 | 出力 (1) の `git grep` | `VulkanCopyLocation`・`texture_copy_location`（自由関数と `VulkanDevice` の口）・`resolve_texture_copy`・`TextureTable::contains_issued` が `crates/contract/src/backend_vulkan/texture.rs` にある。公開の面には出ない（`pub(super)` 以下） |
| 2 | device に触らない試験 | 出力 (2) の `running N tests` と `test result:` | `texture_copy_location_tests` は 9 本、`texture_copy_resolve_tests` は 5 本。`backend-vulkan` と `--all-features` のどちらも全て通る |
| 3 | device の要る試験が数えられること | 出力 (3)。`--ignored` は付けていない | `texture_copy_device_tests` は `backend-vulkan` だけで 5 本、`--all-features` で 6 本が ignored。差の 1 本は `lost_device_is_device_lost` で、`fault-injection` の下にある |
| 4 | unsafe の個数の試験 | 出力 (4) | `backend_vulkan_unsafe_count` が通る。期待の個数は前の段と同じ |
| 5 | 依存と manifest の差 | 出力 (5) | 3 つの squash のどれも、`Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml` の差が空。差の `unsafe` を含む行は 0。時点のコミットで `make deps-check` が通る |
| 6 | CI | 出力 (6) | 3/4 の squash を祖先に持つ main の push の run が success |

### 確かめ方と出力の見方

- 所在は `git grep -n -F` の行で見る。
- device に触らない試験は `running N tests` の N と `test result:` の `passed` の欄で見る。試験の module の名前は metal の背後実装にも同じ名前（`backend_metal::texture_copy_resolve_tests`）があり、`--all-features` では名前だけの絞りに両方が当たる。`backend_vulkan::texture::` を付けた絞りで Vulkan の分だけに絞る。
- device の要る試験は `#[ignore = "requires a Vulkan device"]` 付きで、`--ignored` を付けない実行では `test result:` の `ignored` の欄に数えられるだけで、`passed` は 0。`lost_device_is_device_lost` は feature `fault-injection` の下にあるので、`backend-vulkan` だけの組では ignored が 1 本少ない。
- 依存の差の確かめは、出力が空であることを見る。

出力 (1):

```text
$ git grep -n -F -e 'struct VulkanCopyLocation' -e 'fn texture_copy_location(' -e 'fn resolve_texture_copy(' -e 'fn contains_issued(' 8c0e075c -- crates/contract/src/backend_vulkan/texture.rs
8c0e075c:crates/contract/src/backend_vulkan/texture.rs:70:    fn contains_issued(&self, id: u64, generation: u64) -> bool {
8c0e075c:crates/contract/src/backend_vulkan/texture.rs:768:pub(super) struct VulkanCopyLocation {
8c0e075c:crates/contract/src/backend_vulkan/texture.rs:801:fn texture_copy_location(
8c0e075c:crates/contract/src/backend_vulkan/texture.rs:857:fn resolve_texture_copy(
8c0e075c:crates/contract/src/backend_vulkan/texture.rs:881:    fn texture_copy_location(
```

出力 (2):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::texture::texture_copy_location_tests
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 302 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --all-features --lib backend_vulkan::texture::texture_copy_location_tests
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 2081 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::texture::texture_copy_resolve_tests
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 306 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --all-features --lib backend_vulkan::texture::texture_copy_resolve_tests
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 2085 filtered out; finished in 0.00s
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::texture::texture_copy_device_tests
running 5 tests
test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 306 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --all-features --lib backend_vulkan::texture::texture_copy_device_tests
running 6 tests
test result: ok. 0 passed; 0 failed; 6 ignored; 0 measured; 2084 filtered out; finished in 0.00s
$ git show 8c0e075c:crates/contract/src/backend_vulkan/texture.rs | awk '/^mod texture_copy_device_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[ignore = "requires a Vulkan device"\]'
6
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s
```

出力 (5):

```text
$ git diff --name-only 3d480d44^ 3d480d44 -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'
$ git diff --name-only adc5a356^ adc5a356 -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'
$ git diff --name-only da7e9143^ da7e9143 -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'
$ git diff -U0 3d480d44^ 3d480d44 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
$ git diff -U0 adc5a356^ adc5a356 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
$ git diff -U0 da7e9143^ da7e9143 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
$ make deps-check 2>&1 | tail -1
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

出力 (6):

```text
$ gh run view 48933897880 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"e9f6927f001827e28b9a2e4d614218e26047543d"}
$ git merge-base --is-ancestor da7e9143 e9f6927f001827e28b9a2e4d614218e26047543d; echo $?
0
```
