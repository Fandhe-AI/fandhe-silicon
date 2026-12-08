# 公開 API の検査（TASK-241）の所在と現状の事実

本リポのコードと公開テストから観測できる事実だけを記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-241。ポインタのみ）。本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 現状と前提の確認（1/6）（TASK-241）

1/6（#3952）で、コードと公開テストから観測できる事実だけを記録した。前提・完了の条件の正は private spec 側の記録に従う（ポインタのみ）。コードは変えていない。

### 前提

| 前提 | 本リポの物 | 確かめ方 |
| ---- | ---------- | -------- |
| TASK-10 | `scripts/public-api-check.sh`（[public-api-wgpu-check](public-api-wgpu-check.md)） | `gh issue view 363 --json state`（CLOSED） |
| TASK-22 | `wasm/`（[wasm32-node-foundation](wasm32-node-foundation.md)） | `gh issue view 368 --json state`（CLOSED） |
| TASK-37 | 公開側に文書は無い。記録は private spec 側（ポインタのみ） | `gh issue view 168 --json state`（CLOSED） |

### 現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 公開 API の抽出の口 | `scripts/public-api-check.sh --emit-json <dir>` は `{lib}.{組}.json` を写すだけで検査しない | スクリプトの先頭コメント |
| CI | `deny` ジョブが `make public-api-check` を呼ぶ | `grep -n 'public-api-check' .github/workflows/ci.yml` |
| `make public-api-check` | 終了コード 0 で、`ok:` の行が出た（件数の値は時点で変わるので書かない） | `make public-api-check` |
| パイプライン生成の入力の型 | `PipelineInput` は `#[non_exhaustive]` の enum（形は [artifact-input-types](artifact-input-types.md)） | `grep -n -B1 'pub enum PipelineInput' crates/core/src/execution.rs` |
| 契約の crate の公開面 | feature で切り替わる backend のモジュールだけ | `grep -n '^pub' crates/contract/src/lib.rs` |
| 契約の crate の feature | `[features]` を正とする（本書に列挙しない） | `sed -n '/\[features\]/,/^$/p' crates/contract/Cargo.toml` |

### 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/6 | 現状と前提の確認 | #3952 |
| 2/6 | 実装 | #3953 |
| 3/6 | テスト | #3954 |
| 4/6 | 実装 | #3955 |
| 5/6 | 実装 | #3956 |
| 6/6 | CI への組み込み | #3957 |

後の段で足す検査の振る舞い・試験は、その PR のコードと公開テストが示し、その PR で本書に節を足す。守る規約は [coding-rust](../.claude/rules/coding-rust.md)・[spec-confidentiality](../.claude/rules/spec-confidentiality.md)。

確かめた base は `b0f3982ea9a037bce40d63b6729a33ecbcc6ea07`、`docs/spec` の gitlink は `f603cba40283866ca89338a66a85a9bde085a0d9`。

## (1) の検査の実装（2/6）（TASK-241）

内容の (1) の機械検査を入れた。コードと公開テストから観測できる事実だけを記録する。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 検査本体 | `scripts/public-api-webgpu-check.sh --config public-api-webgpu-check.conf`（`make public-api-webgpu-check`）。CI の `deny` ジョブも実行する（6/6 で組み込んだ） | スクリプトの先頭コメント |
| 抽出 | `public-api-check.sh --emit-json <dir> --without-feature native-blocking-wait` を共有する。対象は core と contract の 2 本で、片方が欠けたら終了コード 2 | `scripts/test-public-api-check.sh` の `without_*` |
| 数えるもの | 公開の関数・メソッド・再公開のうち、名前を `_` で区切った語が語の一覧の語に等しいもの（部分一致では当てない）。参照先が外部 crate または解決できない glob の再公開は、名前を照合できないので終了コード 2 で止める | スクリプトの先頭コメント |
| 語の一覧 | `public-api-webgpu-check.conf` の節 `[blocking-words]` | 同ファイルの先頭 |
| 終了コード | 0 一致なし・1 一致あり・2 誤用または前提の不足または読み切れない入力 | スクリプトの先頭コメント |
| 検査しないもの | 語を含まない名前、非ブロッキングの形の有無、exec・upper、他の feature の組 | スクリプトの先頭コメント |
| 現状 | 手元で `make public-api-webgpu-check` が終了コード 0（件数の値は時点で変わるので書かない） | `make public-api-webgpu-check` |

振る舞いとテストの対応は、次の節（3/6）にまとめた。

## (1) の検査の試験（3/6）（TASK-241）

