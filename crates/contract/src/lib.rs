//! fandhe-silicon の下-1 crate（チップごとの薄い呼び出し）。
//!
//! `fandhe-silicon-core` の共通型を入口に、Metal / Vulkan / CUDA / GL の背後実装を
//! `backend-*` feature で切り替えて提供する。`unsafe` と FFI はこの crate の backend
//! モジュールに閉じ込め（`unsafe` は `cpu_ops/neon.rs` にも置く）、公開 API は safe なラッパーとして下-2・上へ渡す。
//! 例外は、既定で無効の feature `native-handles` の裏の、ネイティブの物を受け渡す `unsafe fn` だけ。
//! CPU の演算は feature `cpu-ops` の `cpu_ops` にある。

// backend と `cpu_ops/neon.rs` の外のモジュールに `unsafe` を書けなくする（一次の守り）。内側の `allow` で外せるのは
// `deny` だけなので `forbid` は使わない。個数の固定は tests/backend_*_unsafe_count.rs と
// tests/cpu_ops_neon_unsafe_count.rs
// （方針: docs/unsafe-policy.md、spec TASK-9 のポインタ）。
#![deny(unsafe_code)]

// 置き場つきの確保と続く操作・ヒープの操作・確定で書く値の操作を扱わない背後実装の返しのマクロ。
#[cfg(any(
    feature = "backend-metal",
    all(
        any(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            feature = "backend-cuda"
        ),
        not(target_arch = "wasm32")
    )
))]
// Metal の device は macOS でだけビルドするので、ほかの OS で Metal だけを有効にすると使われない。
#[cfg_attr(
    all(feature = "backend-metal", not(target_os = "macos")),
    allow(dead_code, unused_macros)
)]
#[macro_use]
mod placement_support;

// `MemoryOps` の試験用の実装に、メモリの報告と上限の操作を足すマクロ（TASK-1827 のポインタ）。
#[cfg(all(
    test,
    any(
        feature = "backend-metal",
        all(feature = "backend-gl", feature = "api-validation")
    )
))]
#[macro_use]
#[path = "../../core/tests/common/memory_report_ops_stub.rs"]
mod memory_report_ops_stub;

// 置き場の操作を `MemoryOps` の試験用の実装に足すマクロ（TASK-1814 のポインタ）。
#[cfg(all(
    test,
    any(
        feature = "backend-metal",
        feature = "backend-cuda",
        all(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            feature = "test-support",
            not(target_arch = "wasm32")
        ),
        all(feature = "backend-gl", feature = "api-validation")
    )
))]
#[macro_use]
#[path = "../../core/tests/common/placement_ops.rs"]
mod placement_ops;

// 対応付けの操作と、確定で書く値の操作を `MemoryOps` の試験用の実装に足すマクロ。
#[cfg(all(
    test,
    any(
        feature = "backend-metal",
        all(
            feature = "backend-gl",
            feature = "api-validation",
            not(target_arch = "wasm32")
        ),
        all(
            feature = "backend-cuda",
            feature = "native-blocking-wait",
            feature = "test-support",
            not(target_arch = "wasm32")
        ),
        all(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            feature = "native-blocking-wait",
            feature = "test-support",
            not(target_arch = "wasm32")
        )
    )
))]
#[macro_use]
#[path = "../../core/tests/common/map_ops_stub.rs"]
mod map_ops_stub;

// feature ゲートのコンパイル失敗の試験（doctest のみ）。rustdoc は公開到達可能な項目の doctest しか集めないため
// `pub` にするが、`doc(hidden)` で文書には出さない。
#[doc(hidden)]
pub mod cfg_gate_doctest;

// 二重の `free` が型で拒否されることの試験（doctest のみ）。core の型へは `test-support` の構成で届くため、その裏に置く。
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod memory_free_doctest;

// コールバックの `Send` 要求が native で型として拒否されることの試験（doctest のみ）。wasm32 は `Send` を要求しないので native だけ。
#[cfg(all(feature = "test-support", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub mod callback_send_doctest;

// ビルドが持つ背後実装の集合と、含まれない背後実装の要求の照らし（TASK-139 のポインタ）。
#[cfg(feature = "contract-core")]
pub mod build_backends;

// 背後実装を束ねる instance（TASK-2967 のポインタ）。
#[cfg(feature = "contract-core")]
pub mod instance;

// 表示先の作成元を取り出す trait・作成元・表示先の型（TASK-654 のポインタ）。
#[cfg(feature = "graphics")]
pub mod surface;

