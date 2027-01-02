# Vulkan の背後実装のテクスチャの作成（TASK-400）の所在と本リポの現状

Vulkan の背後実装の device は、`Device::textures()` からテクスチャを作る口を返す。`create_texture`・`destroy_texture` が動き、作成の鍵 `API_DEVICE_CREATE_TEXTURE` に値を返す。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-400。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| テクスチャの口 | `crates/contract/src/backend_vulkan/texture.rs` の `impl TextureOps for VulkanDevice`。子モジュールは非公開 | 同ファイル |
| cfg | feature `backend-vulkan`、かつ `not(target_arch = "wasm32")`。`graphics` などの feature によらない。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 作る形の照らし | 同じファイルの `plan_texture`（形式の表 `FORMATS`・用途・`view_formats`・サンプル数）と `check_texture_limits`（形式ごとの上限）。後者を通った値が `CheckedTexture` で、非公開の module `checked` の `new` だけが作り、image の作成はこの値だけを受ける | 同ファイル |
| 作成と後始末 | 同じファイルの `check_texture_request`・`create_and_register`・`create_raw_texture`・`release_texture_parts` | 同ファイル |
| 下位の呼び出し | 同じファイルの `TextureCalls` と、その実物の `VulkanTextureCalls`。`unsafe` はこの実物の中だけにある | 同ファイル |
| 破棄で外すテクスチャの選び | 同じファイルの `take_texture` | 同ファイル |
| テクスチャの表 | 同じファイルの `TextureTable`。バッファの表 `Buffers` の欄 `textures` に置く。1 件は、作成のときの記述子の値と `VkFormat` も持つ | `grep -n 'textures: texture::TextureTable' crates/contract/src/backend_vulkan.rs` |
| 確保の数の照らし | `crates/contract/src/backend_vulkan.rs` の `admit_native_allocation`。使用中の数は `Buffers::in_use_allocations` がテクスチャも数える | 同ファイル |
| `textures()` | 同じファイルの `impl Device for VulkanDevice` | 同ファイル |
| 作成の鍵 | 同じファイルの `vulkan_capability_of` の先頭と、`texture::create_texture_query` | 同ファイル |
| 試験 | `backend_vulkan::texture::tests`。device に触らない | 下の「確かめ方」 |
| unsafe の個数 | `crates/contract/tests/backend_vulkan_unsafe_count.rs` の `src/backend_vulkan/texture.rs` の行 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` |

## テクスチャの作成と作成の鍵（1/3）

### 口

`textures()` は、プロファイルによらず、実効の Vulkan の版が 1.3 以上の device で `Some` を返し、1.3 未満では `None` を返す。

### 作成で照らす順と返す値

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | ロストの後 | `DeviceLost`（呼んだ時点の世代） |
| 2 | core の `validate_texture_descriptor`（1 辺の上限は `limits().max_texture_size`、層数の上限は `u32::MAX`） | その検査のエラーをそのまま返す |
| 3 | 作らない記述子（下の一覧） | `Unsupported` |
| 4 | device が開いていない | `DeviceUnavailable` |
| 5 | 形式と用途の組の問合せ（`vkGetPhysicalDeviceImageFormatProperties`）が `VK_ERROR_FORMAT_NOT_SUPPORTED`、または 1 mip・1 層・1 サンプルも作れない答え | `Unsupported` |
| 6 | 幅・高さ・奥行き・層数・mip の段数のどれかが問合せの上限を超える。上限ちょうどは次へ進む | `InvalidArgument`（超えた軸と上限の値を英語で載せる） |
| 7 | 要るサンプル数が問合せの `sampleCounts` に無い | `Unsupported` |
| 8 | 問合せのそのほかの失敗（メモリ不足を含む） | `BackendFailure` |
| 9 | バイト数（1 テクセルのバイト数 × 幅 × 高さ × 奥行き・層数 × サンプル数）が `u64` のあふれ | `InvalidArgument` |
| 10 | 識別子が尽きた、合うメモリ型が無い（大きさが 1 回の確保の上限を超える場合を含む）、生きている確保の数が `maxMemoryAllocationCount` に届いている、メモリ不足 | `AllocationFailed`（バイト数を載せる） |
| 11 | 下位のそのほかの失敗 | `BackendFailure` |

`Unsupported` の `op` は呼んだ操作の名前、`backend` は `Vulkan`。形式と用途の組の問合せは作成のたびに呼ぶ。下位の作成の失敗ではロストの印を立てない。途中で失敗したときは、作り終えた分を image・メモリの順に解放し、表に項目を残さず、識別子も進めない。

### 受けない記述子

次の記述子は `Unsupported` で、下位の API を呼ばない。

- 形式が表 `FORMATS` に無いもの。表は 39 形式で、機能を要する形式は含まない。`Stencil8`・`Depth24Plus`・`Depth24PlusStencil8` は device の記録に形式が無いときだけここに入る（[選んだ形式でのテクスチャの作成](vulkan-texture-format-query-depth-stencil.md)）。`Depth32FloatStencil8` は常に入る
- 用途に `TRANSIENT_ATTACHMENT` か `STORAGE_ATOMIC` を含むもの
- `view_formats` に元の形式と違う形式を含むもの
- サンプル数が 1 と 4 以外のもの、サンプル数が 4 で層数が 2 以上のもの

### 作る資源

| 項目 | 内容 |
| ---- | ---- |
| 形式 | 表 `FORMATS` の 1 対 1 の写し（例: `Rgb9e5Ufloat` は `E5B9G9R9_UFLOAT_PACK32`、`Depth32Float` は `D32_SFLOAT`）。ただし `Stencil8`・`Depth24Plus`・`Depth24PlusStencil8` の `VkFormat` は表 `FORMATS` ではなく、device の記録に残した選んだ形式から来る。`VkFormat` は公開しない |
| 用途 | `COPY_SRC`→`TRANSFER_SRC`、`COPY_DST`→`TRANSFER_DST`、`TEXTURE_BINDING`→`SAMPLED`、`STORAGE_BINDING`→`STORAGE`、`RENDER_ATTACHMENT`→色は `COLOR_ATTACHMENT`・深度は `DEPTH_STENCIL_ATTACHMENT` |
| image | 種類は次元のとおり、奥行きは 3 次元で奥行き（ほかは 1）、層数は 1 次元・2 次元で層数（3 次元は 1）、mip の段数とサンプル数は記述子のとおり。`OPTIMAL`・`EXCLUSIVE`・初めの配置は `UNDEFINED`・作成の旗は無し |
| メモリ | `DEVICE_LOCAL` の型に image 1 つ分を確保して結び付ける。作成の時に内容は埋めない |
| handle | `TextureHandle::__backend_new` で、記述子の値を持つ。識別子は 1 から払い出し、再利用しない。描画先の表とは別の表 |

### 作成の鍵

`API_DEVICE_CREATE_TEXTURE` は、判定の材料を捕捉し、かつ実効の版が 1.3 以上の device で `S2`、捕捉が無いか 1.3 未満のとき `S0`。どちらも理由と根拠は無い。`API_DEVICE_CREATE_SAMPLER` も同じ値を返す（[vulkan-sampler-create](vulkan-sampler-create.md)）。

### 破棄ほか

- `destroy_texture`: この device の識別子で、払い出しの世代と識別子が表にある handle だけを外し、image・メモリの順に解放する。別の device の handle と表に無い handle は何もしない。ロストの後も解放する
- `create_view`: 引数を照らして断りを返し、通っても `Unsupported { op: "create_view", backend: Vulkan }`（[vulkan-texture-view](vulkan-texture-view.md)）
- `destroy_view`: 何もしない
- `create_external_texture`: `Unsupported { op: "create_external_texture", backend: Vulkan }`。`destroy_external_texture` は何もしない（TASK-373）
- `create_sampler`: サンプラーを作る（[vulkan-sampler-create](vulkan-sampler-create.md)）
- device の破棄: 表に残るテクスチャを、描画先と同じ位置で解放する。投入の資源を漏らすときは破棄しない

## device の要る試験（2/3）

`crates/contract/tests/backend_vulkan_texture.rs`（`required-features` は `backend-vulkan` と `fault-injection`）。公開の口（`VulkanDeviceProvider::request` から `Device::textures()`）だけを呼ぶ。どれも `#[ignore = "requires a Vulkan device"]` で、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `both_profiles_have_textures_and_answer_s2_for_the_create_texture_key` | 2 つのプロファイルで `textures()` が `Some`、作成の鍵とサンプラーの作成の鍵がどちらも S2（理由・根拠なし） |
| `creation_after_a_simulated_loss_is_device_lost` | 模擬のロストの後の作成が `DeviceLost`（世代は device の値）、ロストの前の handle の問い合わせは記述子のまま、ロストの後も破棄できる |
| `formats_in_the_table_create_a_2d_texture_and_others_are_unsupported` | 形式の表の 39 形式は作れるか `Unsupported`、表に無い形式は `Unsupported`、`Rgba8Unorm` は作れる。`Stencil8`・`Depth24Plus`・`Depth24PlusStencil8` は形式の鍵の問合せが `S2` なら作れて問い合わせが一致し、`Unsupported` なら `Unsupported` |
| `queries_return_the_creation_values_for_every_kind` | 次元・層・mip・サンプル数の 6 種類で 9 つの問い合わせが記述子と等しく、識別子が 1 から続き、device の識別子と世代がバッファと等しい。`create_view` と `create_external_texture` は `Unsupported` |
| `rejected_descriptors_do_not_use_an_identifier` | 作らない形は `Unsupported`（選びの記録に形式が無い深度・ステンシルの 3 形式を含む）、不正な記述子は `InvalidArgument`、拒んだ作成で識別子が飛ばない |
| `texture_kind_keys_agree_with_what_create_texture_makes` | 2 つのプロファイルで、描画先の用途・マルチサンプル・一時的な描画先の 3 つの鍵の答えと、その形のテクスチャを作れるかが合う |