(1) の検査の回帰テストを入れた。コードと公開テストから観測できる事実だけを記録する。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 所在 | `scripts/test-public-api-webgpu-check.sh`（`make test-public-api-webgpu-check`）。前提は python3・cargo・git で、無ければ失敗する（skip しない）。CI の `deny` ジョブも実行する（6/6 で組み込んだ） | スクリプトの先頭コメント |
| 構成 | 前半は合成 JSON を `--json` で渡す経路（cargo・git を呼ばない）。後半は package 名が `fandhe-silicon-core`・`fandhe-silicon-contract` の依存なしの一時 workspace に検査本体・`public-api-check.sh`・`lib.sh` を写し、実物の rustdoc の JSON で既定の経路を通す | 同上 |
| 副作用 | リポジトリのファイルを変更しない・ネットワーク不要（一時ディレクトリは終了時に消す） | 同上 |
| 判定 | 終了コード + 標準出力 + 標準エラーの部分一致。終了コード 2 のケースは `ok:`・`record:` が無いことも見る | `check` 関数 |
| 確かめ方 | 件数の値は時点で変わるので書かない | `make test-public-api-webgpu-check` |

### 振る舞いとテストの対応

| 振る舞い | テストのケース |
| -------- | -------------- |
| 語の照合は `_` 区切りの語の等号で、大文字小文字を区別せず、部分一致では当てない | 「大文字小文字を区別しない」「部分一致には当てない」 |
| 数えるのは公開の関数・メソッド・再公開だけ（非公開・他 crate・関数でも再公開でもないものは数えない） | 「非公開・他 crate の関数は数えない」「関数でも再公開でもないアイテムは数えない」「trait の impl のメソッド（default）も当たる」 |
| 再公開は 1 件を 2 回数えず、name と use.name が別の語なら両方数える | 「name と use.name が同じ再公開は 1 回」「name と use.name が別の語なら両方数える」 |
| 違反は終了コード 1 で `violation:`・`FAILED:` を出し、`ok:` を出さない。複数 JSON は合計する | 「自由関数の語の一致」「FAILED の行」「複数 JSON の合計」 |
| 出力の値は無害化する | 「違反の出力の値の無害化」 |
| 設定・JSON・glob の再公開の誤用は終了コード 2 で、締めの行を出さない | 「未知の節」から「解決できない glob の再公開」までの終了コード 2 の各ケース |
| 実物の設定の各語が当たる | 「実物の語が当たる」（語は設定から実行時に作る） |
| feature `native-blocking-wait` を外した構成では、その feature の裏にある語の名前の関数は 0 件 | `real_feature_gated` |
| 同じ関数を feature の裏から出すと終了コード 1 になる（違反を 1 件足すと落ちる）。core・メソッド・再公開も対象 | `real_contract_fn`・`real_core_fn`・`real_method`・`real_reexport` |
| 作業ツリーに変更があれば commit に `-dirty` が付く。ホストの絶対パスを標準出力に出さない | `real_clean_commit`・`real_feature_gated_dirty`・`real` 関数の判定 |
| JSON を作る段の失敗・契約の crate が無い workspace・core と contract がそろわない出力・重複・commit が取れない場合は終了コード 2 | `real_build_fail`・`real_no_contract`・`real_no_emit`・`real_core_only`・`real_duplicate_emit`・`real_emit_exit1`・`real_no_commit` |
| 一時 workspace の準備に失敗したら失敗として数える | `real_fixture_setup` |


## (2) の検査の実装と試験（4/6）（TASK-241）

内容の (2)（パイプライン生成の入力の形）の機械検査と回帰テストを、(1) と同じスクリプトに足した。コードと公開テストから観測できる事実だけを記録する。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 検査本体 | `scripts/public-api-webgpu-check.sh` に同居する（新しいスクリプトは無い）。rustdoc の JSON は (1) と同じ 2 本を共有し、`cargo rustdoc` は 1 回で済む。CI の `deny` ジョブも実行する（6/6 で組み込んだ） | スクリプトの先頭コメント |
| E1 | core の文書に、公開の `PipelineInput` がちょうど 1 つあり、enum で、`non_exhaustive` の印を持つこと。0 件・2 件以上・enum でない・印が無い・core 以外の文書にある定義は違反（再公開は数えない） | `make test-public-api-webgpu-check` |
| E2 | その enum が `Wgsl` の variant を持つこと | 同上 |
| F1 | 名前に pipeline と生成の語を含む公開の関数・メソッドは、引数の型か generics に `PipelineInput` を持つこと（参照・入れ子・`impl Into<..>` の中を含む）。パスの最後の区切りで照合する。生成の語の一覧はスクリプトの定数で、テストは実行時にそこから読む | 同上 |
| 形の崩れ | `attrs`・`variants` が並びでない、variant の id が解決できない、名前が当たった関数の `sig` が読めない場合は終了コード 2。名前が当たらない関数の `sig` は読まない | 同上 |
| `--json` の経路 | core の文書が無いときは E1・E2 をかけず、`record:` の `pipeline_input_checked=0` で明示する。F1 と core 以外の文書にある定義の検出はかける。既定の経路は常に `pipeline_input_checked=1` | 同上 |
| 出力 | `scanned:` の末尾に `pipeline_create_functions=`・`pipeline_input_violations=`、`record:` の末尾に `pipeline_create_functions_total=`・`pipeline_input_checked=`・`pipeline_input_violations_total=`、`ok:` の末尾に `, pipeline input ok`。(2) の違反は `check=pipeline-input` または `check=pipeline-create` の行で、`FAILED:` の件数は (1) と (2) の合計。(1) の行の形は変えていない | スクリプトの先頭コメント |
| 検査しないもの | 名前に pipeline と生成の語の両方を含まない生成の口、再公開の名前、外部 crate の関数、variant の中身の形、`Wgsl` 以外の variant の有無、exec・upper の公開面、(1) と同じ組以外の feature の組（外した feature の裏に置いた関数は見えない）、生成の関数が実際に WGSL を受け付けるか | 同上 |
| 現状 | 手元で `make public-api-webgpu-check` が終了コード 0（件数の値は時点で変わるので書かない） | `make public-api-webgpu-check` |

