# リポジトリ構造の詳細: docs/ の一覧（上の層）

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/upper-layer-check.md  # 上の層の検査の所在・出力の読み方・振る舞いと対応するテスト・確かめ方（TASK-15）
├── docs/upper-compute-path.md  # 上の層の device・queue・記録先・投入の印の型の所在・型ごとの動き・feature・確かめ方（TASK-2386）・device・queue・記録先・投入の印の型（1/5）・compute のパスの開始と終了（2/5）・バッファの包み（3/5）・試験用の device での試験（4/5）・完了の条件の確かめ（5/5）・パイプライン・束縛の組・dispatch（6/7）・完了の条件の確かめ（7/7）・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）
├── docs/upper-source-check.md  # 上の層のソースの走査の所在と、本リポの現状の事実・環境変数・ファイルの読み取りとグローバルな状態の走査（1/4）・関数ごとの契約の呼び出しと失敗の構築の走査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・`dispatch_workgroups` の行・同じ名前の定義が複数ある関数の行（5/5）・段の表・今の値の補い（base f4b9d8f）・backend の隠しの口の走査（TASK-2387）
├── docs/upper-layer-crate-check.md  # 上の層の crate の実物に当てた検査の記録の所在と、本リポの現状・unsafe と直接依存の記録（1/3）・単独のビルドと feature の木の記録（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 6a62700）・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・今の値の補い（base f4b9d8f）・今の値の補い（base 1b5ab17）・今の値の補い（base 55fd9c1）・今の値の補い（TASK-2386 の 7/7）（TASK-262）
├── docs/cross-layer-types.md  # 層をまたぐ型の受け渡しの試験の所在・層をまたぐ受け渡しの試験（1/2）・完了の条件の確かめ（2/2）・段の表・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・下-2 の計算の補い（TASK-260）
├── docs/upper-exec-same-device.md  # 上の層と下-2 を 1 つの device で通す試験の所在・上の層と下-2 を 1 つの device で通す試験（1/3）・上の層の検査を新しい試験を含む構成に当てた記録（2/3）・完了の条件の確かめ（3/3）・段の表・今の値の補い（base c956c96）・今の値の補い（base f4b9d8f）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1b5ab17）・今の値の補い（base 55fd9c1）・今の値の補い（TASK-2386 の 7/7）（TASK-261）・CPU の経路の試験の補い（TASK-260）
├── docs/upper-dispatch-check.md  # 上の層と下-1 の直接を比べる試験の所在・比べ方・device に触らない試験・device の要る試験・確かめ方・完了の条件の確かめ（4/4）（TASK-2403）・CUDA の `CudaC` のカーネルの組み立て（1/5）・CUDA の device の要る試験（2/5）・完了の条件の確かめ（5/5）（TASK-2425）・段の表
├── docs/upper-failure-check.md  # 失敗の値が上の層を通しても同じかを見る手順の所在・手順と照らす値・試験用の device の試験・確かめ方（TASK-2426）
├── docs/upper-completion-errors.md  # 上の層の完了の受け渡しの口の所在・動き・確かめ方（TASK-2397）
├── docs/upper-instance.md  # 上の層の instance の窓口と操作の口の所在・関数ごとの動き・feature・試験・確かめ方・完了の条件の確かめ（TASK-2389）
├── docs/upper-capability.md  # 上の層の能力・上限・情報の問合せの所在・関数ごとの動き・試験・名前での分岐の走査・確かめ方（TASK-2390）
├── docs/upper-buffer.md  # 上の層のバッファの操作の所在・関数ごとの動き・feature・試験・確かめ方・完了の条件の確かめ（TASK-2391）
├── docs/upper-recording-ports.md  # 上の層の追加の記録の口の名前と試験の名前（TASK-2394）
├── docs/upper-util.md  # 上の層の util（値の切り上げ・格納形式の型・SPIR-V の語の列）の所在・動き・確かめ方（TASK-2401）
```
