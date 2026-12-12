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

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-388。ポインタのみ）。

時点のコミット: `7f7d488a`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 型と関数の所在 | `grep -n -E 'struct MetalCopyLocation\|fn texture_copy_location\|fn resolve_texture_copy\|mod texture_copy_(location\|resolve\|device)_tests' crates/contract/src/backend_metal.rs` | 下の (1) |
| 2 | device に触らない試験（`backend-metal,graphics`） | `cargo test -p fandhe-silicon-contract --lib --features backend-metal,graphics texture_copy_resolve_tests` | 下の (2)、終了コード 0 |
| 3 | 同（`--all-features`） | `cargo test -p fandhe-silicon-contract --lib --all-features texture_copy_resolve_tests` | 下の (3)、終了コード 0 |
| 4 | macOS 向けの型検査（`texture_copy_location_tests` を含む） | `cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics -- -D warnings`、`make darwin-clippy` | 2 つとも終了コード 0 |
| 5 | device の要る試験の宣言の数 | module `texture_copy_device_tests` の範囲の `grep -cE '^\s*#\[ignore'` | 6（うち 1 本は feature `fault-injection` の下） |
| 6 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count` | 下の (6)、終了コード 0。`EXPECTED` は変えていない |
| 7 | 依存と crates の差 | 1/4〜3/4 の変更ごとの `git diff --name-only <commit>^ <commit> -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'`、`make deps-check` | 差は 3 つとも 0 件、`make deps-check` は終了コード 0 |
| 8 | CI | main の push の CI（run `48916557751`、headSha `57f57a6550a479e4d7dafebd31aa032fff46eb7a`。1/4〜3/4 の変更を祖先に持つ） | 全ジョブ success（`make verify + build-profiles (macos-latest)`・`hook script tests (macos-latest)` を含む） |

(1)

```text
3394:fn resolve_texture_copy(
4017:struct MetalCopyLocation {
4033:fn texture_copy_location(
5881:mod texture_copy_location_tests {
6042:mod texture_copy_resolve_tests {
22273:        fn texture_copy_location(
32001:    mod texture_copy_device_tests {
```

(2)

```text
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 519 filtered out
```

(3)

```text
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 1994 filtered out
```

(6)

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

### 出力の読み方

- `passed` は流した試験の数、`filtered out` は名前の絞りに合わなかった試験の数。
- `texture_copy_location_tests`（8 本）は `target_os = "macos"` の中にあり、Linux では組まれない。macOS 向けの型検査（#4）で試験を含めて検査する。一覧は 1/4 の「試験」の行。
- `texture_copy_device_tests` は `imp` の中の module で、`#[ignore` の数（#5）は宣言の数であり、実行の結果ではない。名前と流し方は 3/4 の節。