### 振る舞いとテストの対応

| 振る舞い | テストのケース |
| -------- | -------------- |
| core の文書があれば E1・E2 をかけ、無ければ `pipeline_input_checked=0` で明示する | 「core の文書がなければ E1・E2 はかけない」「core の文書があれば検査済み」 |
| 印・`Wgsl`・enum・定義の数・core の外の定義の違反は終了コード 1 | 「non_exhaustive の印が無い」から「core が無くても外の定義は違反」まで |
| 再公開は定義に数えない・旧表記の印も受ける | 「再公開は定義に数えない」「旧表記の non_exhaustive の印」 |
| 生成の関数が `PipelineInput` を取れば通り、取らなければ終了コード 1（参照・パス・generics・`impl Into` の形、大文字、trait のメソッド、生成の語ごと） | 「生成の関数が PipelineInput を取る」から「generics の bound の PipelineInput」まで・「PipelineInput を取らない生成の関数」から「引数が無い生成の関数も違反」まで・「生成の語が当たる」 |
| 名前が当たらない関数・非公開の関数は数えず、`sig` も読まない | 「名前が当たらない関数は数えず sig も読まない」「非公開の生成の関数は数えない」 |
| (1) と (2) の違反は合計し、(1) の行の形は変わらない | 「(1) と (2) の違反の合計」「(1) の違反の行の形は変わらない」 |
| 形の崩れは終了コード 2 で、締めの行を出さない | 「attrs が並びでない」から「sig の inputs が並びでない」まで |
| 実物の rustdoc の JSON で、印を外す・`Wgsl` を外す・2 つ目の定義・定義が無い・`PipelineInput` を取らない生成の関数・メソッドを足すと落ちる。取る関数は通る。外した feature の裏の関数は 0 件 | `real_pi_no_attr`・`real_pi_no_wgsl`・`real_pi_dup`・`real_pi_missing`・`real_pipeline_bytes`・`real_pipeline_method`・`real_pipeline_input`・`real_pipeline_gated` |

## (3) の検査の実装と試験（5/6）（TASK-241）