// 表示先の作成元が受ける生の値と、借りたハンドルの型（TASK-654 のポインタ）。
#[cfg(feature = "graphics")]
pub mod surface_handles;

// 背後実装のモジュール。
// Metal は feature のみでゲートする（spec BUILD-22）。
#[cfg(feature = "backend-metal")]
#[allow(unsafe_code)]
pub mod backend_metal;

// Apple の target で module を含めない組でも `ash` は依存に残るので、cargo の使わない依存の警告をここで防ぐ。
#[cfg(all(
    target_vendor = "apple",
    not(feature = "backend-vulkan-portability"),
    feature = "backend-vulkan"
))]
use ash as _;

// Vulkan・CUDA は wasm32 では有効にしない（spec BUILD-23）。
#[cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#[cfg(all(feature = "backend-vulkan", not(target_arch = "wasm32")))]
#[allow(unsafe_code)]
pub mod backend_vulkan;

#[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]
#[allow(unsafe_code)]
pub mod backend_cuda;

// 名前の照らし（TASK-1918 のポインタ）。下位へ渡す名前を作る関数は、macOS の Metal だけが使う。
#[cfg(any(
    feature = "backend-metal",
    all(
        any(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            feature = "backend-cuda",
            feature = "backend-gl"
        ),
        not(target_arch = "wasm32")
    )
))]
#[cfg_attr(
    not(all(feature = "backend-metal", target_os = "macos")),
    allow(dead_code)
)]
mod object_label;

// 束縛の組と 2 つの配置を作る操作の、背後実装によらない本体（TASK-152 のポインタ）。
#[cfg(any(
    feature = "backend-metal",
    all(
        any(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            feature = "backend-cuda",
            feature = "backend-gl"
        ),
        not(target_arch = "wasm32")
    )
))]
// 使う device をビルドしない組（macOS 以外の Metal だけ・wasm32）では、本体が使われない。
#[cfg_attr(
    not(any(
        all(feature = "backend-metal", target_os = "macos"),
        all(
            any(
                all(
                    feature = "backend-vulkan",
                    any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
                ),
                feature = "backend-cuda",
                feature = "backend-gl"
            ),
            not(target_arch = "wasm32")
        )
    )),
    allow(dead_code)
)]
mod binding_ops;

// 束縛の口の試験の手順。結合テストと同じファイルを、模擬の device の GL の試験が取り込む（TASK-2655 のポインタ）。
#[cfg(all(test, feature = "backend-gl", not(target_arch = "wasm32")))]
#[path = "../tests/common/bindings.rs"]
mod binding_port_checks;

// バッファの確保と解放の数え上げと、下位の確保の台帳（TASK-204 のポインタ）。
#[cfg(all(
    any(
        all(feature = "backend-metal", target_os = "macos"),
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        ),
        feature = "backend-cuda",
        feature = "backend-gl"
    ),
    not(target_arch = "wasm32")
))]
mod resource_ledger;

// 計数器と割り当ての報告の device の要る試験の、背後実装によらない本体（TASK-204 のポインタ）。
#[cfg(all(
    test,
    any(
        all(feature = "backend-metal", target_os = "macos"),
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        ),
        feature = "backend-cuda"
    ),
    not(target_arch = "wasm32")
))]
mod resource_report_cases;

// WGSL からパイプラインを作る試験が背後実装をまたいで使う計算（TASK-1627・TASK-1629 のポインタ）。
#[cfg(all(
    test,
    any(
        feature = "backend-metal",
        all(feature = "backend-cuda", not(target_arch = "wasm32"))
    )
))]
mod wgsl_compute_cases;

// バッファの対応付けの状態と、ビューの貸し出しの数え（TASK-323・TASK-349・TASK-2648 のポインタ）。
#[cfg(any(
    feature = "backend-metal",
    all(feature = "backend-cuda", not(target_arch = "wasm32")),
    all(feature = "backend-gl", not(target_arch = "wasm32"))
))]
#[cfg_attr(
    not(any(
        all(feature = "backend-metal", target_os = "macos"),
        all(feature = "backend-cuda", not(target_arch = "wasm32"))
    )),
    allow(dead_code)
)]
mod map_ledger;

// 一時資源を置く領域の一覧と、使用中の場所が渡らないことの検査（TASK-326 のポインタ）。
#[cfg(test)]
mod transient_cases;
#[cfg(any(
    test,
    feature = "backend-metal",
    all(feature = "backend-cuda", not(target_arch = "wasm32"))
))]
#[cfg_attr(
    not(any(
        all(feature = "backend-metal", target_os = "macos"),
        all(feature = "backend-cuda", not(target_arch = "wasm32"))
    )),
    allow(dead_code)
)]
mod transient_region;

