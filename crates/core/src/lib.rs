//! fandhe-silicon の共通型 crate。
//!
//! device・メモリ・実行・同期・能力問合せ・診断について、下-1（`fandhe-silicon-contract`）・
//! 下-2（`fandhe-silicon-exec`）・上（`fandhe-silicon-upper`）の 3 段で受け渡す型を定義する。
//! チップ固有の型はここへ持ち込まない。
//!
//! 能力の段階・データ規模・常駐位置・数値型から経路の候補を返す決定表の純関数と型（`decision` モジュール）も feature の条件なしで公開される。
//!
//! 背後実装の種類を要素にする集合の型（`backend_set` モジュール）も feature の条件なしで公開される。
//!
//! 名前を付けた group と rank の型と、集合通信の完了の値・要求の型（`collective` モジュール）も feature の条件なしで公開される。
//!
//! adapter の選択の指定と、adapter の情報の型（`adapter` モジュール）も feature の条件なしで公開される。
//!
//! 外部依存なしの SHA-256（`hash` モジュール）は feature の条件なしで公開され、製品の経路から使える。
//! 実行まわりの共通の型（`execution` モジュール。パイプライン生成の入力の型・引数の宣言の型・キャッシュキーの型・引数の宣言の C4〜C8 を判定する純粋関数・引数の宣言の C1・C3 を判定する純粋関数・C1・C3 と C4〜C8 を続けて判定する純粋関数・間接実行の引数の型・その範囲と整列の検査・`first_instance` の判定・起動の前に定数の長さとスレッドグループの大きさと共有メモリを照らす純粋関数・間接の dispatch のグループ数の判定・投入をしない dispatch の入口・compute のパイプラインの作成の指定の型・dispatch ごとの指定の型と時刻の書き込みの指定を照らす純粋関数・パイプライン統計のフラグの組と問合せの結果の大きさ・問合せの組の個数と解決先の検査）も feature の条件なしで公開される。
//! バッファの用途・ハンドル・メモリ操作のトレイトとバッファの引数検査の純粋関数（`memory` モジュール）も feature の条件なしで公開される。バッファの部分範囲の型（`BufferSlice`）と、範囲・全体を `binding` の束縛の値へ写す口も同じモジュールにある。書き込み用のビューの型（`MappedRangeMut`）も同じモジュールにある。
//! ただし `MemoryOps::download_blocking` は feature `native-blocking-wait` の裏にある。
//! 束縛の宣言・束縛の組・束縛の組の配置・パイプラインの配置の型（`binding` モジュール）も feature の条件なしで公開される。束縛の組の項目を配置・バッファの長さ・上限に照らす純粋関数も同じモジュールにある。上限を受けずに項目を照らす純粋関数も同じモジュールにある。配置の宣言の数と番号を上限に照らす純粋関数と、動的なオフセットを照らす純粋関数も同じモジュールにある。束縛の番号の重なり・immediate データの大きさ・束縛の組の配置の互換を照らす純粋関数も同じモジュールにある。device から組と 2 つの配置を作る操作の集まりの trait も同じモジュールにある。
//! 成果物キャッシュのエントリの型・読み込み時の照合・台帳・利用者が与える保存と読み込みの口・区画のキー（`artifact_cache` モジュール）も feature の条件なしで公開される。
//! パイプラインのキャッシュの入れ物・操作の集まりの trait・作成に添える指定と報告・バイト列の封筒と断る理由の型（`pipeline_cache` モジュール）も feature の条件なしで公開される。
//! instance の記述子とメモリ予算の閾値の型、GL の背後実装への指定の型、instance と adapter の trait（`instance` モジュール）も feature の条件なしで公開される。その場で結果を返す `SyncInstance`・`SyncAdapter` と `AdapterList` は feature `sync-request` の裏にある。
//! instance の旗の集合の型（`instance_flags` モジュール）も feature の条件なしで公開される。
//! `STRICT_WEBGPU_COMPLIANCE` を立てたときの機能 ID の絞り（`strict_gate` モジュール）も feature の条件なしで公開される。
//! エラー・完了状態・理由の型（`error` モジュール）と、能力問合せの型（`capability` モジュール）、device の要求・所有形態の型（`device` モジュール）も feature の条件なしで公開される。
//! ただし `device::DeviceProvider` は feature `sync-request` を有効にしたときだけ公開される。
//! device の記述子の型と、記述子の値の検査・申告を能力の問合せに当てる検査（`device_descriptor` モジュール）も feature の条件なしで公開される。
//! 描画先の handle の型と、device の識別子の照合の関数（`render_target` モジュール）も feature の条件なしで公開される。
//! テクスチャの形式の型と、機材に依らない性質を返す関数（`texture_format` モジュール）も feature の条件なしで公開される。
//! storage texture の格納形式の型と、テクスチャの形式との写し（`storage_format` モジュール）も feature の条件なしで公開される。
//! テクスチャの形式の問合せの鍵の一覧と、機能一覧の行・形式の値との対応の表（`texture_format_key` モジュール）も feature の条件なしで公開される。
//! 形式ごとの能力の値の型と組み立ての口（`texture_format_features` モジュール）も feature の条件なしで公開される。
//! 機能の問合せの鍵の定数と一覧（`feature_key` モジュール）も feature の条件なしで公開される。
//! 能力の表の行の型と、鍵で行を引く関数と行の無い鍵に返す値（`capability_table` モジュール）も feature の条件なしで公開される。
//! 能力の要求の型と、要求を引く表の行・宣言とまとめる関数・段階の比較・能力の問合せに当てる関数（`capability_requirement` モジュール）も feature の条件なしで公開される。確かめの結果を問合せの値へ写す型と、操作の入口の有無を照らす関数（`entry_gate` モジュール）も同じく条件なしで公開される。操作の口の群の型と、群の問合せの値を返す関数（`entry_group` モジュール）も同じく条件なしで公開される。次元と範囲の形を照らす関数と型（`shape_check` モジュール）も条件なしで公開される。OS が持つ計算のカーネルの集まりを使えるかを判定する関数（`system_kernel_library` モジュール）も条件なしで公開される。範囲外のアクセスの結果の保証の鍵と階の型は `out_of_bounds_access` モジュール。compute の拡張の能力の鍵と同期の語彙の型は `compute_extension` モジュール。列の割り当て方針と本数の上限の型・番号を求める関数は `queue_assignment` モジュール。
//! 行列とベクトルの記述子と、写しの範囲を照らす関数（`matrix` モジュール）も条件なしで公開される。
//! 上限と downlevel の問合せの鍵の定数と一覧（`limit_key`・`downlevel_key` モジュール）も feature の条件なしで公開される。
//! 値を指す鍵の型と、上限の値の鍵の定数と一覧（`value_key` モジュール）も feature の条件なしで公開される。
//! 値を返す鍵と段階を返す鍵の定数と一覧、上限の値の型 `LimitValue` と問合せの結果の型 `LimitValueQuery`（`with_value`・`unsupported`・`capture_failed` で作り、`level`・`value` などで読む）、配列の配置の制約の組 `ArrayLayoutConstraint`（`limit_value` モジュール）も feature の条件なしで公開される。
//! テクスチャの次元・大きさ・用途・記述子の型と、テクスチャを指す handle とその問い合わせ（`texture` モジュール）も feature の条件なしで公開される。テクスチャの作成の記述子を照らす純粋関数、操作の時点の用途と view の形式を照らす純粋関数、storage texture の束縛のアクセスの値の型、その束縛の用途とシェーダーの宣言との照合の純粋関数も同じモジュールにある。テクスチャを作る操作の集まりの trait（`TextureOps`）も同じモジュールにある。テクスチャをコピーの転送元・転送先として指す指定の値の型も同じモジュールにある。テクスチャの view の型と、view の元のテクスチャを返す問い合わせも同じモジュールにある。テクスチャと view を破棄する操作も `TextureOps` にある。view を作る操作も `TextureOps` にある。外部テクスチャの型と、作る・破棄する操作と、平面の照合の純粋関数も同じモジュールにある。サンプラーを作る操作も `TextureOps` にある。テクスチャの view の記述子・次元・aspect の型も同じモジュールにある。view の記述子の解決と検査の純粋関数も同じモジュールにある。テクスチャの作成の記述子を能力の問合せの値に照らす純粋関数も同じモジュールにある。テクスチャの理論上の大きさ（目安の値）を求める純粋関数も同じモジュールにある。
//! サンプラーの記述子の欄の値の型（`sampler` モジュール）も feature の条件なしで公開される。サンプラーの記述子と、サンプラーを指す handle も同じモジュールにある。サンプラーの比較関数の値の型も同じモジュールにある。サンプラーの記述子の検査と、検査を通った値の型も同じモジュールにある。
//! テクスチャまわりの拡張の能力の鍵の定数と一覧（`texture_extension_key` モジュール）も feature の条件なしで公開される。
//! 能力の拡張の鍵の定数と一覧（`capability_extension_key` モジュール）も feature の条件なしで公開される。
//! 外部と共有する同期の種類の能力の鍵の定数と一覧（`external_sync_key` モジュール）も feature の条件なしで公開される。
//! 表示の拡張の能力の鍵の定数と一覧、鍵ごとの問合せの答えを決める関数（`surface_extension_key` モジュール）も feature の条件なしで公開される。
//! 表を返す能力の問合せの型（`capability_entries` モジュール）も feature の条件なしで公開される。
//! CUDA Tile の成果物の入口の種類と、入口の有無の問合せの行の型（`cuda_tile` モジュール）も feature の条件なしで公開される。
//! 問合せの組の型・操作の集まりの trait・解決先の完了を確かめた状態の台帳（`query_set` モジュール）も feature の条件なしで公開される。
//! BLAS を指す handle、加速構造の入力の頂点の形式の型、TLAS の値とインスタンスの型、BLAS の圧縮の準備の状態の型、加速構造のフラグと作成・構築の記述の型と検査、インスタンスの検査（`ray_tracing` モジュール）も feature の条件なしで公開される。
//! 複素数の値の型と、ホストのバイト列との変換、演算を記録先に積む口の trait・精度の型・能力の鍵・引数の検査（`complex` モジュール）も feature の条件なしで公開される。
//! SPIR-V のバイト列から語の列を作る型と関数（`spirv` モジュール）と、`const` の文脈で語の列を作るマクロ `spirv_words_const!`（crate の根）も feature の条件なしで公開される。
//! コンパイルの診断の型と、行・列から offset を求める関数（`compile_diagnostic` モジュール）も feature の条件なしで公開される。診断の一覧を返す操作の口は `execution::ComputeOps::compile_diagnostics`。パイプラインのコンパイル結果の情報の値の型と問合せの鍵（`pipeline_compile_info` モジュール）も feature の条件なしで公開される。取得の口は `execution::ComputeOps::pipeline_compile_info`・`pipeline_occupancy`。
//! スレッドの総数を渡す dispatch と最大のスレッド数の問合せの鍵（`thread_dispatch_key` モジュール）も feature の条件なしで公開される。
//! 検証レイヤーの不正を利用側へ届ける受け口（`validation` モジュール）と、失敗の種類を返す入口（`error` モジュールの `FailureClass`）も同じく条件なしで公開される。捕捉されなかったエラーの口と保持の部品・エラーの範囲の種類の型（`error_scope` モジュール）も条件なしで公開される。エラーの範囲の開始と終了（`ErrorScopes`・`ErrorScope`）も同じ module にある。診断メッセージの値の型（`diagnostic_message` モジュール）も条件なしで公開される。
//!
//! feature `native-blocking-wait` を有効にしたときだけ、N・G のカーネルを走らせる口の型と trait と、その口と `memory()` だけで f32 の小さな確かめを流す関数 `run_f32_probe`（`native_kernel` モジュール）が公開される。
//!
//! feature `ext-interop` を有効にしたときだけ、相互運用の公開の型と `ExternalInterop` の trait（`interop` モジュール）が公開される。
//!
//! feature `test-support` を有効にしたときだけ、背後実装の出力を比べるための検証用の道具
//! （`parity` モジュール）と、契約の試験の共通の枠（`test_frame` モジュール。宣言と実行の可否、結果のラベルの決定、組み合わせごとの集計）と、
//! 流し直しの照合の型と実行の口（`rerun` モジュール）と、能力の問合せの共通の規則の試験の部品（`capability_rule` モジュール）と、能力の表の鍵と値の検査の道具と差分の台帳の行の型（`capability_table_check` モジュール）と、形式の問合せの鍵を能力の問合せの口へ流して戻り値を検査する関数と、形式ごとの能力の値の形式の単位の一致を確かめる関数（`texture_format_query_check` モジュール）と、能力の鍵のうち行の無いものを問合せの口へ流して検査する関数（`capability_extension_check` モジュール）と、GPU も背後実装も使わない試験用の device と provider（`stub_device` モジュール）と、dispatch の引数の検査に当てる名前つきの入力の組と入力から契約の型の値を作る関数（`dispatch_inputs` モジュール）と、返した経路と読んだ値を突き合わせる値の型と 1 回の呼び出しの照合の関数と、照合の結果を呼び出しの列として数える型 `EvidenceTally`（`run_result()` で試験の枠の結果にする）（`route_evidence` モジュール）が公開される。
//! GPU も背後実装も使わない模擬の集合通信の参加者（`stub_collective` モジュール）も `test-support` の裏にある。
//! これら `test-support` の裏のモジュールは製品の経路からは使わない。
//!
//! feature `fault-injection` を有効にしたときだけ、テスト専用の故障の差し込み口（`fault` モジュール）が公開される。
//!
//! feature `graphics` を有効にしたときだけ、描画の公開の型と操作の trait（`graphics` モジュール）が公開される。描画先の大きさとバイト数、描画先からバッファへの写しの書き込み先の検査に関わる純粋関数も同じモジュールにある。描画先を破棄する操作も trait にある。表示先の設定の大きさを照らす純粋関数も同じモジュールにある。表示先から取得した結果の値の型も同じモジュールにある。描画パスの状態の値の型と、範囲つきの描画の範囲の型と検査の純粋関数も同じモジュールにある。描画パスの状態を設定する操作も trait にある。mesh shader の描画の操作も trait にある。デバッグ用のマーカーとグループの操作も trait にあり、名前の検査の純粋関数も同じモジュールにある。ラスタライズの状態の値の型と、状態の組の検査・能力の要求を作る純粋関数も同じモジュールにある。multiview の view のマスクの値の型も同じモジュールにある。マルチサンプルの状態の値の型と、値の規則とサンプル数の一致を照らす純粋関数も同じモジュールにある。頂点形式の値の型と、形式ごとのバイト長・頂点シェーダーが受ける成分の型と数を返す関数も同じモジュールにある。頂点バッファの配置の値の型と、配置の並びを照らす純粋関数も同じモジュールにある。ブレンドの状態の値の型と、色の出力の並びを能力の問合せに照らす純粋関数も同じモジュールにある。描画パスの記述子の値の型も同じモジュールにある。描画と mesh のパイプラインの記述子の値の型と、入口の選び方・色の出力の並び・描画パスとの形式の一致・出力の有無を照らす純粋関数も同じモジュールにある。表示装置の HDR 情報の型と提示の時刻の型も同じモジュールにある。表示先の能力と設定の型と、既定の設定を作る関数・用途と view の形式を照らす関数・遅延の回数の関数も同じモジュールにある。
//!
//! 描画パスの問合せの添字と組の種類を照らす純粋関数と、記録先が使った問合せの数えの口と、遮蔽の問合せの結果の offset を数える純粋関数も `graphics` モジュールにある。
//!
//! feature `wgsl` を有効にしたときだけ、WGSL のソース上の範囲の型と、offset から行・列を求める部品・診断の位置を作る部品（`wgsl` モジュール）が公開される。
//!
//! feature `shader-validation` を有効にしたときだけ、パイプラインごとの検証の指定の型（`execution::PipelineShaderValidation`）と、それを受ける `execution::ComputeOps` の 2 つの作成の口が公開される。
//!
//! feature `hot-reload` を有効にしたときだけ、作成済みのパイプラインの中身を差し替える `execution::ComputeOps` の 2 つの操作・解放を待つ成果物の数の取得と、差し替えの能力の鍵（`pipeline_replace_key` モジュール）、古い成果物の解放を遅らせる台帳（`execution::PipelineArtifactLedger`）が公開される。
//!
//! feature `api-validation` を有効にしたときだけ、device を包む検証の層の型（`validation_layer` モジュール）が公開される。
#![forbid(unsafe_code)]

