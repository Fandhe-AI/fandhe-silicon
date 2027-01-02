# Metal の背後実装のテクスチャの作成と問い合わせ（TASK-385）の所在と本リポの現状

Metal の背後実装は、feature `graphics` の下で、`Device::textures()` からテクスチャを作る操作（`TextureOps`）を返す。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-385。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 作成の計画 | `crates/contract/src/backend_metal.rs` の `texture_plan`（`imp` の外。共通の crate の `validate_texture_descriptor` を先に呼ぶ） | 同ファイル |
| 形式ごとの範囲 | 同ファイルの `texture_format_floor`（`imp` の外） | 同ファイル |
| 作成の鍵の値 | 同ファイルの `metal_capability_of` と `CREATE_TEXTURE_QUERY`（`imp` の外） | 同ファイル |
| 欄 | `imp` の中の `MetalDevice` の `textures` | 同ファイル |
| `textures()` | `imp` の中の `impl Device for MetalDevice` | 同ファイル |
| 作る操作 | `imp` の中の `impl TextureOps for MetalDevice` と、記述子を作る `new_texture`・形式を写す `metal_texture_format` | 同ファイル |
| 試験の module | `backend_metal::texture_plan_tests`（`#[cfg(all(test, feature = "graphics"))]`）・`backend_metal::create_key_tests`（`#[cfg(test)]`）。どちらも device に触らない | 下の「確かめ方」 |
| SAFETY の分類 | `crates/contract/tests/backend_metal_no_recording.rs` の `backend_metal_texture_plan_safety_comment_keeps_its_rationale` | 同ファイル |
| `unsafe` の個数 | `crates/contract/tests/backend_metal_unsafe_count.rs` の `EXPECTED` | 同ファイル |

## テクスチャの作成と作成の鍵（1/3）

- feature `graphics` のビルドでは、`textures()` は要求のプロファイルによらず `Some` を返す。feature `graphics` の無いビルドでは既定の本体のまま `None` を返す。
- 能力の問合せは、feature `graphics` のビルドで、鍵 `API_DEVICE_CREATE_TEXTURE` に、Apple の GPU family を捕捉した device では `S2`・理由なし・根拠なしを返し、捕捉していない device と捕捉に失敗した device では `Unsupported` を返す（詳細は「Apple の family の無い device の作成の鍵（4/4）」）。feature `graphics` の無いビルドでは表に行の無い鍵の値を返す。鍵 `API_DEVICE_CREATE_SAMPLER` はどちらのビルドでも表に行の無い鍵の値を返す。
- `create_texture(desc)` は、次の順に照らしてから Metal を呼ぶ:
    1. ロストの後は `DeviceLost`。
    2. `validate_texture_descriptor` を、1 次元・2 次元の上限 `limits().max_texture_size`、3 次元の 1 辺の上限 2048、層数の上限 2048 で呼び、エラーはその値のまま返す。
    3. 次のどれかに当たる記述子は `Unsupported { op: "create_texture", backend: Metal }`: Apple の GPU family を捕捉していない device、`texture_format_floor` に無い形式、捕捉した世代が `texture_format_min_family` に届かない device、形式ごとの受ける用途の外の用途、サンプル数が 2 以上で 4 でないもの・形式が 4 サンプルを受けないもの・層数が 2 以上のもの、device が 4 サンプルを受けないもの。
- 種類は、1 次元が `Type1D`、2 次元で 1 層・1 サンプルが `Type2D`、2 層以上が `Type2DArray`、4 サンプルが `Type2DMultisample`、3 次元が `Type3D`。幅・高さ・奥行き・配列の長さ・mip の段数・サンプル数は記述子の値を渡す（奥行きは 3 次元だけ、配列の長さは 2 次元の配列だけが `depth_or_array_layers`、ほかは 1）。
- 用途は、`TEXTURE_BINDING` が `ShaderRead`、`STORAGE_BINDING` が `ShaderRead | ShaderWrite`、`RENDER_ATTACHMENT` が `RenderTarget`。`view_formats` に元と違う形式があれば `PixelFormatView` を足す。`TRANSIENT_ATTACHMENT` を含めば置き場を `Memoryless`、ほかは `Private` にする。`COPY_SRC`・`COPY_DST` は旗を足さない。
    - `STORAGE_ATOMIC` の写しと作る条件は [metal-texture-atomic](metal-texture-atomic.md)（TASK-1951 のポインタ）。