// GL は wasm32 ではモジュールを持たない（TASK-2583 のポインタ）。
#[cfg(all(feature = "backend-gl", not(target_arch = "wasm32")))]
#[allow(unsafe_code)]
pub mod backend_gl;

// DX12 の compute は Windows の target でだけモジュールを持つ（TASK-234 のポインタ）。
#[cfg(all(feature = "backend-dx12-compute", target_os = "windows"))]
pub mod backend_dx12_compute;

// `Shared` の要求に同じ device を返すための部品（TASK-172・TASK-171 のポインタ）。
#[cfg(all(
    any(
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        ),
        feature = "backend-cuda"
    ),
    not(target_arch = "wasm32")
))]
mod shared_device;

// CPU の演算（TASK-1351 のポインタ）。
#[cfg(feature = "cpu-ops")]
pub mod cpu_ops;

// `metallib` のバイト列を Metal に渡す前の検査（TASK-1680 のポインタ）。
#[cfg(feature = "backend-metal")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod metallib_check;

// バイト列を Metal とファイル越しに受け渡す一時の置き場（TASK-506・TASK-1680 のポインタ）。
#[cfg(all(feature = "backend-metal", any(target_os = "macos", all(test, unix))))]
mod metal_cache_scratch;

// パイプラインのキャッシュの入れ物を作れない背後実装が返す口（TASK-506 のポインタ）。
#[cfg(all(
    any(
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        ),
        feature = "backend-cuda"
    ),
    not(target_arch = "wasm32")
))]
mod no_pipeline_cache;

// 扱えないパイプラインの検証の指定の断り（TASK-1570 のポインタ）。
#[cfg(all(
    feature = "shader-validation",
    any(
        all(feature = "backend-metal", any(target_os = "macos", test)),
        all(
            any(
                all(
                    feature = "backend-vulkan",
                    any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
                ),
                feature = "backend-cuda"
            ),
            not(target_arch = "wasm32")
        )
    )
))]
mod no_pipeline_shader_validation;

// 記録と投入が使うパイプラインの成果物の数え（TASK-1772・TASK-1773・TASK-1774 のポインタ）。使うのは `backend_metal`・`backend_vulkan`・`backend_cuda`。
#[cfg(all(
    feature = "hot-reload",
    any(
        feature = "backend-metal",
        all(
            any(
                all(
                    feature = "backend-vulkan",
                    any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
                ),
                feature = "backend-cuda"
            ),
            not(target_arch = "wasm32")
        )
    )
))]
// 使う口は背後実装ごとに違う。使われない口は、2 つとも組むビルドで見つける。
#[cfg_attr(
    not(all(
        target_os = "macos",
        feature = "backend-metal",
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        )
    )),
    allow(dead_code)
)]
mod pipeline_artifacts;

// フローの試験が device に届けた確保・dispatch の記録・投入を控えて期待と照らす試験用の部品（TASK-433 のポインタ）。
#[cfg(all(
    test,
    any(
        feature = "backend-metal",
        feature = "backend-cuda",
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        )
    ),
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod dispatch_call_probe;

// compute のパイプラインの束縛の配置を取り出す口の、背後実装に依らない確かめの本体と、試験用の device の試験（TASK-778）。
#[cfg(all(test, feature = "test-support"))]
mod binding_layout_cases;

// 同じ口を Metal の device で確かめる試験（TASK-778）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "test-support",
    target_os = "macos"
))]
mod metal_binding_layout_device_tests;

// 2 つのフローの試験が背後実装をまたいで使う入力・CPU の参照・起動の形・判定（TASK-433 のポインタ）。
#[cfg(all(
    test,
    any(
        feature = "backend-metal",
        feature = "backend-cuda",
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        )
    ),
    feature = "test-support"
))]
mod dispatch_flow_cases;

// 2 つのフローを、背後実装の選択とカーネルの供給だけを受けて流す試験用の本体（TASK-433 のポインタ）。
#[cfg(all(
    test,
    any(
        feature = "backend-metal",
        feature = "backend-cuda",
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        )
    ),
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod dispatch_flow;

// GEMM と GEMM→加算→Relu の device の要る試験とその純粋な部品（TASK-485 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_flow_device_tests;

// 描画の出力を参照の画像と照らす device の要る試験とその純粋な部品（TASK-164 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "graphics",
    feature = "test-support"
))]
mod metal_scene_device_tests;