pub mod adapter;
pub mod allocator_report;
pub mod artifact_cache;
pub mod backend_set;
pub mod binding;
pub mod capability;
pub mod capability_requirement;
pub mod capability_table;
pub mod collective;
pub mod compile_diagnostic;
pub mod complex;
pub mod decision;
pub mod device;
pub mod device_descriptor;
pub mod device_fingerprint;
pub mod device_lost;
pub mod downlevel_key;
pub mod error;
pub mod execution;
pub mod feature_key;
pub mod hash;
pub mod instance;
pub mod instance_flags;
#[cfg(feature = "ext-interop")]
pub mod interop;
pub mod limit_key;
pub mod limit_value;
pub mod memory;
#[cfg(feature = "native-blocking-wait")]
pub mod native_kernel;
pub mod pipeline_cache;
pub mod pipeline_compile_info;
pub mod query_set;
pub mod ray_tracing;
pub mod render_target;
pub mod sampler;
pub mod spirv;
pub mod storage_format;
pub mod strict_gate;
pub mod texture;
pub mod texture_format;
pub mod texture_format_features;
pub mod texture_format_key;
pub mod thread_dispatch_key;
pub mod validation;
pub mod value_key;

#[cfg(feature = "test-support")]
pub mod capability_rule;

#[cfg(feature = "test-support")]
pub mod capability_table_check;