- 形式は `texture_format_floor` の 115 形式（16 ビット正規化・BC・ETC2・EAC・ASTC・depth-stencil の群を含む。群ごとは下の各節）を 1 対 1 に写す。`Depth24Plus` は `Depth32Float`、`Depth24PlusStencil8` と `Depth32FloatStencil8` は `Depth32Float_Stencil8` に写す。
- Metal が作れなかった場合と識別子が尽きた場合は、1 テクセルのバイト数 × 幅 × 高さ × `depth_or_array_layers` × サンプル数を `requested_bytes` にして `AllocationFailed` を返す。
- 返す handle の世代は呼び出しの時点の device の世代、識別子は 1 から、device の識別子は device の値で、大きさ・次元・mip の段数・サンプル数・形式・用途は記述子の値をそのまま持つ。
- `destroy_texture(texture)` は、この device の識別子を持つ handle のテクスチャを表から外して解放する。別の device の handle と、表に無い識別子は何もしない。`create_view` と `destroy_view` は [metal-texture-view](metal-texture-view.md)。`create_sampler(desc)` は `Unsupported { op: "create_sampler", backend: Metal }` を返す。`create_external_texture` も `Unsupported`（TASK-373）。

### 確かめ方

device の要らない試験（Linux でも流れる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_plan_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib create_key_tests
cargo test -p fandhe-silicon-contract --features backend-metal --lib create_key_tests
```

1 行目は `7 passed`、2・3 行目は `2 passed` の形で通る。

macOS の型検査と unsafe の守り:

```bash
cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,graphics -- -D warnings
cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test backend_metal_no_recording
```

## device の要る試験（2/3）

`crates/contract/tests/backend_metal_texture.rs` の 5 本は、公開の口（`MetalDeviceProvider::request` が返す `Box<dyn Device>`）だけを呼ぶ。

| 試験 | 呼ぶ口 | 照らす値 |
| --- | --- | --- |
| `both_profiles_have_textures_and_answer_s2_for_the_create_texture_key` | `ComputeOnly`・`Graphics` の device の `textures()`・`query_ex`・`query` | `textures()` が `Some`。`API_DEVICE_CREATE_TEXTURE` の `query_ex` が `S2`・理由なし・根拠なし、`query` が `S2`。`API_DEVICE_CREATE_SAMPLER` の `query_ex` が表に行の無い鍵の値 |
| `queries_return_the_creation_values_for_every_kind` | `Graphics` の device の `create_texture`・`destroy_texture` | 1 次元、mip 7 の 2 次元、6 層の 2 次元、4 サンプルの 2 次元、mip 3 の 3 次元、`Depth24PlusStencil8`、`RENDER_ATTACHMENT \| TRANSIENT_ATTACHMENT`、`view_formats` に `Rgba8UnormSrgb` を持つ記述子の 8 つが `Ok`。9 つの問い合わせが記述子の値と等しい。識別子が 1 から 8、device の識別子と世代が同じ device のバッファと等しい。`create_view` と `create_external_texture` は `Unsupported` |
| `every_provided_format_creates_a_2d_texture` | `ComputeOnly` の device の `create_texture` | 名前で列挙した 48 形式は `Ok` で 9 つの問い合わせが記述子の値と等しい。ほかの形式は `Unsupported { op: "create_texture", backend: Metal }` で `required_feature()` を持つ |
| `rejected_descriptors_do_not_use_an_identifier` | `Graphics` の device の `create_texture`・`destroy_texture` | `R8Snorm` の `RENDER_ATTACHMENT`、8 サンプル、`R32Uint` の 4 サンプルが `Unsupported`。空の用途、3 次元の幅 2049、層数 2049 が `InvalidArgument`。その後の作成の識別子が 1、破棄の後の作成の識別子が 2 |
| `creation_after_a_simulated_loss_is_device_lost` | `Graphics` の device の `create_texture` と `fault_hooks()` の模擬のロスト | ロストの後の作成が `DeviceLost` で、その世代は前に作った handle の世代と違う。前に作った handle の 9 つの問い合わせは記述子の値のまま |

| 項目 | 値 |
| --- | --- |
| ファイル | `crates/contract/tests/backend_metal_texture.rs`（`#![cfg(target_os = "macos")]`） |
| `required-features` | `["backend-metal", "graphics", "fault-injection"]` |
| `#[ignore]` | 5 本とも、既存の Metal の device の要る試験と同じ理由文 |