前提: 実効の版が 1.3 以上の device（1.3 未満では、`Profile::ComputeOnly` の `textures()` が `None`、`Profile::Graphics` の request が `DeviceUnavailable` で、試験は落ちる）。`Profile::Graphics` を使う試験は feature `graphics` を足して流す（無いと request が `InvalidCombination`）。

件数だけを確かめるコマンド（`6 ignored` で通る）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_texture
```

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::texture
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::texture
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

試験は下位の呼び出しを記録するだけの値で、作る形の拒否が下位の作成を呼ばないこと、上限の超過、形式の表、バイト数の計算とあふれ、失敗時の後始末の順、識別子の払い出しと尽きたとき、別の device の handle の無視、作成の鍵の値を確かめる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-400。ポインタのみ）。

### device に触らない試験

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::texture
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::texture
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

通るときの出力で見るところ:

- 先の 2 本は `test result: ok.` の行で `failed` が 0、`passed` が 0 でない。フィルタは部分一致なので、試験の名前がすべて `backend_vulkan::texture::` で始まることも見る。同じ module にある device の要る試験は `ignored` に数えられる
- 後の 1 本は `test result: ok. 1 passed; 0 failed`（この試験は `required-features` を持たない）

### device の要る試験の件数

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_texture
```

通るときの出力は `0 passed; 0 failed; 6 ignored`。

