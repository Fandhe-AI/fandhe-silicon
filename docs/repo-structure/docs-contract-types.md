# リポジトリ構造の詳細: docs/ の一覧（契約・型・上の層・比較基準・確かめ（device・メモリ・問合せ））

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/contract/            # 契約の明文のまとめと、形を決める作業の手順書（書式・更新の順は README）
├── docs/workspace-boundary.md  # 製品 workspace の境界の案内（決定の記録の正は private spec）・今の値の補い（base 5ea11ff）
├── docs/wgpu-baseline-record.md  # 比較基準の wgpu の版の記録の書式（理由・経緯は private spec）
├── docs/baseline-wgpu.md     # 比較基準の wgpu の置き場の所在・製品 workspace を守る仕組み・別 workspace の配置・版の記録・確かめ方・CI での検査（1/4）・腕の crate（2/4）・今の値の補い（base d082bc1）・今の値の補い（base 5fa953d）・描画の参照の腕（TASK-7・TASK-1010・TASK-164）
├── docs/baseline-gemm-arm.md  # 比較基準の別 workspace の cooperative matrix の GEMM の腕の crate の所在・本リポの現状の事実・WGSL と詰め物（2/4）・device の経路と門の run の bin（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base d082bc1）（TASK-1010）
├── docs/baseline-source-gemm-arm.md  # 比較基準の別 workspace の、実行時に照らす WGSL と Metal で直接流す GEMM の経路の所在・本リポの現状の事実・実行時に照らす WGSL の読み込みと起動の形（5/11）・2 つの device の経路（6/11）・門の run の device の試験（7/11）・pipeline の作成の間の記録の受け取り（8/11）・受け取ったテキストの言語版と束縛の番号の読み取り（9/11）・受け取ったテキストを Metal で直接流す経路（10/11）・門の run の device の試験（11/11）・完了の条件の確かめ（11/11）（TASK-1010）
├── docs/baseline-mps-arm.md  # 比較基準の MPS の腕の所在と、本リポの現状の事実・セルの計画と入力の詰め替え（1/3）・MPS の呼び出しと device の要る試験（2/3）・完了の条件の確かめ（3/3）（TASK-1011）
├── docs/baseline-passthrough-pipeline.md  # 比較基準の別 workspace の、passthrough と hal で pipeline を作る腕の所在と、本リポの現状の事実・passthrough と hal の pipeline の作成の橋（2/4）・pipeline の作成の device の要る試験（3/4）・完了の条件の確かめ（4/4）（TASK-1012）
├── docs/upper-layer-check.md  # 上の層の検査の所在・出力の読み方・振る舞いと対応するテスト・確かめ方（TASK-15）
├── docs/upper-compute-path.md  # 上の層の device・queue・記録先・投入の印の型の所在・型ごとの動き・feature・確かめ方（TASK-2386）・device・queue・記録先・投入の印の型（1/5）・compute のパスの開始と終了（2/5）・バッファの包み（3/5）・試験用の device での試験（4/5）・完了の条件の確かめ（5/5）・パイプライン・束縛の組・dispatch（6/7）・完了の条件の確かめ（7/7）・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）
├── docs/upper-source-check.md  # 上の層のソースの走査の所在と、本リポの現状の事実・環境変数・ファイルの読み取りとグローバルな状態の走査（1/4）・関数ごとの契約の呼び出しと失敗の構築の走査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・`dispatch_workgroups` の行・同じ名前の定義が複数ある関数の行（5/5）・段の表・今の値の補い（base f4b9d8f）（TASK-2387）
├── docs/upper-layer-crate-check.md  # 上の層の crate の実物に当てた検査の記録の所在と、本リポの現状・unsafe と直接依存の記録（1/3）・単独のビルドと feature の木の記録（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 6a62700）・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・今の値の補い（base f4b9d8f）・今の値の補い（base 1b5ab17）・今の値の補い（base 55fd9c1）・今の値の補い（TASK-2386 の 7/7）（TASK-262）
├── docs/cross-layer-types.md  # 層をまたぐ型の受け渡しの試験の所在・層をまたぐ受け渡しの試験（1/2）・完了の条件の確かめ（2/2）・段の表・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・下-2 の計算の補い（TASK-260）
├── docs/upper-exec-same-device.md  # 上の層と下-2 を 1 つの device で通す試験の所在・上の層と下-2 を 1 つの device で通す試験（1/3）・上の層の検査を新しい試験を含む構成に当てた記録（2/3）・完了の条件の確かめ（3/3）・段の表・今の値の補い（base c956c96）・今の値の補い（base f4b9d8f）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1b5ab17）・今の値の補い（base 55fd9c1）・今の値の補い（TASK-2386 の 7/7）（TASK-261）・CPU の経路の試験の補い（TASK-260）
├── docs/upper-dispatch-check.md  # 上の層と下-1 の直接を比べる試験の所在・比べ方・device に触らない試験・device の要る試験・確かめ方・完了の条件の確かめ（4/4）（TASK-2403）・CUDA の `CudaC` のカーネルの組み立て（1/5）・CUDA の device の要る試験（2/5）・完了の条件の確かめ（5/5）（TASK-2425）・段の表
├── docs/upper-completion-errors.md  # 上の層の完了の受け渡しの口の所在・動き・確かめ方（TASK-2397）
├── docs/upper-instance.md  # 上の層の instance の窓口と操作の口の所在・関数ごとの動き・feature・試験・確かめ方・完了の条件の確かめ（TASK-2389）
├── docs/upper-capability.md  # 上の層の能力・上限・情報の問合せの所在・関数ごとの動き・試験・名前での分岐の走査・確かめ方（TASK-2390）
├── docs/upper-buffer.md  # 上の層のバッファの操作の所在・関数ごとの動き・feature・試験・確かめ方・完了の条件の確かめ（TASK-2391）
├── docs/upper-recording-ports.md  # 上の層の追加の記録の口の名前と試験の名前（TASK-2394）
├── docs/baseline-positive-control.md  # 比較基準への陽性対照の所在・出力の読み方・振る舞いと対応するテスト・確かめ方（TASK-12）
├── docs/sha256-hash.md       # SHA-256 の関数の所在・振る舞い・対応するテスト・確かめ方（TASK-471）
├── docs/decision-table.md    # 決定表の純関数と型の所在・公開名・対応するテスト・確かめ方（TASK-141・TASK-143）
├── docs/decision-policy-mocks.md  # 決定表の出力を受ける 2 つの利用コードの模擬（TASK-219）の所在と、本リポの現状の事実・利用コードの模擬と device に触らない試験（1/3）・Metal の request の失敗と能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・完了の条件の確かめ（3/3）
├── docs/artifact-input-types.md  # 成果物の受け付けに使う公開の型の所在・現状の型・対応するテスト・確かめ方・完了の条件の確かめ（6/6）（TASK-470）
├── docs/shader-runtime-checks.md  # 実行時の検査の指定と選択つきの WGSL の入力の所在と、本リポの現状の事実・型と作成の答え（1/2）・完了の条件の確かめ（2/2）（TASK-1684）
├── docs/pipeline-cache-name.md  # device の識別の値の型とキャッシュの保存先の名前を作る関数の所在・動き・対応する試験・確かめ方（TASK-1683）
├── docs/spirv-words.md       # SPIR-V のバイト列から語の列を作る操作の所在と、本リポの現状の事実・現状の形（2/5）・現状の形（3/5）・試験（4/5）・完了の条件の確かめ（5/5）（TASK-1682）
├── docs/cuda-tile-entries.md  # CUDA Tile の成果物の入口の有無の問合せの所在と、返す値・試験・確かめ方（TASK-1717）
├── docs/contract-error-types.md  # 契約のエラー・完了状態の型の所在と、本リポの現状の事実・現状の形（2/8〜7/8）・完了の条件の確かめ（8/8）・今の値の補い（base 3e32680）・今の値の補い（base 1dcd7241）・今の値の補い（base 4e35941a）（TASK-269）
├── docs/completion-cancelled.md  # 完了状態のキャンセルの値の所在・動き・試験・完了の条件の確かめ（TASK-1558）
├── docs/contract-device-types.md  # 契約の公開の型の所在と、本リポの現状の事実・現状の形（2/6〜4/6）・確かめ（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 25d8dc2）・背後実装をまたぐ device の識別子の源・今の値の補い（base 3e32680）・`Device::artifact_hooks`・今の値の補い（base 31705608）（TASK-136）
├── docs/adapter-types.md  # adapter の選択・情報の型（TASK-1408）
├── docs/instance-adapter.md  # instance と adapter の型と trait（TASK-2967）
├── docs/instance-adapter-completion.md  # instance と adapter の型と trait（TASK-2967）の完了の条件の確かめ
├── docs/contract-backend-set.md  # 背後実装の集合とビルドが持つ背後実装の問合せの所在と、本リポの現状の事実（TASK-139）・完了の条件の確かめ（8/8）
├── docs/instance-flags.md    # 背後実装の指定の対応の試験の所在と、背後実装の指定の対応の試験（1/6）・確かめ方・段の表・instance の旗の型（2/6）・STRICT を立てたときの機能 ID の絞り（3/6）・旗の型の全組の試験（4/6）・旗の有無で絞りが変わる試験（5/6）・完了の条件の確かめ（6/6）（TASK-1390）・約束を満たせる旗の集合の問合せ（TASK-1393）・CUDA の device の約束を満たせる旗の集合（TASK-1393）
├── docs/contract-device-stub-check.md  # スタブの実装の契約テストの所在と、本リポの現状の事実・形の設計（2/6）・実装（3/6）・テスト（4/6）・CI への組み込み（5/6）・確かめ（6/6）・契約テストの実装（7/8）・完了の条件の確かめ（8/8）・compute の口の契約テスト（9/9）・描画の口の契約テスト（10/10）・成果物の検査の口の契約テスト（11/11）・今の値の補い（base 6b35dd9）・今の値の補い（base 3e32680）・今の値の補い（base 371a82d）・今の値の補い（base eda0509）・今の値の補い（base 3cd4a0c）・今の値の補い（base dfe9a2c）（TASK-137）
├── docs/stub-device.md       # 試験用の device の所在と、本リポの現状の事実・現状の形（2/5）・試験（3/5）・段の表と、分けた 2 つの頁の索引（TASK-156）
├── docs/stub-device-checks.md  # 試験用の device の公開 API の検査（4/5）・完了の条件の確かめ（5/5）（TASK-156）
├── docs/stub-device-supplements.md  # 試験用の device の今の値の補い（TASK-156）
├── docs/contract-memory-types.md  # バッファ・メモリ操作の公開の型の所在と、本リポの現状の事実・現状の形（2/6）・試験（3/6）・試験（4/6）・試験（5/6）・完了の条件の確かめ（6/6）（TASK-308）・コールバックの `Send` 要求の型検査・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680）（TASK-240）
├── docs/contract-binding-types.md  # 束縛の宣言・束縛の組・配置・パイプラインの配置の公開の型と作る操作の口の所在と、本リポの現状の事実・対応するテスト・確かめ方（TASK-419・152）
├── docs/binding-array-layout.md  # 束縛の能力の鍵と、配列の配置の型・検査の所在・試験（TASK-2004）
├── docs/binding-type-check.md  # 束縛の種類の型の所在と、本リポの現状の事実・対応するテスト・確かめ方（TASK-1999）
├── docs/bind-group-buffer-check.md  # 束縛の組の項目を照らす関数の所在・試験・確かめ方（TASK-2001・152）
├── docs/binding-layout-limits-check.md  # 配置の上限と動的なオフセットを照らす関数の所在・試験・確かめ方（TASK-2002）
├── docs/binding-pipeline-layout-check.md  # 番号の重なり・immediate の大きさ・組の互換を照らす関数の所在・試験・確かめ方（TASK-2003）
├── docs/contract-compute-types.md  # compute の dispatch に渡す公開の型と簡易版 dispatch の既定の本体の所在と、本リポの現状の事実・対応するテスト・確かめ方・今の値の補い（base dd1a116）（TASK-769）・今の値の補い（base 70ab958）・今の値の補い（base 2847d3c）・今の値の補い（base c9eef53）
├── docs/checked-bindings.md  # 引数の宣言の照らしを通ったパイプライン・束縛・定数の組の型 `CheckedBindings` の所在・動き・試験・確かめ方（TASK-428）
├── docs/dispatch-prechecked-default.md  # `check_bindings`・`dispatch_prechecked` の既定の本体・包む型の転送・試験・確かめ方（TASK-569）
├── docs/compile-diagnostics.md  # コンパイルの診断の型と診断の一覧を返す操作の口の所在・型・操作の口と既定の本体・確かめ方（TASK-504）・Metal の説明文からの診断と上書き（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・CUDA の NVRTC のログの解析（TASK-541 の 1/4）・CUDA の `compile_diagnostics` の上書き（TASK-541 の 2/4）・CUDA の device の要る試験（TASK-541 の 3/4）・完了の条件の確かめ（TASK-541 の 4/4）
├── docs/pipeline-compile-info.md  # パイプラインのコンパイル結果の情報の型・鍵と、取得の操作の口の所在・既定の本体・確かめ方（TASK-1688）
├── docs/compute-encoder-lifetime-check.md  # compute の記録先の借用の寿命と定数の渡し方の試験の所在と、本リポの現状の事実・記録先の型と借用の試験（1/3）・定数を dispatch ごとに渡す形の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 2f36d3d）（TASK-772）
├── docs/device-compute.md   # device から compute の口へ届く読み出しの所在と、本リポの現状の事実・現状の形（1/3）・Metal の上書き（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 6b35dd9）・今の値の補い（base d533488）・今の値の補い（base dd1a116）（TASK-2956）・今の値の補い（base 70ab958）・今の値の補い（base 2847d3c）・今の値の補い（base 36d319c8）
├── docs/allocator-report-types.md  # `allocator_report` の型の所在（TASK-1455）
├── docs/transient-buffer.md  # 一時資源の確保 `MemoryOps::allocate_transient` の所在・振る舞い・背後実装の返し・試験（TASK-326）
├── docs/device-resource-report.md  # バッファの確保の数え上げと割り当ての報告の所在・数え方・試験（TASK-204）
├── docs/contract-submit-types.md  # 投入まわりの公開の型と `CommandQueue` の所在と、本リポの現状の事実・対応するテスト・確かめ方（TASK-588）
├── docs/contract-interop-types.md  # 相互運用の公開の型と `ExternalInterop` の所在と、本リポの現状の事実・対応するテスト・確かめ方（TASK-717）
├── docs/interop-rejection-counting.md  # 同一 GPU の拒否の後の共有の操作の計数の所在と、本リポの現状の事実・試験（1/3）・試験（2/3）・確かめ方・完了の条件の確かめ（3/3）（TASK-753）
├── docs/residency-ledger.md  # 常駐の集合の帳簿（TASK-1824）の所在と、本リポの現状の事実・操作の判定
├── docs/metal-shader-log.md  # Metal のシェーダーのログの所在・写し・受け皿の表・試験・確かめ方（TASK-1567）
├── docs/metal-residency.md   # Metal の常駐の集合と合計の上限（TASK-1824）の所在と、本リポの現状の事実・操作の返す値・投入に付ける集合・問合せの答え・試験・確かめ（8/8）
├── docs/interop-flow-check.md  # 外部メモリと完了の合図を別の device へ渡して描く 4 段の試験の所在と、本リポの現状の事実・所在・4 段の試験（1/4）・例外 API の走査（2/4）・確かめ方・完了の条件の確かめ（4/4）（TASK-991）
├── docs/contract-buffer-query.md  # バッファの大きさ・用途の問合せの所在と、本リポの現状の事実・現状の形（2/6・3/6）・試験（4/6）・方針の整理（5/6）・完了の条件の確かめ（6/6）（TASK-310）
├── docs/memory-pool-ranges.md  # 割り当ての方針の値と範囲の表の所在（TASK-1799）・位置を指定して置く口と続いた空き（TASK-1817）
├── docs/memory-usage-report.md  # device のメモリの使用量・予算・上限の報告の型・操作・数え方・試験・確かめ（TASK-1827）
├── docs/collective-group.md  # 名前を付けた group と rank の型・集合通信の完了の値と模擬の参加者の所在と、本リポの現状の事実・試験・確かめ方・完了の条件の確かめ（4/4）（TASK-1801）
├── docs/collective-ops.md  # 集合通信の要求の型と検査・投入の突き合わせの所在と、本リポの現状の事実・拒否・試験・確かめ方・完了の条件の確かめ（5/5）（TASK-1802）
├── docs/contract-fault-injection.md  # 故障の差し込みの部品の所在と、本リポの現状の事実・現状の形（2/8〜6/8）・試験（7/8）（TASK-271）・完了不明の投入を再試行しないことの試験（TASK-274）・能力の問合せの値の差し替え（TASK-921 の 1/6）・分けた 2 つの頁の索引
├── docs/contract-fault-injection-usage.md  # 故障の差し込みの使い分けの手順（8/8）・完了の条件の確かめ（8/8）・背後実装ごとの `fault_hooks`・provider の request の呼び出しの数（TASK-271）
├── docs/contract-fault-injection-supplements.md  # 故障の差し込みの部品の今の値の補い（TASK-271）
├── docs/validation-intake.md  # 検証レイヤーの不正の受け口と失敗の種類の入口の所在と、本リポの現状の事実・現状の形・段の表・確かめ方（TASK-554）
├── docs/validation-layer.md  # device を包む検証の層の型と feature `api-validation` の所在と、本リポの現状の事実・試験・確かめ方（TASK-1563）
├── docs/pipeline-shader-validation.md  # パイプラインごとのシェーダーの検証の指定の所在・口と値・鍵・背後実装ごとの返し・報告のあった投入の返し・試験・確かめ方・完了の条件の確かめ（6/6）（TASK-1570）・種類ごとの報告を調べる試験（TASK-1571）
├── docs/pipeline-replace.md  # 作成済みのパイプラインの中身の差し替えの所在・口と鍵・背後実装の返し・Metal・Vulkan・CUDA の差し替えの順・成果物の台帳（TASK-1771・TASK-1772・TASK-1773・TASK-1774）
├── docs/pipeline-replace-tests.md  # 同じ差し替えの試験・確かめ方
├── docs/pipeline-shader-validation-cost.md  # シェーダーの検証の有無で GPU の時間とパイプラインを作る時間を測る試験と、結果を記録にして比べる道具の所在・測る組・守り・出力・記録・比べ・確かめ方（TASK-1571）
├── docs/validation-cost-line.example.json  # 同じ測定の結果の 1 行の見本（値は作り物）
├── docs/validation-cost-device-names.example.txt  # 同じ測定で受ける device の名前と断る名前の例
├── docs/device-lost-notify.md  # ロストの通知先の関数の型を native と wasm32 で確かめる試験の所在と、本リポの現状の事実・確かめ方（TASK-138）
├── docs/error-scope.md       # 捕捉されなかったエラーの口とエラーの範囲の所在と、本リポの現状の事実（TASK-140）・捕捉されなかったエラーの口と保持（1/5）・範囲の開始と終了（2/5）・故障の差し込みの見本への配線と配送の順（3/5）・共通の crate と契約の crate の項目ごとの試験（4/5）・完了の条件の確かめ（5/5）
├── docs/error-scope-capture.md  # エラーの値から範囲の種類を引く関数と範囲が数えた件数の読み出し・種類ごとの捕捉の試験・入れ子と件数の試験・完了の条件の確かめ（TASK-1450）の所在と現状の事実
├── docs/out-of-bounds-access.md # 範囲外のアクセスの保証の鍵と階の型・有効な階・要求の照らし・公開のパスからの試験・要求の照らしと結果の保証の試験・完了の条件の確かめの出力の所在と、本リポの現状の事実（TASK-1586）・Vulkan の背後実装が有効にする守りと鍵の値（TASK-1587）・Metal の背後実装の鍵の値と束縛の前のアクセスの試験（TASK-1590）・CUDA の背後実装の鍵の値（TASK-1591）
├── docs/entry-gate.md # 操作の入口の有無の照らしと、確かめの結果の問合せの値への写しと次元と範囲の形の検査と検査の順を 1 つにした入口の関数・非対応の入口の試験・取得の失敗の試験・形の不一致の試験・完了の条件の確かめの所在と、本リポの現状の事実（TASK-2740）
├── docs/launch-failure-mark.md # 失敗した起動の印の表の所在と、本リポの現状の事実（TASK-1576）
├── docs/device-descriptor.md # device の記述子の所在と、本リポの現状の事実・記述子の型と値の検査（1/5）・申告を能力の問合せに当てる検査（2/5）・呼び出しの記録の書き出し（3/5）・操作の記録（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base c0bb6723）（TASK-1422）
├── docs/memory-placement.md # バッファの置き場の口の所在と、本リポの現状の事実・値と記述子・能力の鍵・操作・Metal の確保と読み戻しの待ち・試験（TASK-1814）
├── docs/memory-heap.md # 明示のヒープと大きさの問合せの口の所在と、本リポの現状の事実・型・能力の鍵・操作・実装ごとの返し・Metal の背後実装・試験（TASK-1817）
├── docs/memory-residency.md # メモリの常駐の口の所在と、本リポの現状の事実・鍵・記述子の欄・操作・試験（TASK-1826）
├── docs/debug-labels.md # 記録先の名前の所在と、本リポの現状の事実・操作・包む型の転送・鍵・Metal の動き・ほかの背後実装・捕捉・試験・確かめ方（TASK-1918）
├── docs/capture-types.md # 投入の捕捉の操作と値の所在と、本リポの現状の事実・操作・型・包む型の転送・鍵・Metal の動き・試験・確かめ方（TASK-1918）
├── docs/diagnostic-message.md # 診断メッセージの型と重大度と種類の写し・診断の口と既定の保持と配送の部品・破棄の件数の報告・公開のパスからの試験・完了の条件の確かめの出力の所在と、本リポの現状の事実（TASK-1562）
├── docs/failure-class-contract-test.md  # 失敗の種類を戻り値だけで区別する共通の契約テストの所在と、本リポの現状の事実・値の出どころ・対応する試験・段の表・確かめ方（TASK-272）
├── docs/complex-types.md    # 複素数の値の型・並び・ホストのバイト列との変換の所在・値の型と並び（1/6）・用途の区分の名前と符号反転・共役・取り出しと組み立ての参照（2/6）・比較と加減乗除・絶対値の参照（3/6）・書いて読み戻した値と取り出しの一致の試験（4/6）・比較と数学の演算の試験（5/6）・公開 API の検査と完了の条件の確かめ（6/6）・段の表（TASK-2742）
├── docs/indirect-args-types.md  # 間接実行の引数の型の所在と、本リポの現状の事実・現状の形（2/6・3/6）・試験（4/6）・試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base dd1a116）（TASK-1878）・今の値の補い（base 70ab958）
├── docs/dispatch-indirect.md  # グループの数をバッファから読む dispatch の操作の所在・引数・既定の本体・包む型の転送・Metal の動き・CUDA の動き・試験・確かめ方・Metal の確かめ（TASK-807・TASK-777）
├── docs/launch-check-dry-run.md  # 起動の前の照らしの関数・dry run の入口・compute の指定の型・指定を受ける操作・総スレッド数の dispatch と最大スレッド数の問合せの口の所在・試験・確かめ方（TASK-2040）
├── docs/buffer-map-ports.md  # バッファの対応付けの操作の所在・操作の形・実装ごとの返し・Metal の背後実装の動き・CUDA の背後実装の動き・試験用の device の動き・`STRICT_WEBGPU_COMPLIANCE` を持たせた device・試験・確かめ方・完了の条件の確かめ（4/4）（TASK-2959）
├── docs/buffer-staging-write.md  # 確定したときだけバッファへ書く値（`MemoryOps::write_buffer_with`）の所在・操作の形・実装ごとの返し・試験用の device の動き・包む型・試験・確かめ方（TASK-2965）
├── docs/query-check.md       # 問合せの結果の配置と問合せの組・解決先の検査の所在と、本リポの現状の事実・現状の形（1/5）・現状の形（2/5）・対応するテスト・確かめ方・結果の配置と個数の上限の試験（3/5）・解決先の整列・範囲・長さの試験（4/5）・完了の条件の確かめ（5/5）・段の表（TASK-1877）
├── docs/pipeline-cache-object.md  # パイプラインのキャッシュの入れ物と操作・バイト列の封筒と断る理由の型の所在・動き・封筒の並び・試験（TASK-506）
├── docs/pipeline-cache-capability-keys.md  # パイプラインの作成とキャッシュまわりの能力の 4 つの鍵と CUDA の値の所在・鍵・値・試験・確かめ方（TASK-1705）
├── docs/shader-log-request.md  # シェーダーのログの受け取りの指定の所在・記述子の欄・device の要求・試験・確かめ方（TASK-1567）
├── docs/shader-log-capability.md  # シェーダーの中から出したログを受け取れるかを問う能力の鍵と CUDA の値の所在・値・失敗のログの観察・試験・確かめ方（TASK-1569）
├── docs/query-set-types.md   # 問合せの組の型・操作の口・確かめた解決先の台帳の所在・型の動き・台帳・試験用の device の動き・試験（TASK-609）
├── docs/ray-tracing-types.md  # 加速構造の型の所在・型の動き・試験・確かめ方・完了の条件の確かめ（8/8）（TASK-684）
├── docs/ray-tracing-descriptors.md # 加速構造の記述と検査の所在・型の動き・検査・試験・確かめ方・完了の条件の確かめ（6/6）（TASK-2085）
├── docs/ray-tracing-stub.md   # 加速構造の作成と非対応の返しを模擬するスタブの所在・動き・試験・確かめ方・完了の条件の確かめ（6/6）（TASK-685）
├── docs/native-kernel-port.md  # N・G のカーネルを走らせる口の型と `Device::native_kernels`・試験用の device の答えの所在・型の動き・試験・確かめ方・出力の見方（TASK-933）
├── docs/bundled-kernel-review.md  # 同梱のカーネルを足す・変えるときにレビューで照らす点（範囲・終わること・束縛・要る機能）・照らした結果の書き方・確かめ方（TASK-2968）
├── docs/metal-native-kernels.md  # Metal の N・G のカーネル 8 入口と投入の所在・束縛・動き・確かめ方（TASK-933）・出力の形の試験（4/5）・完了の条件の確かめ（5/5）・照らした結果（8 入口）
├── docs/device-custom-ports.md  # 利用者が実装した device を具体型へ戻す口（TASK-2929）の所在と動き・試験・custom の 3 つの行の能力の問合せの鍵と値と共通の検査（2/6）・Metal の返し（3/6）・Metal の device の要る試験（4/6）・公開の口だけから呼ぶ契約テスト（5/6）・完了の条件の確かめ（6/6）・instance と adapter を具体型へ戻す口（追加の 1/3）・instance と adapter の 4 つの鍵と Metal の返し（追加の 2/3）
├── docs/parity-numeric-inputs.md  # 数値の入力の表と CPU の参照の所在・表の並びと行の数・バイト列・参照と旗・試験（TASK-2150）
```