### 確かめ方（2/3）

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_texture
```

macOS では 5 件が `ignored` と数えられる。macOS 以外では `running 0 tests` になる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-385。ポインタのみ）。

時点のコミット: `331b7b77`（2/3 のマージの後の main）。`docs/spec` の gitlink: `8b7ee91d68bbe1e1e16c7028bc83d0bcba671fc8`。1/3 の squash のコミット: `9d63bb5e`。
コマンドは時点のコミットに当てた。`cargo test` は作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| --- | --- | --- | --- |
| (1) | 試験の宣言 | 時点のコミットの `backend_metal_texture.rs` の `#[test]`・`#[ignore` の数と、`backend_metal.rs` の `texture_plan_tests`・`create_key_tests` の `#[test]` の数（`awk` で module の範囲を切って数える） | 出力 (1) |
| (2) | 受け手の試験の名前 | 2/3 の 5 本と `texture_plan_tests` の 6 本を、名前ごとに `git grep -n` で引く | 出力 (2) |
| (3) | 作る操作の所在 | `impl TextureOps for MetalDevice`・`fn textures(&self)`・`const CREATE_TEXTURE_QUERY` を `git grep -n` で引く | 出力 (3) |
| (4) | device に触らない試験 | `texture_plan_tests`・`create_key_tests`（2 つの feature の組）・`backend_metal_unsafe_count`・`backend_metal_no_recording` を流す | 出力 (4) |
| (5) | 依存と `[[test]]` の 1 節 | 1/3 の squash のコミットの親から時点のコミットまでの差と `make deps-check` | 出力 (5) |
| (6) | `unsafe` の数 | `backend_metal_unsafe_count.rs` の `block:` の行を 1/3 の親と時点のコミットで引き、試験を流す | 出力 (6) |
| (7) | CI | 時点のコミットの main の push の run の conclusion と headSha、3 つの job の conclusion、`verify-macos` の job のログの 5 本の `... ignored` の行 | 出力 (7) |

### 出力 (1)

```text
$ git show 331b7b77:crates/contract/tests/backend_metal_texture.rs | grep -c '^#\[test\]'
5
$ git show 331b7b77:crates/contract/tests/backend_metal_texture.rs | grep -c '^#\[ignore'
5
$ git show 331b7b77:crates/contract/src/backend_metal.rs | awk '/^mod texture_plan_tests \{/,/^\}/' | grep -c '^[[:space:]]*#\[test\]'
6
$ git show 331b7b77:crates/contract/src/backend_metal.rs | awk '/^mod create_key_tests \{/,/^\}/' | grep -c '^[[:space:]]*#\[test\]'
3
```

### 出力 (2)

```text
$ git grep -n "fn both_profiles_have_textures_and_answer_s2_for_the_create_texture_key(" 331b7b77 -- crates
331b7b77:crates/contract/tests/backend_metal_texture.rs:89:fn both_profiles_have_textures_and_answer_s2_for_the_create_texture_key() {
$ git grep -n "fn queries_return_the_creation_values_for_every_kind(" 331b7b77 -- crates
331b7b77:crates/contract/tests/backend_metal_texture.rs:117:fn queries_return_the_creation_values_for_every_kind() {
$ git grep -n "fn every_format_without_a_required_feature_creates_a_2d_texture(" 331b7b77 -- crates
331b7b77:crates/contract/tests/backend_metal_texture.rs:209:fn every_format_without_a_required_feature_creates_a_2d_texture() {
$ git grep -n "fn rejected_descriptors_do_not_use_an_identifier(" 331b7b77 -- crates
331b7b77:crates/contract/tests/backend_metal_texture.rs:243:fn rejected_descriptors_do_not_use_an_identifier() {
$ git grep -n "fn creation_after_a_simulated_loss_is_device_lost(" 331b7b77 -- crates
331b7b77:crates/contract/tests/backend_metal_texture.rs:303:fn creation_after_a_simulated_loss_is_device_lost() {
$ git grep -n "fn dimension_layers_and_samples_select_the_texture_kind(" 331b7b77 -- crates
331b7b77:crates/contract/src/backend_metal.rs:2943:    fn dimension_layers_and_samples_select_the_texture_kind() {
$ git grep -n "fn mip_levels_and_bytes_follow_the_descriptor(" 331b7b77 -- crates
331b7b77:crates/contract/src/backend_metal.rs:2986:    fn mip_levels_and_bytes_follow_the_descriptor() {
$ git grep -n "fn usages_map_to_the_metal_flags(" 331b7b77 -- crates
331b7b77:crates/contract/src/backend_metal.rs:3002:    fn usages_map_to_the_metal_flags() {
$ git grep -n "fn the_common_check_runs_first_with_the_metal_limits(" 331b7b77 -- crates
331b7b77:crates/contract/src/backend_metal.rs:3070:    fn the_common_check_runs_first_with_the_metal_limits() {
$ git grep -n "fn descriptors_outside_the_provided_range_are_unsupported(" 331b7b77 -- crates
331b7b77:crates/contract/src/backend_metal.rs:3127:    fn descriptors_outside_the_provided_range_are_unsupported() {
$ git grep -n "fn every_floor_format_needs_no_feature_and_takes_the_basic_usages(" 331b7b77 -- crates
331b7b77:crates/contract/src/backend_metal.rs:3162:    fn every_floor_format_needs_no_feature_and_takes_the_basic_usages() {
```