内容の (3)（拡張 trait の feature への閉じ込めと、submit 系の `wait` 引数の形）の機械検査と回帰テストを、(1)(2) と同じスクリプトに足した。コードと公開テストから観測できる事実だけを記録する。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 検査本体 | `scripts/public-api-webgpu-check.sh` に同居する（新しいスクリプトは無い）。rustdoc の JSON は、(1)(2) 用の `native-blocking-wait` を外した組 A に加えて、`ext-interop` を外した組 B を作る。このため `public-api-check.sh --emit-json` は 2 回呼ばれる（4/6 の節の「`cargo rustdoc` は 1 回」は組 A だけの事実）。CI の `deny` ジョブも実行する（6/6 で組み込んだ） | スクリプトの先頭コメント |
| G1（組 B） | `ExternalInterop` という名前の公開アイテム（種類を問わない。再公開を含む）と、名前が `export_memory`・`import_memory`・`export_semaphore`・`import_semaphore` に完全一致する公開の関数・再公開が、`ext-interop` を外した組に 1 件も無いこと。組 A では `ExternalInterop` の数を `external_interop_items` として数えるだけで、合否に使わない | `make test-public-api-webgpu-check` |
| G2（組 A・B） | 公開の `ImportedSemaphoreHandle` の定義（再公開・variant・field・関数は数えない）は core の文書に 1 件までで、完全なパスが `fandhe_silicon_core::execution::ImportedSemaphoreHandle`。core 以外の文書にある・2 件以上・execution の外は違反。0 件は違反にせず、`semaphore_handle_defined=0` で示す | 同上 |
| G3（組 A・B） | 名前を `_` で区切って小文字にした語に `submit` を含む公開の関数・メソッドのうち、`wait` という名前の引数を持つものは、その型が共有参照の slice で、要素が G2 と同じパスの型であること。違反は `not-shared-slice`・`not-semaphore-handle`・`outside-execution`。`wait` を持たない submit 系は `submit_functions` に数えるだけ | 同上 |
| 形の崩れ | 定義の `paths` が引けない・`path` が文字列の並びでない、名前が当たった関数の `sig` や引数の要素が読めない、`wait` の型が object でない、要素の id が引けない場合は終了コード 2。名前が当たらない関数の `sig` は読まない | 同上 |
| `--json` の経路 | `--interop-json <path>...` に組 B の JSON を渡す。`--json` と一緒にだけ使え、単独は終了コード 2。渡さなければ G1 をかけず、`record:` の `ext_interop_checked=0` で明示する。既定の経路は常に `ext_interop_checked=1` で、2 回目の JSON を作る段の失敗や core と contract がそろわない場合は終了コード 2 | 同上 |
| 出力 | 組 A の `scanned:` の末尾に `external_interop_items=`・`semaphore_handle_defs=`・`submit_functions=`・`submit_wait_params=`・`interop_violations=`。組 B の `scanned:` は (1)(2) の欄を持たず `interop_op_names=` を持つ。`record:` の末尾に `interop_documents=`・`ext_interop_checked=`・`external_interop_items_total=`・`semaphore_handle_defined=`・`submit_wait_params_total=`・`interop_violations_total=`、`ok:` の末尾に `, ext-interop ok`（`--interop-json` 無しで G1 をかけないときは `, ext-interop skipped`）。違反は `check=ext-interop`・`check=semaphore-handle`・`check=submit-wait` の行で、`FAILED:` の件数は (1)(2)(3) の合計。(1)(2) の行の形は変えていない | スクリプトの先頭コメント |
| 検査しないもの | `ExternalInterop` 以外の拡張 trait の名前、4 操作以外の名前の拡張の操作（語の照合はしない）、`wait` を持たない submit 系、`submit` の語を含まない名前の待ちを取る口、exec・upper の公開面、外した feature の裏に置いた submit の `wait` の形（その feature を外した組で見えるものに限る）、実行時に WebGPU 側の実装が `wait` を空として扱うか | 同上 |
| 現状 | 手元で `make public-api-webgpu-check` が終了コード 0（件数の値は時点で変わるので書かない） | `make public-api-webgpu-check` |

### 振る舞いとテストの対応

| 振る舞い | テストのケース |
| -------- | -------------- |
| `--interop-json` の有無で `ext_interop_checked` が 1 / 0 になり、単独指定は終了コード 2 | 「--interop-json が無ければ G1 をかけない」「--interop-json があれば検査済み」「--interop-json の単独指定」 |
| 組 B に拡張 trait・その再公開・4 操作の名前（関数・再公開）があれば終了コード 1。部分一致・他 crate・非公開は当てない | 「組 B の拡張 trait は違反」から「組 B の操作名の再公開は違反」まで・「操作名は完全一致だけ」 |
| 組 A の拡張 trait は数えるだけで違反にならない | 「組 A の拡張 trait は違反にならない」 |
| 定義が core の `execution` にあれば通り、core の直下・他のモジュール・core 以外の文書・2 件は違反。再公開・variant・関数は数えない | 「定義が core の execution にある」・「core の外の定義」から「定義が 2 件」まで・「再公開・variant・関数は定義に数えない」 |
| `wait` が `&[ImportedSemaphoreHandle]` なら通り、`&mut`・`Vec`・`&H`・配列・`&[u32]`・別の名前・execution の外は終了コード 1 | 「wait が &[ImportedSemaphoreHandle]」・「wait が &mut [..]」から「wait の要素が core の直下」まで |
| `submit_render`・メソッド・大文字の名前も対象。`wait` を持たない submit・`submit` の語を含まない名前・非公開は違反にしない | 「submit_render も対象」から「非公開の submit は数えない」まで |
| (1)(2)(3) の違反は合計し、(1) の行の形は変わらない | 「(1)(2)(3) の違反が FAILED に合計される」「(1) の違反の行の形は変わらない」 |
| 形の崩れは終了コード 2 で、締めの行を出さない | 「定義の paths が無い」から「組 B の wait の要素の id が引けない」まで |
| 実物の rustdoc の JSON で、`ext-interop` の裏の拡張 trait は 0 件、裏から出す・操作名の自由関数を足すと落ちる | `real_interop_gated`・`real_interop_open`・`real_interop_op_fn` |
| 実物で、`execution` の型と `&[..]` の `submit`・`submit_render` は通り、型の置き場や `wait` の形が違うと落ちる | `real_submit_ok`・`real_handle_root`・`real_handle_contract`・`real_wait_vec`・`real_wait_mut`・`real_wait_u32`・`real_submit_nowait` |
| 2 回目の JSON を作る段だけの失敗、2 回目だけ contract の文書が出ない場合は終了コード 2 | `real_second_emit_fail`・`real_second_core_only` |

