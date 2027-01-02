# リポジトリ構造の詳細: docs/ の一覧（能力問合せ・検査・exec・wasm32）

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/texture-extension-capability.md  # テクスチャまわりの拡張の能力の鍵（TASK-1950）の所在と、本リポの現状の事実
├── docs/capability-native-ports.md  # ネイティブの物を受け渡す 5 つの行の能力の問合せ（TASK-198）の所在と動き・鍵と値と共通の検査と試験用の device の返し（1/7）
├── docs/metal-native-handles.md  # Metal の背後実装の feature native-handles とネイティブの物を受け渡す 5 つの行の問合せの値（TASK-198）の所在と動き・feature と Metal の返し（2/7）・device のネイティブの物の取り出し（3/7）・ネイティブのテクスチャの取り込み（4/7）・ネイティブのバッファの取り込み（5/7）・device の要る試験（6/7）・完了の条件の確かめ（7/7）
├── docs/capability-webgpu-ports.md  # WebGPU の口に当たる能力の問合せの行の所在と現状の事実（TASK-155）・Metal の背後実装の返し（1/5）・Vulkan の背後実装の返し（2/5）・CUDA の背後実装の返し（3/5）・完了の条件の確かめ（5/5）
├── docs/capability-query-list.md  # 能力の一覧の問合せと Metal の背後実装の一覧・形式単位・表示先の鍵・上限（TASK-179）の所在と、本リポの現状の事実・鍵の一覧の識別と一覧の問合せ（1/4）・Metal の表示先の鍵の行（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base ebafd36d）・今の値の補い（base ac9dec9b）・今の値の補い（base f43f41b6）・今の値の補い（base c11c5493）
├── docs/capability-requirements.md  # 能力の要求の宣言・パイプラインが持つ要求・要求を照らす共通の関数の所在と、本リポの現状の事実・要求の型と共通の関数（1/4）・パイプラインが持つ要求と compute の口（2/4）・描画のパイプラインの要求と描画の口（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base afd723c）・今の値の補い（base 8da468ea）（TASK-2961）
├── docs/wgsl-extensions.md  # WGSL の enable の名前と機能の鍵の表・requires の名前の集合の所在（TASK-1623）
├── docs/artifact-cache-check.md  # 成果物キャッシュの照合の所在と、本リポの現状の事実・現状の形（2/8〜4/8）・試験（5/8・6/8）・確かめ（7/8）・完了の条件の確かめ（8/8）・今の値の補い（base 3e32680）・利用者が与える保存・読み込みの口・完了の条件の確かめ（TASK-1701 の 3/3）（TASK-483）
├── docs/pipeline-cache-key.md  # 成果物のキャッシュキーの口（TASK-501）の所在と、本リポの現状の事実・キャッシュキーの口の既定（1/4）・Metal のキャッシュキー（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/pipeline-input-kinds.md  # パイプライン生成の入力の種類の型・受け付ける種類の集合・背後実装ごとの表・関門・device の問合せの所在と、表の値・関門の返し・確かめ方・完了の条件の確かめ（4/4）（TASK-1706）
├── docs/pipeline-build-job.md  # パイプラインの作成の仕事・取り消しの口・結果の型の所在と、`run` の順・確かめ方・完了の条件の確かめ（TASK-1708）
├── docs/dispatch-operand-check.md  # 引数の宣言の C4〜C8 を判定する純粋関数の所在・現状の振る舞い・対応するテスト・確かめ方・完了の条件の確かめ（4/4）（TASK-421・TASK-423）・現状と前提の確認（1/4）・C4 の容量不明・offset の試験（2/4）・alignment 0 の C5 の試験（3/4）・完了の条件の確かめ（4/4）（TASK-425）
├── docs/dispatch-operand-check-c7.md  # 引数の宣言の C7 の記録と契約のエラー型への置き換え。C7 の実装（1/2）・統合テストと完了の条件の確かめ（2/2）（TASK-2952）・定数の C7 の試験（1/2）・完了の条件の確かめ（2/2）（TASK-424）・契約のエラー型への置き換え（1/2）・完了の条件の確かめ（2/2）（TASK-2951）・C7 の定数の文言と alignment の値の試験（TASK-476）
├── docs/declared-operand-check.md  # 引数の宣言の C1・C3 を判定する純粋関数の所在・現状の振る舞い（1/4）・C1 の件数の試験（2/4）・C3 の次元数の試験（3/4）・完了の条件の確かめ（4/4）（TASK-420）
├── docs/operand-check-composition.md  # 引数の宣言の C1・C3 と C4〜C8 を続けて判定する純粋関数の所在・所在と現状の振る舞い（1/6）・直接の呼び出しの試験（2/6）・検査が通る 6 通りの入力の試験（3/6）・同じ slot の宣言が複数あるときの C4（4/6）・複数の違反の順と重複した宣言の試験（5/6）・完了の条件の確かめ（6/6）（TASK-426）・C8 の中の順と、束縛と定数の C7 が同時の入力の試験（TASK-478）
├── docs/compute-operand-check-record.md  # 引数の宣言の C1〜C8 の外の crate からの試験と入力の対応の所在・入力と試験の対応（4/6）・完了の条件の確かめ（6/6）（TASK-771）
├── docs/operand-more-side-check.md  # 引数の宣言の C1・C3・C6 の多い側の入力と試験の対応の所在・入力と試験の対応（1/2）・完了の条件の確かめ（2/2）（TASK-475）
├── docs/dispatch-check-inputs.md  # dispatch の検査の入力の組と入力から契約の型の値を作る関数の所在・入力の組と当たる検査（1/2）・完了の条件の確かめ（2/2）（TASK-2944）
├── docs/dispatch-checked-default.md  # 投入の前の検査の既定の本体と上限を返す必須のメソッド `CommandQueue::max_buffer_bytes` の所在・上限を返す必須のメソッド（1/6）・既定の本体（2/6）・容量と上限の拒否の試験（3/6）・検査の順と受け渡しの試験（4/6）・試験用の device の queue の試験（5/6）・完了の条件の確かめ（6/6）（TASK-569）・今の値の補い（base f433877）
├── docs/error-scope-device.md  # `Device` から範囲と口の部品へ届く読み出し `errors` の所在と、device を包む型と、本リポの現状の事実と、完了の条件の確かめ（TASK-140）
├── docs/queue-assignment.md  # 列の割り当て方針と本数の上限の型・鍵を選ぶ関数・下位の数と余りを求める関数の所在と、試験の入力と期待・確かめ方・完了の条件の確かめ（2/2）（TASK-1880）
├── docs/parity-tool.md       # 結果の一致を確かめる共通の道具の所在・振る舞い・対応するテスト・閾値と範囲の扱い・確かめ方・今の値の補い（base e416527）（TASK-24）
├── docs/pixel-parity-tool.md # 画素の一致を確かめる共通の道具の所在・振る舞い・対応するテスト・確かめ方（TASK-26）
├── docs/parity-non-finite.md # 有限でない値の規則の所在・振る舞い・対応するテスト・確かめ方（TASK-25）
├── docs/parity-signed-zero-topk.md # ±0 の扱いと Top-k の規則の所在と、本リポの現状の事実・(1) の確かめ（2/6）・(2) の確かめ（3/6）・追加の入力の確かめ（4/6）・完了の条件の確かめ（6/6）・本リポでの反映の方針・今の値の補い（base 42731d8）・今の値の補い（base e416527）（TASK-976）
├── docs/cpu-ops-topk-order.md  # 部分 Top-k の並びの規則を出力に直に当てる試験の所在・並びの規則を出力に直に当てる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2450）
├── docs/cpu-ops-topk-simd-bytes.md  # 部分 Top-k の SIMD 版と scalar 版の出力の一致の試験の所在・SIMD 版と scalar 版の出力をバイトの列で比べる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2452）
├── docs/cpu-ops-topk-signed-zero.md  # 部分 Top-k の -0.0 の扱いの確かめの所在・scalar 版と SIMD 版に -0.0 の入力を当てる試験（1/4）・-0.0 を含む 5 ケースの入力とネイティブの参照（2/4）・照合の 20 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）・今の値の補い（base ac6d09a）（TASK-2451）
├── docs/cpu-ops-topk-sentinel.md  # 部分 Top-k の番兵の確かめの所在・番兵が現れる入力の試験（1/2）・完了の条件の確かめ（2/2）（TASK-2453）
├── docs/parity-element-rules.md # T-1 の要素ごとの規則の確かめの所在と、本リポの現状の事実・完了の条件の確かめ（6/6）・今の値の補い（base 3e32680）（TASK-975）
├── docs/parity-fallback-compare.md # 代わりの実行の結果の比べ方の所在・振る舞い・対応するテスト・本リポの現状の事実・完了の条件の確かめ（8/8）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 3e32680）（TASK-928）
├── docs/gemm-test-inputs.md  # GEMM の試験の入力と参照・母数の表・累積の順の対照・門の run の枠・完了の条件の確かめ（6/6）の所在・振る舞い・対応するテスト・本リポの現状の事実・今の値の補い（base 3e32680）（TASK-1005）
├── docs/parity-case-inputs.md  # 結果の一致の試験の共通の入力の所在・17 ケースの入力と参照の出力・追加の入力の振る舞い・対応するテスト・本リポの現状の事実・別 crate からの確かめ・完了の条件の確かめ（4/4）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 3e32680）・今の値の補い（base dd1a116）（TASK-977）
├── docs/parity-fallback-inputs.md  # 代わりの実行の試験の入力と CPU の参照の所在・`f16-fma`・`subgroup-sum`・`atomic-add` の入力と CPU の参照の振る舞い・出力の形の規則の試験・対応するテスト・本リポの現状の事実・完了の条件の確かめ（6/6）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 3e32680）（TASK-929）
├── docs/exec-skeleton-types.md  # 下-2 の公開の型の所在と、本リポの現状の事実・opt-in の印と経路・操作・理由の型（1/7）・経路の報告と結果の値の型（2/7）・列の渡し方の型（3/7）・下-2 の値と 7 つの入口（4/7）・opt-in の既定と呼び出しごとの上書きの試験（5/7）・理由の値の区別と f32 の非正規化数の項の試験（6/7）・完了の条件の確かめ（7/7）・今の値の補い（base c79863d）・今の値の補い（base 2f36d3d）・今の値の補い（base 48025c6）・今の値の補い（base c956c96）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-919）・device の形の 4 つの入口の補い（TASK-260）
├── docs/exec-route-choice.md  # 下-2 の経路の選び方の所在と、本リポの現状の事実・判定を受ける経路の選び方（1/5）・経路の報告を返す `query_route`（2/5）・能力の値・印・判定の全組み合わせの試験（3/5）・模擬の能力の値での `query_route` と入口の一致の試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 48025c6）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-920）・device の形の 4 つの入口の補い（TASK-260）
├── docs/exec-route-query-lost.md  # 下-2 の経路の問い合わせと、ロストした device の扱いの所在（TASK-920）
├── docs/exec-fault-injection.md  # 下-2 の試験用の口の所在と、本リポの現状の事実・試験用の feature と `Native` を外す口（2/6）・f32 の非正規化数の判定を差し込む口（3/6）・3 つの口を公開のパスから使う試験と使い方（4/6）・build-profiles と wasm-verify の feature の組（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-921）
├── docs/exec-length-check.md  # 下-2 の入口の長さの検査の所在と、本リポの現状の事実・入口の最初の長さの検査（1/4）・長さ 0 と出力の数 0 の入口経由の試験（2/4）・上限を差し替えた device とバイト数のあふれの入口経由の試験（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）（TASK-924）
├── docs/exec-denormal-judgment.md  # 下-2 の f32 の非正規化数の判定の所在と、本リポの現状の事実・判定と操作・経路ごとの保持（1/6）・報告の資料の記述の項（2/6）・拒否した呼び出しと経路の無い呼び出しで試しの実行を流さない試験（3/6）・試しの実行の失敗をそのまま返す試験（4/6）・組み合わせの表の呼び出しの回数と判定できない経路を外す試験（5/6）・完了の条件の確かめ（6/6）・段の表（今の値の補いは `docs/exec-denormal-judgment-current.md`）（TASK-925）
├── docs/exec-denormal-judgment-current.md  # 下-2 の f32 の非正規化数の判定の今の値の補い（base dbbb5c0・515bb19・8e4b99b・1f51b26）（TASK-925）
├── docs/native-probe.md      # f32 の小さな確かめを device で流す口（core の run_f32_probe）の所在・動き・試験・確かめ方・`Exec::probe` の配線（2/4）・Metal の device の要る試験（3/4）・完了の条件の確かめ（4/4）（TASK-1347）・CUDA の device の要る試験（TASK-1349）・CUDA の完了の条件の確かめ（TASK-1349）
├── docs/exec-cpu-route.md  # 下-2 の CPU の経路の所在と、本リポの現状の事実・host の列の長さと要素数の照合（1/4）・CPU の経路の f16 の積和（2/4）・入力の組と CPU の参照との比べの試験（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base dbbb5c0）（TASK-930）・subgroup の総和の host の列の長さと出力の数の照合（1/6）・CPU の経路の subgroup の総和（2/6）・CPU の経路の f32 の総和の非正規化数の判定（3/6）・入力の組と CPU の参照との比べの試験（4/6）・出力の sha256 の行（5/6）・完了の条件の確かめ（6/6）・段の表・今の値の補い（base 515bb19）（TASK-931）・atomic の加算の host の列の長さと出力の数の照合（1/4）・CPU の経路の atomic の加算と非正規化数の判定（2/4）・入力の組と CPU の参照との比べと出力の sha256 の行（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 8e4b99b）（TASK-932）・device の形の 4 つの入口の補い（TASK-260）
├── docs/exec-device-cpu-route.md  # 下-2 の device の buffer の CPU の経路の所在・device の buffer の `f16_fma`（3/4）・device の buffer の `subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`（4/4）・完了の条件の確かめ（4/4）・段の表（TASK-260）
├── docs/exec-no-route-ops.md  # 下-2 の計算の経路を持たない 2 つの入口・理由の値・報告の欄・試験の所在・公開の引数の型の走査・完了の条件の確かめ（TASK-927）
├── docs/exec-three-entries.md  # 下-2 の共有・レイトレーシング・統合メモリの 3 つの入口・報告の欄・定数 `SEMANTICS_NOT_PRESERVABLE`・期待を変えた試験・完了の条件の確かめ（TASK-926）
├── docs/upper-exec-ops.md  # 上の層の下-2 の窓口の型の所在・作る関数・試験・確かめ方・完了の条件の確かめ（TASK-2398）
├── docs/buffer-range-check.md  # バッファの引数検査の純粋関数の所在・現状の振る舞い・対応するテスト・確かめ方・境界の入力の試験・拒否のときの内容の不変の試験・完了の条件の確かめ（4/4）・今の値の補い（base 3e32680）（TASK-309 の 1/4〜4/4）
├── docs/buffer-usage-check.md  # 用途の 12 値の対応表と用途と操作の対応の検査の所在・現状の振る舞い・対応するテスト・確かめ方・読み戻しの元・upload の宛先・描画先からの写しの先の役割・今の値の補い（base 2847d3c）（TASK-1796）
├── docs/buffer-size-usage-query.md  # バッファの大きさ・用途の問合せの所在と、本リポの現状の事実・今の値の補い（base 3e32680）（TASK-310）
├── docs/buffer-slice.md      # バッファの部分範囲の型の所在・部分範囲の型と作る口（1/5）・確かめ方・入れ子の絞りと解放の後の型検査（2/5）・境界の入力の試験（3/5）・入れ子と全体の範囲の試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 801a89d）・範囲と全体を束縛の値へ写す口（6/6）（TASK-311）
├── docs/mapped-range.md      # 書き込み用のビューの型の所在・書き込み用のビューの型と長さ・空の判定（1/4）・確かめ方・範囲の絞り（2/4）・境界の入力と絞りの試験（3/4）・完了の条件の確かめ（4/4）（TASK-312）
├── docs/unsafe-policy.md     # unsafe の局所化・不変条件の書式・個数テストの枠の形・個数が変わるときの扱い（TASK-9）
├── docs/unsafe-policy-current-values.md  # unsafe の局所化の文書の、base ごとの今の値の補い（TASK-9）
├── docs/inventory-trace-check.md  # 一覧と項目の対応を確かめる検査の所在・検査のスクリプト・対応するテスト・確かめ方・追随分の取り込みの手順（TASK-16・TASK-17）
├── docs/implementation-scope.md  # 実装に含める範囲の決定の記録の所在と本リポの現状の事実（TASK-43）
├── docs/vulkan-operand-extraction.md  # Vulkan の成果物からオペランドの宣言を取り出す道具の所在と、本リポの現状の事実・置き場と有効になる条件・公開面・取り出す内容と対象・対象外の形と拒否する入力・振る舞いとテストの対応・確かめ方（TASK-98）・binding ごとの不明を返す関数・入口の名前で絞る関数（TASK-513）
├── docs/feature-gate-compile-check.md  # feature ゲートのコンパイル失敗の試験の所在と、本リポの現状の事実・段・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・本リポでの反映の方針・依存の承認の件数の現状・アイテムへの差し替え（5/7・6/7）・完了の条件の確かめ（7/7）・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680）・今の値の補い（base 2847d3c）（TASK-233）
├── docs/contract-feature-check.md  # default feature とテスト・診断専用 feature の検査の所在と、本リポの現状の事実・現状と前提の確認（1/3）・実装（2/3）・CI への組み込み（3/3）・今の値の補い（base 25d8dc2）・今の値の補い（base eda0509）・今の値の補い（base 3cd4a0c）・今の値の補い（base 2847d3c）（TASK-226）
├── docs/profile-switch-check.md  # プロファイルの切替の検査の所在と、本リポの現状の事実・プロファイルの feature と crate の構成の試験（1/4）・プロファイルごとの試験の本数の検査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 25d8dc2）・今の値の補い（base 0f8b01c）（TASK-227）
├── docs/ext-interop-build-check.md  # ext-interop と片方の背後実装の組のビルドの確かめの所在と、本リポの現状の事実・現状と前提の確認（1/4）・実装（2/4）・テスト（3/4）・完了の条件の確かめと 3 構成の結果の記録（4/4）・依存の承認の件数の現状・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680）（TASK-231）
├── docs/all-features-link-check.md  # 全 feature の型検査と動的ロードの宣言の確かめの所在・手順と宣言の固定（1/2）・完了の条件の確かめ（2/2）（TASK-230）
├── docs/dx12-compute-check.md  # DX12 の compute に関する点検の記録の所在と、本リポの現状の事実・本リポでの反映の方針（TASK-236）
├── docs/dx12-compute-dep-check.md  # DX12 の compute の 2 組の依存グラフの検査と、完了の条件の確かめ（6/6）（TASK-234）
├── docs/ci-job-split.md      # CI の分け方の決定の記録の所在と、本リポの CI の現状の事実・今の値の補い（base d082bc1）・今の値の補い（base 55fd9c1）・今の値の補い（base 5fa953d）（TASK-18）・今の値の補い（base 3c5c6d1）・今の値の補い（base 7cb3d6e）
├── docs/ci-device-free-jobs.md  # 機材の要らないジョブの枠の所在と、本リポの現状の事実・枠の対象・分類（どのジョブに足すか）・実行場所・失敗したときの扱い・`ci-frame-check`・規則とテストの対応・検査を足すときの手順・確かめ方（TASK-112）
├── docs/ci-device-free-jobs-make-targets.md  # `ci.yml` が呼ぶ検査と make ターゲットの対応
├── docs/ci-device-free-jobs-notes.md  # 枠の頁と対応の頁の今の値の補いと、`verify-macos` に足した検査
├── docs/wasm32-backend-check.md  # 背後実装の feature を付けた wasm32 の検査の所在・行の表・回帰テストとの対応・本リポの現状での実行結果・確かめ方（TASK-238 の 1/2）・依存グラフの記録と完了の条件の確かめ（2/2）・今の値の補い（base 3e32680）
├── docs/wasm32-compile-probe-check.md  # wasm32 のコンパイル試験の検査の所在と、本リポの現状の事実・wasm32 のコンパイル試験の検査と回帰テスト（1/4）・wasm-verify からの呼び出し（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）（TASK-239）・試験の行と回帰テスト（1/2）・完了の条件の確かめ（2/2）（TASK-553）・検査の関数とハッシュの関数の行（TASK-479）・完了の条件の確かめ（TASK-479）
├── docs/wasm32-node-foundation.md  # wasm32 のビルドと Node での照合の土台の所在と、本リポの現状の事実・別 workspace `wasm/` の所在と検査の入口・Node での照合の土台・arm64 のジョブ・完了の条件の確かめ（6/6）・本リポでの反映の方針（TASK-22）
├── docs/wasm32-node-foundation-size.md  # wasm32 の glue 込みの量の測定（`scripts/wasm-size.sh`）と、その記録・完了の条件の確かめ・export の確かめ・測り直し（TASK-247）
├── docs/wasm32-node-foundation-supplements.md  # wasm32 のビルドと Node での照合の土台の、記録した節の後の今の値の補い（TASK-22）
├── docs/wasm32-web-load-check.md  # web の出力を Node で読み込む検査の所在と、本リポの現状の事実・読み込みの枠と判定（1/4）・ビルドの経路（2/4）・make ターゲットと CI（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 801a89d）（TASK-248）・計算の 10 項目の呼び出しと戻りの判定（5/7）・`wasm-macos` ジョブでの本体の実行（6/7）・完了の条件の確かめ（7/7）・段（5/7〜7/7）
├── docs/wasm32-bundler-load-check.md  # bundler の出力を実際の bundler で読み込む検査の所在と、本リポの現状の事実・記録の所在・道具の導入（TASK-249）・`bundler` の出力の読み込みの検査（2/4）・`wasm-arm64` ジョブでの本体の実行（3/4）・完了の条件の確かめ（4/4）・段（1/4〜4/4）
├── docs/wasm32-glue-exports.md  # wasm32 の glue の export の所在と、本リポの現状の事実・行列積と ISA のビット（1/4）・要素ごとの演算（2/4）・部分 Top-k（3/4）・完了の条件の確かめ（4/4）（TASK-2957）
├── docs/wasm32-native-parity.md  # wasm32 とネイティブの出力の比べの所在と、本リポの現状の事実・入力とネイティブの参照を書き出す道具（1/5）・生成の入力の行と 2 つのビルド（2/5）・GEMM の 9 行（3/5）・出力の保存と数え直し（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 5ea11ff）（TASK-994）・Node での照合の部分 Top-k の種類（1/4）・部分 Top-k の入力とネイティブの参照（2/4）・部分 Top-k の 10 行（3/4）・完了の条件の確かめ（4/4）（TASK-996）・Node での照合の要素ごと演算の種類（1/4）・要素ごと演算の入力とネイティブの参照（2/4）・要素ごと演算の 8 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 42731d8）・要素ごと演算のネイティブの NEON の比べ（5/5）（TASK-997）・Node での照合の閾値の比べ（1/4）・閾値の比べと共通の道具の突き合わせ（2/4）・simd128 のビルドの `gemm_simd` の 3 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base e416527）・ネイティブの NEON の参照と `gemm_simd` の 3 行（5/5）（TASK-995）・Node での照合の特殊値の入力の種類（1/6）・GEMM の 14 ケースの入力と 2 つの参照（2/6）・要素ごと演算と部分 Top-k のケース（3/6）・特殊値の入力の比べと共通の道具の突き合わせ（4/6）・特殊値の入力の 68 行（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 0f8b01c）・今の値の補い（base fbbd70d）・今の値の補い（base 2f35b9e）（TASK-999）・連鎖の比べ（TASK-1000）
├── docs/wasm32-stub-flow.md  # stub device の代表フローの確かめの所在と、本リポの現状の事実・native の単体試験（1/3）・wasm32 の Node での照合（2/3）・完了の条件の確かめ（3/3）（TASK-642）
├── docs/wasm32-operand-check.md  # 引数の宣言の検査の判定を wasm32 の glue から返す export の所在と、本リポの現状の事実・所在・符号化・判定の ID・export の振る舞い・試験・入力の表（2/4）・Node での比べ（3/4）・完了の条件の確かめ（4/4）・入力の表の残りの行（TASK-427）
├── docs/wasm32-build.md      # wasm32 向けの cdylib（`crates/wasm-abi`）の所在と scalar 版・simd128 版のビルド・2 版の判別と型・cfg の確かめ・現状の事実・CI への組み込み（TASK-237 の 1/4〜4/4）・simd128 の cfg の検査の CI での実行・完了の条件の確かめ（2/2）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）（TASK-2954）・依存の crate の rustdoc JSON での型の照合（1/3）・CI の deny ジョブでの本体の実行（2/3）・完了の条件の確かめ（3/3）（TASK-237）・今の値の補い（base 80164f4）
├── docs/cpu-ops.md           # 契約の crate の CPU の演算（`cpu_ops`）の所在と、型と scalar 版（1/5）・wasm32 の simd128 版（2/5）・CPU 参照と比べる試験（3/5）・版の選択の試験（4/5）・完了の条件の確かめ（5/5）・simd128 でないビルドの版（7/9）・simd128 の構成の試験の型検査と lint（8/9）・完了の条件の確かめ（9/9）・aarch64 の NEON 版（11/12）・完了の条件の確かめ（12/12）（TASK-1351）・部分 Top-k の 2 メソッドと番兵（1/3）・部分 Top-k を CPU 参照と比べる試験（2/3）・部分 Top-k の完了の条件の確かめ（3/3）・今の値の補い（base 25d8dc2）・今の値の補い（base 42731d8）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）・今の値の補い（base dd1a116）（TASK-1352）
```
