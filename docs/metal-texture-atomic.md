# Metal の背後実装のテクスチャの atomic（TASK-1951）の所在と本リポの現状

TASK-1951 の作業のうち、Metal の背後実装の `STORAGE_ATOMIC` を持つテクスチャの作成と、テクスチャの atomic の能力の行の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md)、テクスチャの作成は [metal-texture-create](metal-texture-create.md) にある。

## 記録の所在

記録の正は private spec 側にある（TASK-1951。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

どれも `crates/contract/src/backend_metal.rs` にある。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 捕捉の欄 | `MetalCapabilitySnapshot` の `msl_version` | `grep -n 'msl_version: Option' crates/contract/src/backend_metal.rs` |
| 版の関数と定数 | `msl_version_for_macos`・`TEXTURE_ATOMIC_MIN_MSL` | `grep -n 'fn msl_version_for_macos\|const TEXTURE_ATOMIC_MIN_MSL' crates/contract/src/backend_metal.rs` |
| 能力の行 | `METAL_FEATURE_TABLE` の 1 行。規則は `MetalRule::AppleFamilyAndMsl` | `grep -n 'FEATURE_TEXTURE_ATOMIC' crates/contract/src/backend_metal.rs` |
| 作成の照らし | `texture_plan`・`storage_atomic_min_family`・`storage_atomic_creatable`（feature `graphics`） | `grep -n 'storage_atomic_min_family\|storage_atomic_creatable' crates/contract/src/backend_metal.rs` |
| Metal の用途の旗 | `imp` module の `new_texture` の `MTLTextureUsage::ShaderAtomic` | `grep -n 'MTLTextureUsage::ShaderAtomic' crates/contract/src/backend_metal.rs` |

## 捕捉する値（OS の版と MSL の版の表）

device を作るときに、`NSProcessInfo` の `operatingSystemVersion` の `majorVersion`・`minorVersion` を 1 回だけ読み、`msl_version_for_macos` の返す値を捕捉する。`query`・`query_ex`・`create_texture`・`texture_from_native` は読み直さない。

`msl_version_for_macos` は、引数の版が下限以上になる最初の行（新しい順）の値を返す。

| macOS の版の下限 | 返す値 |
| ---------------- | ------ |
| 27.0 | `Some((4, 1))` |
| 26.0 | `Some((4, 0))` |
| 15.0 | `Some((3, 2))` |
| 14.0 | `Some((3, 1))` |
| 13.0 | `Some((3, 0))` |
| 12.0 | `Some((2, 4))` |
| 12.0 より前 | `None` |

## 能力の行

`metal_capability_of`（`MetalDevice` の `query`・`query_ex` が呼ぶ）は、鍵 `FEATURE_TEXTURE_ATOMIC` に次の値を返す。

| 捕捉した値 | level | 理由 | 根拠 |
| ---------- | ----- | ---- | ---- |
| Apple の GPU family の世代が 6 以上で、MSL の版が (3, 1) 以上 | `S2` | なし | `RuntimeApi` |
| 上のほか（Apple の family なし・版が `None` を含む） | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 捕捉の失敗 | `S0` | なし | なし |

## 作成が受ける形式と条件

`texture_format_floor` の用途に `STORAGE_ATOMIC` を含むのは次の 3 形式。`texture_plan` は、用途に `STORAGE_ATOMIC` を含むとき、世代が `storage_atomic_min_family` に届かなければ `Unsupported` を返す。

| 形式 | 世代の下限 |
| ---- | ---------- |
| `R32Uint`・`R32Sint` | 6 |
| `Rg32Uint` | 8 |

- ほかの形式の `STORAGE_ATOMIC` は `Unsupported`。`Rg32Sint` も、どの世代でも Metal を呼ぶ前に `Unsupported` を返す。`Rg32Sint` のほかの用途は受ける。
- `create_texture` は、計画の後に `storage_atomic_creatable` を照らす。用途に `STORAGE_ATOMIC` を含み、捕捉した MSL の版が (3, 1) に届かないときは `Unsupported { op: "create_texture", backend: Metal }` を返す。
- Metal の用途の旗は、`STORAGE_ATOMIC` が `ShaderAtomic`。`STORAGE_ATOMIC` だけの用途では `ShaderRead`・`ShaderWrite` を足さない。

## ネイティブのテクスチャの照らし

`texture_from_native` は、`create_texture` と同じ計画と `storage_atomic_creatable` を照らし、外れたら `op` が `"texture_from_native"` の `Unsupported` を返す。
計画が `ShaderAtomic` を求めるのに物が持たないときは、`check_native_texture` が `shader atomic usage` の名前を載せた `InvalidArgument` を返す。計画が求めないときに物が持つのは許す。

## 対応するテスト

どれも device に触らず、どの OS でも流れる。