### device の要る 6 本

どれも `#[ignore = "requires a Vulkan device"]` で、`--ignored` を付けたときだけ走る。`both_profiles_have_textures_and_answer_s2_for_the_create_texture_key` と `texture_kind_keys_agree_with_what_create_texture_makes` は `Profile::Graphics` を request するので、feature `graphics` を足す。実効の版が 1.3 未満の device では、`Profile::ComputeOnly` の device の `textures()` が `None`、`Profile::Graphics` の `request` が `DeviceUnavailable` になる（描画の device の要件は [vulkan-graphics-device](vulkan-graphics-device.md)）。試験は `textures()` の `None` で落ちる（上の 2 本も `Profile::ComputeOnly` を先に照らす）。

6 本をまとめて流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_texture -- --ignored
```

通るときの出力は `6 passed; 0 failed`。

1 本ずつ流す。通るときの出力は `1 passed`。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_texture -- --ignored --exact both_profiles_have_textures_and_answer_s2_for_the_create_texture_key
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_texture -- --ignored --exact creation_after_a_simulated_loss_is_device_lost
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_texture -- --ignored --exact formats_in_the_table_create_a_2d_texture_and_others_are_unsupported
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_texture -- --ignored --exact queries_return_the_creation_values_for_every_kind
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_texture -- --ignored --exact rejected_descriptors_do_not_use_an_identifier
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_texture -- --ignored --exact texture_kind_keys_agree_with_what_create_texture_makes
```

## 描画先の用途とマルチサンプルの 3 つの鍵（TASK-1965）

`query` が次の 3 つの鍵に返す値。値は、捕捉の有無と、捕捉した実効の版（1.3 以上か）で決まる。

| 鍵 | 版が 1.3 以上 | 版が 1.3 未満 | 捕捉が無い |
| -- | ------------- | ------------- | ---------- |
| `TEXTURE_RENDER_ATTACHMENT` | `S2`・`RuntimeApi` | `Unsupported`・`NotSupported`・`RuntimeApi` | `S0` |
| `TEXTURE_MULTISAMPLE` | `S2`・`RuntimeApi` | `Unsupported`・`NotSupported`・`RuntimeApi` | `S0` |
| `TEXTURE_TRANSIENT_ATTACHMENT` | `Unsupported`・`NotSupported`（根拠なし） | `Unsupported`・`NotSupported`（根拠なし） | `S0` |

- `Profile::ComputeOnly` と `Profile::Graphics` で値を分けない
- `create_texture` は `TRANSIENT_ATTACHMENT` を含む用途を `Unsupported` で断り、一時的な描画先を作らない
- device の要る試験は `texture_kind_keys_agree_with_what_create_texture_makes`（`crates/contract/tests/backend_vulkan_texture.rs`。`#[ignore = "requires a Vulkan device"]`）。2 つのプロファイルで、鍵の答えと、その形のテクスチャを作れるかを照らす