// 比較の行を Metal の描画の口で描いて正解の画像と照らす試験とその純粋な部品（TASK-855 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "graphics",
    feature = "test-support"
))]
mod metal_draw_gate_device_tests;

// `dispatch_ex` を含む投入で `gpu_timing` を確かめる device の要る試験（TASK-596 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "native-blocking-wait",
    target_os = "macos"
))]
mod metal_gpu_timing_dispatch_device_tests;

// バッチの積和と部分 Top-k の device の要る試験とその純粋な部品（TASK-485 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_batch_topk_device_tests;

// Metal と CUDA の多段投入の試験が共有する、背後実装によらない純粋な部品とその単体試験（TASK-637・TASK-639 のポインタ）。
#[cfg(all(
    test,
    feature = "test-support",
    any(
        feature = "backend-metal",
        all(
            feature = "backend-cuda",
            feature = "native-blocking-wait",
            not(target_arch = "wasm32")
        )
    )
))]
mod multi_dispatch_test_shared;

// 同じカーネルを同じ記録先に N 回記録して 1 回で投入する試験とその純粋な部品（TASK-637 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_multi_dispatch_device_tests;

// 数学モードと関数の精度を付けた入力の GEMM と GEMM→加算→Relu の device の要る試験とその純粋な部品（TASK-486 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_options_flow_device_tests;

// 数学モード Safe の MSL で作った 3 演算の 17 ケースと、事前にコンパイルした成果物との出力の一致の device の要る試験とその純粋な部品（TASK-486 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_options_parity_device_tests;

// 協調行列の GEMM の MSL を `MslWithOptions`（`Safe`）で流す試験の純粋な部品（TASK-984 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_options_coopmat_device_tests;

// Metal の binary archive の書き出しの再現の試験の枠と直列の試験（TASK-497 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "test-support",
    feature = "artifact-inspection",
    feature = "native-blocking-wait"
))]
mod metal_archive_repro_device_tests;

// Metal の binary archive と metallib を成果物キャッシュに通す試験の枠と、device に触らない部品（TASK-503 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "test-support",
    feature = "artifact-inspection",
    feature = "native-blocking-wait"
))]
mod metal_cache_check_device_tests;

// 壊した binary archive・metallib の読み込みの観察の試験の枠と、device に触らない部品（TASK-500 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "test-support",
    feature = "artifact-inspection",
    feature = "native-blocking-wait"
))]
mod metal_broken_artifact_device_tests;

// metallib のバイト列の入力の、壊れた中身・別の種類の中身の device の要る試験とその純粋な部品（TASK-1680 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "test-support",
    feature = "artifact-inspection",
    feature = "native-blocking-wait"
))]
mod metal_metallib_input_device_tests;

// 定数と数学モード・関数の精度を付けた特殊化の MSL の作成と投入の device の要る試験とその純粋な部品（TASK-486 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_specialized_options_device_tests;

// 数学モード Safe・関数の精度 Precise・function constant 18 個を付けた特殊化の GEMM（腕 G9）の 10 セルの device の要る試験とその純粋な部品（TASK-774 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_g9_device_tests;

// 問合せの組の作成・書き込み・解決の device の要る試験（TASK-609 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_query_set_device_tests;

// 検証の層の有無で Metal の device の値を比べる試験とその純粋な部品（TASK-1564 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "api-validation"))]
mod metal_validation_layer_device_tests;

// N・G のカーネルの出力の形の device の要る試験とその純粋な部品（TASK-933 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-metal",
    feature = "test-support",
    feature = "native-blocking-wait"
))]
mod metal_native_kernel_device_tests;

// Metal と CUDA の f32 の小さな確かめの試験が共有する、背後実装によらない純粋な部品とその単体試験（TASK-1347・TASK-1349 のポインタ）。
#[cfg(all(
    test,
    feature = "native-blocking-wait",
    any(
        feature = "backend-metal",
        all(feature = "backend-cuda", not(target_arch = "wasm32"))
    )
))]
mod native_probe_test_shared;

// f32 の小さな確かめを Metal の device で流す試験（TASK-1347 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "native-blocking-wait"))]
mod metal_native_probe_device_tests;

// N・G のソースをオフラインでコンパイルして中間表現を検索する試験とその純粋な部品（TASK-937 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_air_search_device_tests;

// 2 つの workgroup が flag と値で通信するカーネルの device の要る試験とその純粋な部品（TASK-2047 のポインタ）。
#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]
mod metal_sync_combination_device_tests;

// `Ptx` の入力から作ったパイプラインを投入する device の要る試験とその純粋な部品（TASK-524 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_ptx_device_tests;

