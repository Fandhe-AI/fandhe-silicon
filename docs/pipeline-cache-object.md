# パイプラインのキャッシュの入れ物とバイト列の封筒の所在（TASK-506）

パイプラインのキャッシュの入れ物と操作、取り出したバイト列に付ける封筒、合わないバイト列を断る理由の型の所在と動きを置く。成果物キャッシュの照合は [artifact-cache-check](artifact-cache-check.md)、保存先の名前は [pipeline-cache-name](pipeline-cache-name.md)、キャッシュキーは [pipeline-cache-key](pipeline-cache-key.md)。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/pipeline_cache.rs`（feature の条件なし・`unsafe` なし） |
| 入れ物と記述子 | `fandhe_silicon_core::pipeline_cache::{PipelineCacheHandle, PipelineCacheDescriptor}` |
| 操作の集まり | `fandhe_silicon_core::pipeline_cache::PipelineCacheOps`。`Device::pipeline_caches()` が返す（既定は `None`） |
| 渡して作る操作 | `ComputeOps::create_pipeline_reported`。指定は `PipelineCreationOptions`、報告は `CreationReport` |
| 断る理由の型 | `fandhe_silicon_core::pipeline_cache::PipelineCacheRejectReason`（6 値・`#[non_exhaustive]`） |
| エラーの値 | `ContractError::PipelineCacheRejected { reason }`。`failure_class` は `Initialization`、`ErrorFilter::of` は `Some(Validation)` |
| 背後実装の側の関数 | `__backend_seal`（付ける）・`__backend_open`（照らして中のデータを返す）。どちらも `#[doc(hidden)]` |

## 入れ物と操作

| 操作 | 動き |
| ---- | ---- |
| `PipelineCacheOps::create_cache` | 空の入れ物を作る。値は呼び出し側が持ち、落とすと背後実装の物も手放す |
| `PipelineCacheOps::pipeline_cache_data` | 中身を封筒の付いたバイト列で返す。取り出す間は `&mut` で占有する |
| `ComputeOps::create_pipeline_reported` | `PipelineCreationOptions` の `cache` に入れ物があれば使って作り、ハンドルと `CreationReport` を返す。報告の無い欄は `None` |

- `PipelineCacheHandle` は複製できず、`Send`・`Sync` を持たない。`{:?}` は中身を出さない
- 入れ物を渡さない作成は、入れ物を使わない。device は入れ物を持たない
- 既定の `create_pipeline_reported` は、入れ物の無い指定なら `create_pipeline` を 1 回呼んで報告の無い値を添え、入れ物のある指定なら作らずに `UnsupportedExtensionDefault` を返す
- `STRICT_WEBGPU_COMPLIANCE` の旗を持たせた device では、入れ物を作る・取り出す・渡して作る操作が、中の device を呼ぶ前に `Unsupported` になる