| 試験 | 照らす値 |
| ---- | -------- |
| `msl_version_tests::msl_version_follows_the_macos_version_floors` | 版の表の下限と、その間と外の版 |
| `msl_version_tests::texture_atomic_row_needs_the_family_and_the_msl_version` | 世代と版の組ごとの能力の行の値 |
| `msl_version_tests::texture_atomic_row_is_s0_when_the_capture_failed` | 捕捉の失敗の値 |
| `texture_atomic_tests::atomic_formats_are_planned_from_their_min_family` | 3 形式の世代の下限と、次元ごとの計画 |
| `texture_atomic_tests::other_formats_reject_the_atomic_usage` | ほかの全形式の `Unsupported` |
| `texture_atomic_tests::rg32sint_is_rejected_only_for_the_atomic_usage` | `Rg32Sint` の `STORAGE_ATOMIC` がどの世代でも `Unsupported` で、ほかの用途は計画できること |
| `texture_atomic_tests::storage_atomic_creatable_needs_the_msl_version_only_for_the_atomic_usage` | 版の照らし |
| `texture_atomic_tests::the_atomic_usage_maps_to_its_own_flag` | 計画の用途の旗 |
| `texture_atomic_tests::r32uint_creation_agrees_with_the_capability_row` | 能力の行と `R32Uint` の作成の一致 |
| `native_texture_tests::the_atomic_flag_is_required_only_when_the_plan_wants_it` | ネイティブの旗の照らし（feature `native-handles`） |

### device の要る試験

`crates/contract/tests/backend_metal_texture.rs` に置く。

| 試験 | 照らす値 |
| ---- | -------- |
| `storage_atomic_textures_are_created_by_family_and_match_the_feature_key` | `FEATURE_TEXTURE_ATOMIC` の問合せが `S2`・`RuntimeApi` のとき、`R32Uint`・`R32Sint` の作成は `Ok`、`Rg32Uint` は Apple の family の世代が 8 以上なら `Ok`。ほかは `Unsupported`。2 次元と 3 次元、用途 2 通り。作れた handle の 9 つの問い合わせ |
| `storage_atomic_is_rejected_for_other_formats` | `R32Float`・`Rgba8Unorm`・`R64Uint`・`Rg32Sint` の `STORAGE_ATOMIC` が `Unsupported` で、その後の作成の識別子が 1 |

`#[ignore]` の理由文は、同じファイルのほかの試験と同じ。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_texture
```

このコマンドは、macOS では 7 件が `ignored` になり、macOS 以外では `running 0 tests` になる。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::msl_version_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_atomic_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,native-handles --lib backend_metal::native_texture_tests
```

順に `3 passed`・`6 passed`・`8 passed` で、どれも `0 failed; 0 ignored` になる。

## 確かめの記録（3/3）

この節は 3/3 の時点の記録。その後に `Rg32Sint` を受ける形式から外し、`texture_atomic_tests` は 5 本から 6 本になった。

1/3 の squash は `d665536b`（#22740）、2/3 の squash は `71781ecb`（#22754）。下の `cargo test` は `a6a39f2f` の作業木で、Linux で流した。`71781ecb` から `a6a39f2f` まで `crates/contract` の差はない。

| 項目 | 方法 | 結果 |
| ---- | ---- | ---- |
| 1/3 で足した device に触らない試験（9 本） | 「対応するテスト」の表の名前。`msl_version_tests` 3、`texture_atomic_tests` 5、`native_texture_tests` 1 | 下の出力で `failed` 0 |
| 2/3 で足した device の要る試験（2 本） | `storage_atomic_textures_are_created_by_family_and_match_the_feature_key`、`storage_atomic_is_rejected_for_other_formats` | device の要る試験は流していない（`--ignored` を付けない） |
| `#[ignore` の数 | `tests/backend_metal_texture.rs` の行頭を、1/3 の前・1/3・2/3 の順に数える | 5 → 5 → 7（増減は 2/3 の +2 だけ） |
| unsafe の増減 | `backend_metal.rs` の `unsafe` を含む行を同じ順に数え、各 squash の `crates` の差の行も数える | 38 → 38 → 38、差の行は 0 |
| 依存の増減 | 各 squash の `*.lock`・`*.toml` の差 | 空 |

各コマンドの `test result:` の行の件数（どれも終了コード 0）。

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal,graphics,native-handles,test-support --lib
854 passed; 0 failed; 0 ignored
$ cargo test -p fandhe-silicon-contract --features backend-metal,native-handles,test-support --lib
720 passed; 0 failed; 0 ignored
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::msl_version_tests
3 passed; 0 failed; 0 ignored
$ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_atomic_tests
5 passed; 0 failed; 0 ignored
$ cargo test -p fandhe-silicon-contract --features backend-metal,graphics,native-handles --lib backend_metal::native_texture_tests
8 passed; 0 failed; 0 ignored
$ cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_texture
running 0 tests
$ cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test backend_metal_no_recording
backend_metal_no_recording: 24 passed; 0 failed; 0 ignored
backend_metal_unsafe_count: 1 passed; 0 failed; 0 ignored
```

CI は、main の push の `ci.yml` の run `50985233921`（headSha `a6a39f2f`、`71781ecb` はその祖先）で、結論は `success`。`make verify + build-profiles (macos-latest)` のジョブのログは、`tests/backend_metal_texture.rs` が次の行になる。

```text
running 7 tests
test result: ok. 0 passed; 0 failed; 7 ignored; 0 measured; 0 filtered out
```