### 出力 (3)

```text
$ git grep -n 'impl TextureOps for MetalDevice\|fn textures(&self)\|const CREATE_TEXTURE_QUERY' 331b7b77 -- crates/contract/src/backend_metal.rs
331b7b77:crates/contract/src/backend_metal.rs:3391:const CREATE_TEXTURE_QUERY: CapabilityQuery = CapabilityQuery {
331b7b77:crates/contract/src/backend_metal.rs:5327:        fn textures(&self) -> Option<&dyn TextureOps> {
331b7b77:crates/contract/src/backend_metal.rs:6462:    impl TextureOps for MetalDevice {
```

### 出力 (4)

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_plan_tests 2>&1 | grep -E '^(running|test result:)'
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 212 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib create_key_tests 2>&1 | grep -E '^(running|test result:)'
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 216 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib create_key_tests 2>&1 | grep -E '^(running|test result:)'
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 201 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test backend_metal_no_recording 2>&1 | grep -E '^(running|test result:)'
running 10 tests
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

### 出力 (5)

```text
$ git diff --stat 9d63bb5e^..331b7b77 -- Cargo.lock deps-approved.toml Cargo.toml
$ git diff -U0 9d63bb5e^..331b7b77 -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "backend_metal_texture"
+required-features = ["backend-metal", "graphics", "fault-injection"]
+
$ make deps-check; echo "exit=$?"
exit=0
```

### 出力 (6)

```text
$ git show 9d63bb5e^:crates/contract/tests/backend_metal_unsafe_count.rs | grep 'block:'
        block: 10,
$ git show 331b7b77:crates/contract/tests/backend_metal_unsafe_count.rs | grep 'block:'
        block: 11,
$ cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

### 出力 (7)

```text
$ gh run view 45021485673 --json conclusion,headSha
{"conclusion":"success","headSha":"331b7b77ef22f25feae852a17a6af8c7a98f1e95"}
$ gh run view 45021485673 --json jobs --jq '.jobs[] | select(.name=="make verify (fmt + clippy + test)" or .name=="make verify + build-profiles (macos-latest)" or .name=="make deny (cargo-deny)") | .name + " " + .conclusion'
make verify (fmt + clippy + test) success
make verify + build-profiles (macos-latest) success
make deny (cargo-deny) success
$ gh run view 45021485673 --json jobs --jq '.jobs[] | select(.name=="make verify + build-profiles (macos-latest)") | .databaseId'
137205166881
$ gh run view 45021485673 --job 137205166881 --log | grep -oE 'both_profiles_have_textures_and_answer_s2_for_the_create_texture_key \.\.\. ignored' | sort | uniq -c
      2 both_profiles_have_textures_and_answer_s2_for_the_create_texture_key ... ignored
$ gh run view 45021485673 --job 137205166881 --log | grep -oE 'queries_return_the_creation_values_for_every_kind \.\.\. ignored' | sort | uniq -c
      2 queries_return_the_creation_values_for_every_kind ... ignored
