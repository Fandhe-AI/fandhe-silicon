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
- 能力の問合せは、feature `graphics` のビルドで、鍵 `API_DEVICE_CREATE_TEXTURE` に捕捉の値によらず `S2`・理由なし・根拠なしを返す。feature `graphics` の無いビルドでは表に行の無い鍵の値を返す。鍵 `API_DEVICE_CREATE_SAMPLER` はどちらのビルドでも表に行の無い鍵の値を返す。
- `create_texture(desc)` は、次の順に照らしてから Metal を呼ぶ:
    1. ロストの後は `DeviceLost`。
    2. `validate_texture_descriptor` を、1 次元・2 次元の上限 `limits().max_texture_size`、3 次元の 1 辺の上限 2048、層数の上限 2048 で呼び、エラーはその値のまま返す。
    3. 次のどれかに当たる記述子は `Unsupported { op: "create_texture", backend: Metal }`: Apple の GPU family を捕捉していない device、`texture_format_floor` に無い形式（使うのに機能の要る形式）、形式ごとの受ける用途の外の用途、サンプル数が 2 以上で 4 でないもの・形式が 4 サンプルを受けないもの・層数が 2 以上のもの、device が 4 サンプルを受けないもの。
- 種類は、1 次元が `Type1D`、2 次元で 1 層・1 サンプルが `Type2D`、2 層以上が `Type2DArray`、4 サンプルが `Type2DMultisample`、3 次元が `Type3D`。幅・高さ・奥行き・配列の長さ・mip の段数・サンプル数は記述子の値を渡す（奥行きは 3 次元だけ、配列の長さは 2 次元の配列だけが `depth_or_array_layers`、ほかは 1）。
- 用途は、`TEXTURE_BINDING` が `ShaderRead`、`STORAGE_BINDING` が `ShaderRead | ShaderWrite`、`RENDER_ATTACHMENT` が `RenderTarget`。`view_formats` に元と違う形式があれば `PixelFormatView` を足す。`TRANSIENT_ATTACHMENT` を含めば置き場を `Memoryless`、ほかは `Private` にする。`COPY_SRC`・`COPY_DST` は旗を足さない。
- 形式は `texture_format_floor` の 42 形式を 1 対 1 に写す。`Depth24Plus` は `Depth32Float`、`Depth24PlusStencil8` は `Depth32Float_Stencil8` に写す。
- Metal が作れなかった場合と識別子が尽きた場合は、1 テクセルのバイト数 × 幅 × 高さ × `depth_or_array_layers` × サンプル数を `requested_bytes` にして `AllocationFailed` を返す。
- 返す handle の世代は呼び出しの時点の device の世代、識別子は 1 から、device の識別子は device の値で、大きさ・次元・mip の段数・サンプル数・形式・用途は記述子の値をそのまま持つ。
- `destroy_texture(texture)` は、この device の識別子を持つ handle のテクスチャを表から外して解放する。別の device の handle と、表に無い識別子は何もしない。`destroy_view(view)` は何もしない。`create_sampler(desc)` は `Unsupported { op: "create_sampler", backend: Metal }` を返す。

### 確かめ方

device の要らない試験（Linux でも流れる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib texture_plan_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib create_key_tests
cargo test -p fandhe-silicon-contract --features backend-metal --lib create_key_tests
```

1 行目は `6 passed`、2・3 行目は `2 passed` の形で通る。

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
| `queries_return_the_creation_values_for_every_kind` | `Graphics` の device の `create_texture`・`destroy_texture` | 1 次元、mip 7 の 2 次元、6 層の 2 次元、4 サンプルの 2 次元、mip 3 の 3 次元、`Depth24PlusStencil8`、`RENDER_ATTACHMENT \| TRANSIENT_ATTACHMENT`、`view_formats` に `Rgba8UnormSrgb` を持つ記述子の 8 つが `Ok`。9 つの問い合わせが記述子の値と等しい。識別子が 1 から 8、device の識別子と世代が同じ device のバッファと等しい |
| `every_format_without_a_required_feature_creates_a_2d_texture` | `ComputeOnly` の device の `create_texture` | `TextureFormat::all()` のうち `required_feature()` が `None` の 42 形式は `Ok` で 9 つの問い合わせが記述子の値と等しい。ほかの形式は `Unsupported { op: "create_texture", backend: Metal }` |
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

## 段

| 段 | 内容 | Issue |
| --- | --- | --- |
| 1/3 | テクスチャの作成と作成の鍵を実装する | #4609 |
| 2/3 | テクスチャの作成と問い合わせの device の要る試験を ignore 付きで足す | #4610 |