## CI への組み込みと完了の条件の確かめ（6/6）（TASK-241）

記録の正は private spec 側の TASK-241（ポインタのみ）。本リポの事実として確かめられること。

| 確かめること | 事実 | 確かめ方 |
| ------------ | ---- | -------- |
| CI に組み込まれている | CI の `deny` ジョブが `make public-api-webgpu-check` と `make test-public-api-webgpu-check` を呼ぶ（`continue-on-error` なし） | `grep -n webgpu .github/workflows/ci.yml`・`make ci-frame-check` |
| 実物のリポジトリで合格する | 引数なしで終了コード 0 になり、`scanned:`・`record:`・`ok:` が出る（件数の値は時点で変わるので書かない） | `make public-api-webgpu-check` |
| (1) の違反を 1 件足すと落ちる | 一時 workspace の実物の rustdoc の JSON で終了コード 1 | `real_contract_fn`・`real_core_fn`・`real_method`・`real_reexport` |
| (2) の違反を 1 件足すと落ちる | 同上 | `real_pi_no_attr`・`real_pi_no_wgsl`・`real_pi_dup`・`real_pi_missing`・`real_pipeline_bytes`・`real_pipeline_method` |
| (3) の違反を 1 件足すと落ちる | 同上 | `real_interop_open`・`real_interop_op_fn`・`real_handle_root`・`real_handle_contract`・`real_wait_vec`・`real_wait_mut`・`real_wait_u32` |

確かめ方: `make test-public-api-webgpu-check`（`failed=0`）。

## 名前に WebGPU の語を含む公開の操作・型（TASK-155）

記録の正は private spec 側の TASK-155（ポインタのみ）。組 A と組 B の rustdoc の JSON に、同じスクリプトが節 `[webgpu-words]`（`public-api-webgpu-check.conf`）の語で名前を照合する。本リポの事実として確かめられること。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 数える種類 | crate_id が 0 で visibility が public / default のうち、`function`・`use`・`struct`・`enum`・`union`・`trait`・`trait_alias`・`type_alias`・`variant`。`constant`・`static`・field・module は数えない（種類の許可リストで外れる。除外の一覧は持たない） | `(4) const・static・field・module は数えない`・`real_webgpu_const` |
| 名前の照合 | `_` と大文字小文字の切れ目で小文字の語に分け、連続する語をつないだ文字列が節の語に等しければ違反。加えて、大文字だけの語（略語の並び）の中で語が終わる場合も違反にする（つないだ文字列が語で始まり、その手前までの文字列が語より短い。`<語>X` の CamelCase・全部大文字の名前を拾う）。小文字を含む語の途中で一致するだけの名前（`<語>s` など）は当てない。`as_<語>`・`<語>Device`・大文字の略語の並び・`_` で分かれた語を拾う。語を部分に含むだけの名前は拾わない。再公開は局所名（`use.name`）も見る | `(4) 関数 as_ 語`・`(4) struct（CamelCase）`・`(4) 再公開`・`(4) trait alias`・`(4) 大文字の略語の並びに続く名前`・`(4) 語を部分に含むだけの名前は数えない` |
| 出力 | 違反は `violation: crate=<c> features=<f> item=<名前> kind=<種類> check=webgpu-name word=<語>`。`scanned:` の末尾に `webgpu_names=`、`record:` の末尾に `webgpu_names_total=`。`FAILED:` の件数に足す。組 B の `scanned:` にも `webgpu_names=` が付く | `(4) record と FAILED`・`(4) 組 B の scanned にも件数` |
| 組 A と組 B の和集合 | 組 B の JSON にも同じ規則をかけ、組 A で数えた同じ (crate, 名前, 種類, 語) は同じ個数まで引く。`native-blocking-wait` の裏だけにある名前は組 B で拾い、両方にある同じアイテムは 1 件と数える。鍵が同じ別のアイテムが組 A と組 B に 1 つずつあるときも 1 件と数える（件数の表示だけが変わり、終了コードは 1 のまま） | `(4) 組 B にだけある違反を数える`・`(4) 両方にある同じアイテムは 1 件`・`(4) 組 B にだけ増えた分を足す`・`(4) 同名が複数あれば個数で引く`・`real_webgpu_gated` |
| 数えない種類と生成の環境（検査の範囲の外） | 許可リストに無い種類（const・static・field・module・関連型・関連定数・マクロ）は数えない。rustdoc の JSON は Linux で生成するので、`cfg(target_os)` で外れる面は見ない | `(4) 関連型・関連定数・マクロは数えない` |
| glob の再公開 | 外部 crate を指す glob・解決できない参照先は、組 A・B とも (1) と同じ規則で終了コード 2 | `(4) 組 B の外部 crate を指す glob は終了コード 2`・`(4) 組 B の解決できない glob は終了コード 2` |
| 設定の書式 | 節 `[webgpu-words]` は必須。節の重複・空・大文字の語は終了コード 2 | `(4) 節の重複`・`(4) 節が空`・`(4) 節の欠落`・`(4) 大文字の語` |
| 一時 workspace の実物 | 公開の自由関数 `as_<語>` や `<語>` を含む型を足すと終了コード 1。同じ語の定数・static は 0 件で通る | `real_webgpu_fn`・`real_webgpu_struct`・`real_webgpu_method`・`real_webgpu_trait_method`・`real_webgpu_const` |
| 実物のリポジトリ | 引数なしで終了コード 0 | `make public-api-webgpu-check` |