$ gh run view 45021485673 --job 137205166881 --log | grep -oE 'every_format_without_a_required_feature_creates_a_2d_texture \.\.\. ignored' | sort | uniq -c
      2 every_format_without_a_required_feature_creates_a_2d_texture ... ignored
$ gh run view 45021485673 --job 137205166881 --log | grep -oE 'rejected_descriptors_do_not_use_an_identifier \.\.\. ignored' | sort | uniq -c
      2 rejected_descriptors_do_not_use_an_identifier ... ignored
$ gh run view 45021485673 --job 137205166881 --log | grep -oE 'creation_after_a_simulated_loss_is_device_lost \.\.\. ignored' | sort | uniq -c
      2 creation_after_a_simulated_loss_is_device_lost ... ignored
```

## 段

| 段 | 内容 | Issue |
| --- | --- | --- |
| 1/3 | テクスチャの作成と作成の鍵を実装する | #4609 |
| 2/3 | テクスチャの作成と問い合わせの device の要る試験を ignore 付きで足す | #4610 |
| 3/3 | 完了の条件の確かめ | #4611 |

## Apple の family の無い device の作成の鍵（4/4）

feature `graphics` のビルドで、テクスチャを作る操作の行の鍵（`API_DEVICE_CREATE_TEXTURE`）は、表を引かずに捕捉の値で次の 3 通りを返す。作成（`texture_plan`）が Apple の GPU family の無い device を `Unsupported` で拒む向きと、問合せの答えをそろえる。

| 捕捉の値 | 段階 | 理由 | 根拠 |
| --- | --- | --- | --- |
| Apple の family あり | `S2` | なし | なし |
| 捕捉あり・Apple の family なし | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 捕捉の失敗 | `Unsupported` | `NotSupported` | なし |

feature `graphics` の無いビルドの作成の鍵（行なし）とサンプラーの作成の鍵（行なし）の値は変わらない。

### 照らす試験

- device の要らない試験（`create_key_tests`）: `create_texture_key_is_s2_when_an_apple_family_is_captured`・`create_texture_key_is_unsupported_when_no_apple_family_is_captured`・`create_texture_key_is_unsupported_without_evidence_when_the_capture_failed`
- device の要る試験（`#[ignore]` 付き。理由文は既存の Metal の device の要る試験と同じ）: `imp::family_no_device_tests::an_answered_no_gives_unsupported_for_the_create_texture_key`。`query_ex`・`query` の値と、`create_texture` の `Unsupported` を照らす

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib create_key_tests   # 4 passed
cargo test -p fandhe-silicon-contract --features backend-metal --lib create_key_tests            # 2 passed
```

## 16 ビット正規化 6 形式の作成と提供する形式の集合（TASK-1316 の 1/4）

- `R16Unorm`・`R16Snorm`・`Rg16Unorm`・`Rg16Snorm`・`Rgba16Unorm`・`Rgba16Snorm` を `texture_format_floor` に足し、`metal_texture_format` で Metal の同名の 16 ビット正規化の形式に 1 対 1 で写す。用途は基本の用途に `STORAGE_BINDING` を足したもの、4 サンプルを受け、1 テクセルのバイト数は R=2・Rg=4・Rgba=8。
- `texture_format_min_family` は、この 6 形式・depth-stencil の 5 形式・ETC2・EAC・ASTC の LDR で 2、ASTC の `Hdr` で 6、ほかの形式で 1 を返す。`texture_plan` は Apple の family を捕捉していない device の拒否、`texture_format_floor` の照らしの後に、捕捉した世代がこの値に届かなければ `Unsupported` で返す。
- 提供する形式の期待は、名前で列挙した集合（`PROVIDED_BASE` の 42 形式と `PROVIDED_16BIT_NORM` の 6 形式）との完全一致で照らす。lib の試験は `every_provided_format_takes_the_basic_usages`（48 形式）、device の試験は `every_provided_format_creates_a_2d_texture`。集合の外の形式は `texture_format_floor` が `None` で、どれも `required_feature()` を持つ。
- 世代ごとの計画は `sixteen_bit_norm_formats_need_apple_family_two` が照らす（世代 1 は `Unsupported`、2 以上は `Ok`）。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_plan_tests   # 7 passed
```