#[cfg(feature = "test-support")]
pub mod texture_format_query_check;

#[cfg(feature = "test-support")]
pub mod capability_extension_check;

#[cfg(feature = "test-support")]
pub mod parity;

#[cfg(feature = "test-support")]
pub mod test_frame;

#[cfg(feature = "test-support")]
pub mod rerun;

#[cfg(feature = "test-support")]
pub mod stub_device;

#[cfg(feature = "test-support")]
pub mod stub_collective;

#[cfg(feature = "test-support")]
pub mod dispatch_inputs;

#[cfg(feature = "test-support")]
pub mod route_evidence;

#[cfg(feature = "test-support")]
pub mod ptx_search;

#[cfg(feature = "test-support")]
pub mod air_search;

#[cfg(feature = "fault-injection")]
pub mod fault;

/// 成果物の検査の口の trait（`ArtifactHooks`）。
#[cfg(feature = "artifact-inspection")]
pub mod artifact;

#[cfg(feature = "graphics")]
pub mod graphics;

#[cfg(feature = "wgsl")]
pub mod wgsl;

#[cfg(feature = "api-validation")]
pub mod validation_layer;

pub mod error_scope;

pub mod diagnostic_message;

pub mod out_of_bounds_access;

pub mod compute_extension;
pub mod entry_gate;
pub mod entry_group;
pub mod launch_attributes;
pub mod launch_failure_mark;
pub mod matrix;
pub mod shader_runtime_checks;
pub mod shape_check;
pub mod system_kernel_library;

#[doc(hidden)]
pub mod scoped_device;

#[doc(hidden)]
pub mod device_trace;

pub mod queue_assignment;

pub mod capability_entries;
pub mod capability_extension_key;
pub mod capture;
pub mod cuda_tile;
pub mod debug_capability_key;
pub mod external_sync_key;
pub mod pipeline_input_kind;
#[cfg(feature = "hot-reload")]
pub mod pipeline_replace_key;
pub mod surface_extension_key;
pub mod texture_extension_key;

pub mod pipeline_build;