## 現状と前提の確認（1/4）（TASK-313）

記録の正は private spec 側の記録に従う（`docs/spec/05-tasks.md` の TASK-313。ポインタのみ）。

1/4（#7650）では、コードと公開テストから観測できる事実だけを記録する。コード・スクリプト・設定は変えていない。

### 現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 組 A・B の JSON の core の feature | `--without-feature` は contract の feature の列だけを変え、core は feature なしで作られる（core の `[features]` に `default` は無い）。このため組 A・B の core の JSON には feature の裏の口が入らない（`wait_blocking`〈`native-blocking-wait`〉、`submit_exportable` と `interop`〈`ext-interop`〉、`graphics`、`stub_device`〈`test-support`〉）。`--emit-json` だけの経路の `all-features` の組には入る | `grep -n -A8 'sets = \[' scripts/public-api-check.sh`・`sed -n '/^\[features\]/,/^\[/p' crates/core/Cargo.toml` |
| contract の Metal の `impl CommandQueue` | `#[cfg(target_os = "macos")]` の `mod imp` の中にあり、Linux で作る JSON には出ない | `grep -n -E 'cfg\(target_os = "macos"\)\|^mod imp\|impl CommandQueue for' crates/contract/src/backend_metal.rs` |
| exec・upper・wasm-abi の `SubmitToken` | ソースに 0 件 | `git grep -n SubmitToken -- crates/exec crates/upper crates/wasm-abi`（出力なし） |
| `SubmitToken` の作り方 | `#[non_exhaustive]` で、crate の外から構造体式で作れないことを rustdoc の `compile_fail` の例が確かめる。`Default` の impl は無い。`__backend_new` は `#[doc(hidden)]` の `pub fn`（背後実装向け）。型の所在は [contract-submit-types](contract-submit-types.md)（TASK-588） | `grep -n -B12 'pub struct SubmitToken' crates/core/src/execution/submit.rs`・`git grep -n 'Default for SubmitToken' -- crates`（出力なし）・`cargo test -p fandhe-silicon-core --doc` |

補い: 上の表の「exec・upper・wasm-abi の `SubmitToken`」の行は記録した時点の値で、書き換えていない。いま同じコマンドを流すと、`crates/upper/src/encoder.rs` の 5 件に当たる（`crates/upper/tests` にも当たる。`crates/exec`・`crates/wasm-abi` は 0 件）。

### 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 現状と前提の確認 | #7650 |
| 2/4 | 実装 | #7651 |
| 3/4 | テスト | #7652 |
| 4/4 | 試験と完了の条件の確かめ | #7653 |

後の段で足す検査の振る舞い・試験は、その PR のコードと公開テストが示し、その PR で本書に節を足す。

確かめた base のコミット: `5ba9135b867c0d0b6d3f0e62ecf39a5b1ac9c14b`。