## Metal

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/contract/src/backend_metal.rs` の `impl PipelineCacheOps for MetalDevice` と `create_pipeline_reported` |
| 使える線 | Apple の GPU family の世代が 3 以上で、macOS の版が 11.0 以上（`pipeline_cache_supported`）。外れと、世代を捕捉できないときは `Unsupported` |
| 照らす順 | ロスト（`DeviceLost`）→ 使える線（`Unsupported`）→ 別の device の入れ物（`DeviceMismatch`）→ 入れ物と組にできない入力（`Unsupported`）→ `create_pipeline` と同じ照らし |
| 入れ物の中身 | `MTLBinaryArchive` |
| 渡さない入力 | `Metallib` は、別の device の入れ物の照らしの後に `Unsupported`（取り出すデータに読み込み元のパスが入ることがあるため。[metal-metallib-input](metal-metallib-input.md)） |
| 渡して作る | 関数を archive へ足してから、その archive を渡して状態を作る。足せなければ `ArtifactRejected { kind: "binary-archive" }` でパイプラインを作らない。報告の欄はどちらも `None` |
| 取り出す | 一時の置き場のファイルへ書き出して読み、置き場を消してから封筒を付ける。作る・書き出す・読む・消すの失敗は `BackendFailure` |
| 封筒の識別 | OS の版の文字列と device 名を NUL でつないだ文字列の SHA-256。先頭の 8 バイトは [pipeline-cache-key](pipeline-cache-key.md) の版の欄の値と同じ |
| 能力の問合せ | `feature:PIPELINE_CACHE` は、表に行の無い鍵の値を返す |

一時の置き場（`crates/contract/src/metal_cache_scratch.rs`）:

- 場所は `std::env::temp_dir()` の下。絶対・UTF-8 でなければ失敗にする
- 取り出しのたびに、`fandhe-silicon-cache-<PID>-<連番>` のディレクトリを権限 `0700` で新しく作る。既にある名前（シンボリックリンクを含む）は使わず、次の番号で 16 回まで作り直す
- 使い終わりにディレクトリごと消す。消せなければ値を返さずに失敗にする。途中で失敗した道でも消す。プロセスが途中で止められたときは残る
- 失敗の文字列にパスを載せない
- 同じ置き場を `Metallib` の入力も使う（[metal-metallib-input](metal-metallib-input.md)）

## Vulkan・CUDA・GL

| 背後実装 | 動き |
| -------- | ---- |
| Vulkan・CUDA | `Device::pipeline_caches()` は `Some`。作る・取り出す操作と、入れ物のある `create_pipeline_reported` は、device の状態と引数を見ずに `Unsupported` を返す。入れ物の無い `create_pipeline_reported` は `create_pipeline` を 1 回呼ぶ（`crates/contract/src/no_pipeline_cache.rs`） |
| GL | `Device::pipeline_caches()` は既定の `None` |

`feature:PIPELINE_CACHE` の問合せは、Vulkan は表に行の無い鍵の値、CUDA は `Unsupported` を返す。

## 封筒の並び

頭部は 88 バイトで、直後にデータが続く。整数は符号なしのリトルエンディアンで、詰め物は無い。

| 位置 | 長さ | 項目 | 合わないときの理由 |
| ---- | ---- | ---- | ------------------ |
| 0 | 8 | 目印 `FSPCACHE` | `NotAnEnvelope` |
| 8 | 4 | 封筒の版（`1`） | `UnknownVersion` |
| 12 | 4 | 背後実装の種類（Metal は `1`、Vulkan は `2`） | `OtherBackend` |
| 16 | 32 | device の識別 | `OtherDevice` |
| 48 | 8 | データのバイト数 | `LengthMismatch` |
| 56 | 32 | データの SHA-256 | `HashMismatch` |

- 照らす順は表の上から。頭部の長さは、種類が合った後、識別より前に見て、足りなければ `LengthMismatch` になる。最初に合わなかった理由だけを返す
- 目印より短い列は `NotAnEnvelope`。目印が合い、版か種類の欄が途中で切れている列は `LengthMismatch`
- 封筒に書かれた長さは、残りのバイト数とちょうど同じでなければ断る。0 も断る。その長さで確保はしない
- `__backend_seal` は、番号の無い背後実装と空のデータに `None` を返す
- 理由の値とエラーの文字列は、封筒から読んだ中身を持たない
- 封筒は壊れと取り違えを見つけるためのもので、作り手が本物かは確かめない

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/pipeline_cache_ops.rs` | 入れ物の値と、渡して作る操作の既定の本体 |
| `crates/core/tests/scoped_device_forward.rs`・`scoped_device_strict.rs`・`device_trace_ops.rs` ほか | 包みの device が 3 つの操作を中へ 1 回ずつ渡すこと・旗での拒否・記録の 1 行 |
| `crates/core/tests/query_set_device_default.rs` | `Device::pipeline_caches()` の既定が `None` |
| `crates/core/tests/pipeline_cache_envelope.rs` | 並びと位置・欄ごとの 1 バイトの変化と理由・すべての切り方・合わない欄が 2 つ以上あるときの順・0 と大きすぎる長さ・番号の無い背後実装 |
| `crates/contract/src/metal_cache_scratch.rs` | 一時の置き場の権限・名前の衝突・後始末・失敗の文字列（unix） |
| `crates/contract/src/backend_metal.rs` の `pipeline_cache_tests` | 使える線・封筒の識別・能力の問合せの値（どの OS でも流れる） |
| `crates/contract/tests/backend_metal_pipeline_cache.rs`・`backend_metal.rs` の `pipeline_cache_device_tests` | Metal の device の要る試験（`#[ignore]`） |
| `crates/contract/src/no_pipeline_cache.rs`・`crates/contract/tests/no_pipeline_cache_wiring.rs` | Vulkan・CUDA が返す口の動きと、2 つの背後実装がそれを返すこと（device に触らない） |
| `crates/core/src/pipeline_cache.rs`・`error.rs`（doctest） | 入れ物の複製・スレッドの外への受け渡し・取り出しの間の借用が拒まれること・`match` に `_` が要ること・エラーの文字列と失敗の種類 |

```sh
cargo test -p fandhe-silicon-core --test pipeline_cache_envelope --test pipeline_cache_ops
cargo test -p fandhe-silicon-core --doc pipeline_cache
cargo test -p fandhe-silicon-contract --features backend-metal --lib cache
```

device の要る試験（macOS）:

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,artifact-inspection --test backend_metal_pipeline_cache -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal --lib pipeline_cache_device_tests -- --ignored
```

`only_the_functions_created_through_the_cache_are_in_the_archive` と `the_data_holds_the_functions_created_through_the_cache` は archive を読むので、環境変数 `MTL_SHADER_VALIDATION` があると失敗にする。