## BC 14 形式の作成と BC の性質の捕捉（TASK-1319 の 1/4）

- `Bc1RgbaUnorm`・`Bc1RgbaUnormSrgb`・`Bc2RgbaUnorm`・`Bc2RgbaUnormSrgb`・`Bc3RgbaUnorm`・`Bc3RgbaUnormSrgb`・`Bc4RUnorm`・`Bc4RSnorm`・`Bc5RgUnorm`・`Bc5RgSnorm`・`Bc6hRgbUfloat`・`Bc6hRgbFloat`・`Bc7RgbaUnorm`・`Bc7RgbaUnormSrgb` を `texture_format_floor` に足し、`metal_texture_format` で Metal の同名の BC の形式に 1 対 1 で写す。用途は基本の用途、マルチサンプルなし、1 ブロックのバイト数は `Bc1`・`Bc4` が 8、ほかが 16。`texture_format_min_family` は 1 を返す。
- device を作るときに `MTLDevice` の `supportsBCTextureCompression` を 1 回だけ捕捉し、`MetalCapabilitySnapshot` の欄 `bc_texture_compression` に持つ。`bc_creatable` は、BC でない形式で常に真、BC の形式で「捕捉があり、この欄が真」のときだけ真を返す。`create_texture` は `texture_plan` の後、Metal を呼ぶ前にこれを照らし、偽なら `Unsupported` を返す。
- `texture_plan` の `requested_bytes` は、幅と高さをブロックの大きさで切り上げたブロック数 × 層 × サンプル数 × 1 ブロックのバイト数を `checked_mul` で数える（非圧縮の形式は 1×1 ブロックで値は変わらない）。あふれは `InvalidArgument`。圧縮形式の 3 次元は `Unsupported`。
- 提供する形式の期待は、`PROVIDED_BASE`・`PROVIDED_16BIT_NORM`・`PROVIDED_BC` の 3 つの集合の和（62 形式）との完全一致。device の試験は device の BC の性質が偽なら BC の群を除く 48 形式を期待する。
- lib の試験: `bc_formats_plan_in_blocks`・`bc_block_byte_count_overflow_is_invalid_argument`・`bc_creatable_follows_the_captured_property`・`every_provided_format_takes_the_basic_usages`。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_plan_tests   # 10 passed
```

## ETC2・EAC 10 形式と ASTC 42 通りの作成（TASK-1320 の 1/4）

- ETC2・EAC の 10 形式（`Etc2Rgb8Unorm`・`Etc2Rgb8UnormSrgb`・`Etc2Rgb8A1Unorm`・`Etc2Rgb8A1UnormSrgb`・`Etc2Rgba8Unorm`・`Etc2Rgba8UnormSrgb`・`EacR11Unorm`・`EacR11Snorm`・`EacRg11Unorm`・`EacRg11Snorm`）と、ASTC の 14 ブロック × 3 チャネル（`Unorm`・`UnormSrgb`・`Hdr`）の 42 通りを `texture_format_floor` と `metal_texture_format` に足す。
- 用途は基本の用途、マルチサンプルなし。1 ブロックのバイト数は `Etc2Rgb8*`・`Etc2Rgb8A1*`・`EacR11*` が 8、`Etc2Rgba8*`・`EacRg11*`・ASTC が 16。
- Metal の形式への写しは、ASTC が `Unorm` を LDR、`UnormSrgb` を sRGB、`Hdr` を HDR の接尾の形式に、`Etc2Rgba8*` が EAC の RGBA8 の形式に写す。写しが `Some` を返す形式は `texture_format_floor` が `Some` を返す形式と一致する。
- `texture_format_min_family` は、ETC2・EAC と ASTC の `Unorm`・`UnormSrgb` で 2、ASTC の `Hdr` で 6 を返す。下限に届かない世代と捕捉のない世代は `Unsupported`。
- 圧縮形式の 3 次元は、ASTC では `texture_plan` が `Unsupported`、ETC2・EAC では共通の検査が先に `InvalidArgument` で拒む。
- この節の時点の値（今の値は後の節の補い）。提供する形式の期待は、5 つの集合（`PROVIDED_BASE`・`PROVIDED_16BIT_NORM`・`PROVIDED_BC`・`PROVIDED_ETC2_EAC`・`PROVIDED_ASTC`）の和（114 形式）との完全一致。device の試験の件数は 48 に、BC の性質が真なら 14、Apple2 以上なら 38、Apple6 以上なら 14 を足した値。
- lib の試験: `astc_set_is_the_product_of_blocks_and_channels`・`etc2_eac_and_astc_formats_need_their_min_family`・`etc2_eac_and_astc_reject_three_dimensional_and_unaligned_sizes`・`astc_block_byte_count_overflow_is_invalid_argument`。写しの試験 `texture_format_map_tests` は macOS で流れる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_plan_tests   # 14 passed
```