## SubmitToken を受ける公開の口の検査の実装（2/4）（TASK-313）

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 検査本体の所在 | `scripts/public-api-webgpu-check.sh` の内容の (5)。(1)〜(4) の数えには混ぜない別の照合 | スクリプト先頭のコメント |
| JSON の組 | 3 回目の `public-api-check.sh --emit-json`（`--without-feature` なし・`--document-hidden-items` なし）の core・contract の `all-features` の JSON だけを読む | `make public-api-webgpu-check` の出力の `features=all-features` の `scanned:` の行 |
| 照合の規則 | 公開の関数・メソッドのうち、引数の型の入れ子の中に core の `SubmitToken` を含むものと、`SubmitToken` の impl（blanket・自動 impl を除く）の `Self` を受けるメソッドの名前を、設定の節と完全一致で照らす。一覧に無ければ違反（終了コード 1）。sig の崩れ・型の id が引けないは終了コード 2。一覧にあって JSON に無い名前は違反にしない | `make test-public-api-webgpu-check`（合成 JSON の合格・違反・入れ子・非公開・id 不明・sig の崩れ） |
| 設定 | `public-api-webgpu-check.conf` の `[submit-token-ops]`。語の文法は `[a-z_][a-z0-9_]*`（ほかの 2 節は `[a-z0-9]+`）。欠落・空・重複・文法違反は終了コード 2 | 設定ファイルの先頭の書式、`make test-public-api-webgpu-check`（欠落・重複・文法違反） |
| 出力 | `scanned:` の末尾に `submit_token_ops` `submit_token_violations`、`record:` の末尾に `submit_token_checked` `submit_token_ops_total` `submit_token_violations_total`、`ok:` の末尾に `, submit token ops ok`（かけないときは `skipped`）、違反は `check=submit-token-op reason=not-allowed` | `make public-api-webgpu-check` |
| `--json` の経路 | `--token-json <path>...` を `--json` と一緒にだけ渡せる。渡さなければ照合せず `submit_token_checked=0` | スクリプトの先頭の使い方、`make test-public-api-webgpu-check`（`--token-json` の有無と単独の誤用） |
| 検査しないもの | `SubmitToken` を受けない口、名前だけの照合なので一覧と同じ名前の別の口、`cfg(target_os)` で外れる面、`#[doc(hidden)]` の公開の口、trait の既定の本体だけの `Self` メソッド、exec・upper・wasm-abi の公開面、production の組 | スクリプトの先頭のコメント |
| 現状 | `make public-api-webgpu-check` が終了コード 0。一覧から 1 件外すと、その名前の `violation:` で終了コード 1 になる | `make public-api-webgpu-check` |

## SubmitToken を受ける口の検査の試験（3/4）（TASK-313）

`scripts/test-public-api-webgpu-check.sh` に内容の (5) の回帰テストを足した。検査本体は変えていない。ここでは、コードと公開テストから観測できる事実だけを記録する。

### 振る舞いとテストの対応

| 振る舞い | 確かめ方 | 試験の名前 |
| -------- | -------- | ---------- |
| 一覧の名前だけなら通り、一覧の外は終了コード 1（値・参照・slice・入れ子の `Option`・trait のメソッド） | 合成 JSON（`--json`・`--token-json`） | `(5) 値で受ける口は違反`・`(5) 参照で受ける口は違反`・`(5) slice で受ける口は違反`・`(5) 入れ子の型の中の SubmitToken も数える`・`(5) trait のメソッド（default）も違反` |
| 返すだけの関数・非公開・受けない口・core 以外のパス・局所の型の id は数えない | 合成 JSON | `(5) 返すだけの関数は数えない`・`(5) 非公開は数えない`・`(5) core 以外のパスの SubmitToken は数えない`・`(5) 局所の型の id は数えない` |
| 名前は完全一致で、部分に含むだけでは通らない | 合成 JSON | `(5) 名前は完全一致で部分に含むだけは違反` |
| `SubmitToken` の impl の `Self` を受けるメソッドは数え、blanket・自動の impl と `Self` を受けない関連関数は数えない。同じメソッドを 2 回数えない | 合成 JSON | `(5) impl の Self を受けるメソッドを数える`・`(5) blanket の impl は数えない`・`(5) 自動の impl は数えない`・`(5) Self を受けない関連関数は数えない`・`(5) 関数の枝と impl の枝の両方に当たる口は 1 件` |
| `--token-json` の有無で `submit_token_checked` が 1 / 0、単独は終了コード 2。複数の JSON は合計し、(1) と (5) の違反は `FAILED:` に合計する | 合成 JSON | `(5) --token-json 無しの record`・`(5) --token-json を 2 本渡すと合計`・`(1) と (5) の違反は FAILED に合計`・`(5) 違反のとき ok を出さない` |
| 形の崩れ（sig・impl の items・型の id）と設定の欠落・空・重複・文法違反は終了コード 2 で、締めの行を出さない | 合成 JSON・設定の合成ファイル | `(5) 関数に sig が無ければ終了コード 2`・`(5) impl の items が並びでなければ終了コード 2`・`(5) impl の for の id が引けなければ終了コード 2`・`(5) 設定の節が空`・`(5) 設定の語の重複` |
| 実物の設定の各名前が読めて通り、接尾を足すと落ちる | 実物の設定から実行時に作る合成 JSON | `実物の一覧の名前は通る`・`実物の一覧の名前に接尾を足すと落ちる` |
| 一時の設定の一覧どおりの trait は通り、一覧の外の口を core・contract に足すと落ちる（陽性対照）。core の feature の裏の口も `all-features` の組で落ちる。derive の impl のメソッドも数え、`#[doc(hidden)]` の口と返すだけの関数は数えない | 一時 workspace の実物の rustdoc の JSON | `real_tok_ok`・`real_tok_extra`・`real_tok_contract_extra`・`real_tok_gated`・`real_tok_self`・`real_tok_self_ctor`・`real_tok_derive`・`real_tok_hidden`・`real_tok_returns_only` |
| 3 回目の JSON を作る段の失敗、core と contract の文書がそろわない場合は終了コード 2 | 一時 workspace の `public-api-check.sh` の差し替え | `real_third_emit_fail`・`real_third_core_only` |