// 協調行列の GEMM の入力と参照を作る純粋な部品とその試験（TASK-88 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_coopmat_device_tests;

// ヘッダを読む CUDA C を、include の探索先を渡した入力と渡さない入力で create_pipeline に渡す device の要る試験（TASK-526 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_cudac_options_device_tests;

// `CudaCWithOptions` に渡した定数の定義が、カーネルの出力の値に届くことを確かめる device の要る試験とその純粋な部品（TASK-1679 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_cudac_defines_device_tests;

// `CudaC` の入力から作ったパイプラインで GEMM→加算→Relu とバッチの積和→部分 Top-k を投入する device の要る試験とその純粋な部品（TASK-525 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_cudac_flow_device_tests;

// warp 組み込み関数を使う CUDA C のカーネルと CPU の参照・試験（TASK-1135 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_subgroup_device_tests;

// volatile を使う CUDA C のカーネルと CPU の参照・試験（TASK-1170 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_shader_misc_device_tests;

// N・G のカーネルの出力の形（長さ・区切り・番兵・印）を確かめる試験とその純粋な部品（TASK-952 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_native_kernel_device_tests;

// f32 の小さな確かめを CUDA の device で流す試験（TASK-1349 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    not(target_arch = "wasm32")
))]
mod cuda_native_probe_device_tests;

// N・G の 8 入口の PTX の検索の対応表と期待の判定の純粋な部品と試験（TASK-956 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_native_ptx_search_tests;

// 同じカーネルを同じ記録先に N 回記録して 1 回で投入する CUDA の試験の純粋な部品（TASK-639 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_multi_dispatch_device_tests;

// `CudaC` のカーネルから作った PTX を成果物キャッシュに通し、破損・キーの書き換え・オプションの追加を拒否して作り直したうえで `Ptx` のパイプラインを投入する device の要る試験とその純粋な部品（TASK-539 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_cache_check_device_tests;

// CUDA C のカーネルを NVRTC で直接コンパイルした PTX の再現（直列と 4 プロセス並行）を測る device の要る試験とその純粋な部品（TASK-536 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_ptx_reproduce_device_tests;

// カーネルの `printf` の文が driver の失敗のログのファイルに出るかを子のプロセスで見る device の要る試験とその純粋な部品（TASK-1569 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_shader_log_device_tests;

// `dispatch_checked` の既定の本体が CUDA の device の上で違反の宣言を拒み `dispatch_ex` を呼ばないことを数える device の要る試験とその純粋な部品（TASK-533 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_dispatch_checked_device_tests;

// `UNIFORM` を申告したバッファを CUDA C のカーネルの引数として渡して走らせ、出力を CPU の参照と比べる device の要る試験（TASK-1812 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod cuda_uniform_arg_device_tests;

// CUDA の device で、検証の層の有無によるメモリとキューの操作の値の違いを比べる device の要る試験（TASK-1566 のポインタ）。
#[cfg(all(
    test,
    feature = "backend-cuda",
    feature = "native-blocking-wait",
    feature = "test-support",
    feature = "api-validation",
    not(target_arch = "wasm32")
))]
mod cuda_validation_layer_device_tests;

// `dispatch_checked` の既定の本体が Vulkan の device の queue の上で `dispatch_ex` を呼ぶ回数を数える試験とその純粋な部品（TASK-449 のポインタ）。
#[cfg(all(
    test,
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    ),
    feature = "native-blocking-wait",
    not(target_arch = "wasm32")
))]
mod vulkan_dispatch_checked_device_tests;

// 試験のカーネル 3 つの SPIR-V を宣言つきの口で流し、CPU の参照と照らす試験と、その入力と期待の部品（TASK-507 のポインタ）。
#[cfg(all(
    test,
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    ),
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod vulkan_spirv_artifacts_device_tests;

// 2 つのフローを Vulkan の SPIR-V のカーネルで流す device の要る試験と、起動の形の部品（TASK-507 のポインタ）。
#[cfg(all(
    test,
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    ),
    feature = "native-blocking-wait",
    feature = "test-support",
    not(target_arch = "wasm32")
))]
mod vulkan_flow_device_tests;

// Rust のソースから `&str` の raw 文字列リテラルを取り出す純粋な関数の単体試験（TASK-527 のポインタ）。
#[cfg(all(test, feature = "test-support", not(target_arch = "wasm32")))]
mod cuda_kernel_literals_pure_tests;

// 試験用の device で submit から poll と CPU の参照の一致までを流す単体試験（TASK-642 のポインタ）。
#[cfg(all(test, feature = "test-support"))]
mod stub_flow_tests;