## `Depth32FloatStencil8` の作成と depth-stencil 5 形式の写し（TASK-1321 の 1/4）

- `Depth32FloatStencil8`（`required_feature()` を持つ）を `texture_format_floor` と `metal_texture_format` に足す。用途は基本の用途に `RENDER_ATTACHMENT`・`TRANSIENT_ATTACHMENT` を足したもの、4 サンプルを受ける、1 テクセル 8 バイト。
- `texture_format_min_family` は 2 を返す。世代 1 と捕捉のない世代の計画は `Unsupported`、世代 2 以上は `Ok`（2 次元。`RENDER_ATTACHMENT` と 4 サンプルも `Ok`、`STORAGE_BINDING` は `Unsupported`）。3 次元は共通の検査が `InvalidArgument` で拒む。
- 5 形式と `MTLPixelFormat` の写し:

| 形式 | `MTLPixelFormat` |
| --- | --- |
| `Stencil8` | `Stencil8` |
| `Depth16Unorm` | `Depth16Unorm` |
| `Depth24Plus` | `Depth32Float` |
| `Depth24PlusStencil8` | `Depth32Float_Stencil8` |
| `Depth32FloatStencil8` | `Depth32Float_Stencil8` |

- 提供する形式の期待は、6 つの集合（`PROVIDED_BASE`・`PROVIDED_16BIT_NORM`・`PROVIDED_BC`・`PROVIDED_ETC2_EAC`・`PROVIDED_ASTC`・`PROVIDED_DEPTH_STENCIL`）の和（115 形式）との完全一致。device の試験の件数は 48 に、BC の性質が真なら 14、Apple2 以上なら 39、Apple6 以上なら 14 を足した値。
- lib の試験: `depth32float_stencil8_needs_apple_family_two`。写しの試験 `depth_stencil_formats_map_to_fixed_pixel_formats` と `creatable_formats_and_pixel_format_map_agree` は macOS で流れる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_plan_tests   # 15 passed
```

## 今の値の補い（base d665536b）

`backend_metal_texture.rs` の試験は 5 本から 7 本になり、macOS の `ignored` は 7 件になる（足した 2 本は `STORAGE_ATOMIC` の作成。TASK-1951。[metal-texture-atomic](metal-texture-atomic.md)）。

## 描画先の用途とマルチサンプルの 3 つの鍵（TASK-1951）

`query` が次の 3 つの鍵に返す値。値は、捕捉の有無と、捕捉した Apple の GPU family の世代で決まる（feature `graphics` のビルド）。

| 鍵 | 世代の下限 | 下限以上 | 下限未満・family なし | 捕捉が無い |
| -- | ---------- | -------- | --------------------- | ---------- |
| `TEXTURE_RENDER_ATTACHMENT` | 1 | `S2`・`RuntimeApi` | `Unsupported`・`NotSupported`・`RuntimeApi` | `S0` |
| `TEXTURE_MULTISAMPLE` | 1 | `S2`・`RuntimeApi` | `Unsupported`・`NotSupported`・`RuntimeApi` | `S0` |
| `TEXTURE_TRANSIENT_ATTACHMENT` | 2 | `S2`・`RuntimeApi` | `Unsupported`・`NotSupported`・`RuntimeApi` | `S0` |

- `S0` は理由も根拠も持たない
- feature `graphics` の無いビルドでは、3 つの鍵は表に行の無い鍵の値になる
- `Profile::ComputeOnly` と `Profile::Graphics` で値を分けない
- lib の試験は `texture_kind_keys_follow_the_captured_family`
- device の要る試験は `texture_kind_keys_agree_with_what_create_texture_makes`（`crates/contract/tests/backend_metal_texture.rs`）。2 つのプロファイルで、鍵の答えと、その形のテクスチャを作れるかを照らす