### 確かめ方

`make test-public-api-webgpu-check` の最後の行が `failed=0`。

## 未投入の印の試験（4/4）（TASK-313）

試験を足しただけで、検査本体・`SubmitToken` の形は変えていない。コードと公開テストから観測できる事実だけを記録する。

| 試験の名前 | 入力 | 期待 |
| ---------- | ---- | ---- |
| `SubmitToken` の rustdoc の 2 つ目の `compile_fail` の例（`crates/core/src/execution/submit.rs`） | `let _: SubmitToken = Default::default();` | コンパイルが通らない（`Default` の impl が無い）。1 つ目の例は構造体式 |
| `submit_returns_token`（`crates/core/tests/stub_device_unsubmitted.rs`） | `create_encoder` した記録先を `submit(enc, &[])` する | `Ok(token)` で、`poll(token)` が `Complete` |
| `dropped_encoder_issues_no_token` | `submit` で `t1` を得る。`create_encoder` した記録先を投入せずに `drop` し、もう一度 `submit` して `t2` を得る | `t2.sequence == t1.sequence + 1` |
| `rejected_submit_issues_no_token` | `submit` で `t1` を得る。`submit_many(vec![], &[], &[])` と、空でない `wait` を付けた `submit` を呼ぶ。そのあと `submit` で `t2` を得る | 拒まれた 2 つの呼び出しはどちらも `Err`。`t2.sequence == t1.sequence + 1` |

### 確かめ方

- `cargo test -p fandhe-silicon-core --features test-support --test stub_device_unsubmitted`
- `cargo test -p fandhe-silicon-core --doc`

## 完了の条件の確かめ（4/4）（TASK-313）

確かめた時点のコミット: `22a158f823e37954bb382bf6eb19d185ef016734`（base）に本 PR の差分を載せた作業ツリー。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | `SubmitToken` を受ける公開の口が設定の一覧の中だけにある | `make public-api-webgpu-check` | 終了コード 0。`record:` の末尾は `submit_token_checked=1 submit_token_ops_total=11 submit_token_violations_total=0`、締めの `ok:` は `ok: 2 public API document(s) checked, no blocking-wait names, pipeline input ok, ext-interop ok, submit token ops ok` |
| 2 | 一覧の外の口を足すと落ちる | 3/4 の陽性対照 `real_tok_extra`・`real_tok_contract_extra`・`real_tok_gated`。`make test-public-api-webgpu-check` | 最後の行は `test-public-api-webgpu-check: passed=329 failed=0` |
| 3 | 構造体式・`Default` では作れない | `cargo test -p fandhe-silicon-core --doc`（`SubmitToken` の 2 つの `compile_fail` の例） | 2 つとも ok |
| 4 | 印は `submit` の戻り値で得られ、投入せずに落とした記録先からも拒まれた投入からも払い出されない | `submit_returns_token`・`dropped_encoder_issues_no_token`・`rejected_submit_issues_no_token` | 3 本とも ok |
| 5 | 払い出していない印を `poll` が受け付けない | `poll_reports_lost_for_foreign_or_unissued_tokens`（`crates/core/tests/stub_device_queue.rs`、TASK-156） | ok |
| 6 | unsafe・依存の差分が 0 | `git diff --stat origin/main`・`make deps-check` | `Cargo.lock`・`deps-approved.toml` の差分なし。`make deps-check` は終了コード 0 |

## macOS の組でも流す（TASK-155 の 4/5）

- rustdoc の JSON は流した OS の target で作るので、macOS で流すと `cfg(target_os = "macos")` の公開面も数に入る。
- CI では Linux の `deny` ジョブと macOS の `verify-macos` ジョブの 2 か所で `make public-api-webgpu-check` を流す。回帰テスト（`make test-public-api-webgpu-check`）は `deny` ジョブだけで流す。
- `verify-macos` は main への push でだけ起動する。

| コマンド | 確かめること |
| -------- | ------------ |
| `grep -n "run: make public-api-webgpu-check" .github/workflows/ci.yml` | 2 行（`deny` と `verify-macos`）が出る |
| `make ci-frame-check` | 終了コード 0 |
| `make public-api-webgpu-check` | `ok:` の行が出る（流した OS の組の結果） |
