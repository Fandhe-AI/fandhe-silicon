# 記録先の名前（TASK-1918）の所在と本リポの現状

記録先に名前を付ける操作と、名前が GPU の側へ届くかを問う鍵の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1918。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 操作

| 項目 | 値 |
| ---- | -- |
| 定義 | `crates/core/src/execution/submit.rs` の `CommandQueue::set_encoder_label` |
| 公開のパス | `fandhe_silicon_core::execution::CommandQueue` |
| 引数 | 記録先（`&mut CommandEncoder`）と名前（`&str`） |
| feature の条件 | なし |

既定の本体は引数を読まず、`UnsupportedExtensionDefault { op: "set_encoder_label" }` を返す。`CommandQueue` を実装する型が書き足す必要は無い。

## 包む型の転送

| 包む型 | 動き |
| ------ | ---- |
| device を包む型（`crates/core/src/scoped_device.rs`） | 中の同じ操作を 1 回呼ぶ。`Err` の複製を範囲へ入れる |
| 検証の層（[validation-layer](validation-layer.md)） | 名前を照らさず、中の同じ操作を 1 回呼ぶ |
| 試験用の呼び出しの控え（`crates/contract/src/dispatch_call_probe.rs`） | 中へ渡し、控えない |

呼び出しの記録（[device-descriptor](device-descriptor.md)）の行の名前は `queue.set_encoder_label` で、欄は `encoder` だけ。名前の中身は書かない。

## 鍵

`crates/core/src/debug_capability_key.rs`。公開のパスは `fandhe_silicon_core::debug_capability_key`。

| 定数 | 鍵 | 問うこと |
| ---- | -- | -------- |
| `LABEL_DELIVERY` | `cap:LABEL_DELIVERY` | 記録先や資源に付けた名前が、GPU の側の道具から見えるか |
| `CAPTURE_REGION` | `cap:CAPTURE_REGION` | queue の投入の区間を捕捉できるか |
| `CAPTURE_DEVICE` | `cap:CAPTURE_DEVICE` | device 全体の投入を捕捉できるか |
| `PIPELINE_SHADER_VALIDATION` | `cap:PIPELINE_SHADER_VALIDATION` | パイプラインごとのシェーダーの検証の指定を使えるか（値の決まり方は下の箇条） |
| `DEBUG_CAPABILITY_KEYS` | 上の 4 つをこの順に並べた一覧 | - |

- `PIPELINE_SHADER_VALIDATION` の値（Metal。feature `shader-validation` のビルド）
    - macOS 15 以降で Apple の GPU family の世代 6 以上の device は、開くときに検証を有効にした小さなパイプラインを 1 回作り、有効と読み戻せれば `S2`、そうでなければ `Unsupported`（理由 `NotSupported`）。試しに作る処理の失敗は、開くことを失敗にしない
    - `S2` になるには、利用する側がプログラムの起動の前に `MTL_SHADER_VALIDATION=1` を付ける。基盤はこの変数を読まず、書かない。`Unsupported` の device では、`Enabled` の作成も `Unsupported`
    - 指定したパイプラインにだけ効かせるには、Metal の説明のとおり `MTL_SHADER_VALIDATION_DEFAULT_STATE=none` も付ける
    - `S2` でも、作ったパイプラインの検証が有効でなければ（設定で個別に打ち消されたときなど）、`Enabled` の作成は `BackendFailure`
- `Enabled` で作ったパイプラインを 1 つでも使う投入の結果（Metal）
    - Metal は検証の報告を command buffer の `Error` にせず、ログに残す。件はコマンドバッファの状態が完了になった後に入ることがあるので、確定の前に登録した完了の通知（`addCompletedHandler`）がログを読むまで、その投入は未完了と答える
    - 報告があれば失敗した投入になる。`wait_blocking` は `ValidationFailed`、`poll`・`poll_ex`・`on_complete`・読み戻しは `Error` で終わった投入と同じ扱い（読み戻しの `BackendFailure` の説明は同じ文）。引き継いで失敗した後の投入は `BackendFailure`。device は使い続けられ、検証の受け口と診断の口へは出さない
    - 説明は英語で、件の総数と、先頭の 4 件までの種類の文だけを持つ。関数名・ラベル・アドレス・確保の場所は載せない（種類の文は、番地の空間の名前でない一重引用符の前でも切り、終わりの句点と、値を失った `at GPU address` も外す）
    - ログを読むのは通知だけ。完了を待ち終えた側は、通知の結果がまだ無ければ待ち、期限が切れたら失敗にする。期限は待つ投入ごとに 10 秒まで（破棄と `Drop` が投入済みの列を待つ所は全体で 1 つ）。ログを読めないとき（入れ物が配列でない、読む途中の panic）も失敗にする
    - ほかの投入と、feature `shader-validation` の無いビルドは変わらない
    - dispatch を含む投入が通るのはこの crate の単体試験のビルドだけなので、報告で失敗になるのもそのビルド（それ以外のビルドは、投入を `Unsupported` で拒む）
- 鍵があることは、使えることを意味しない。行の無い表の答えは `UNLISTED_FEATURE_QUERY`
- `STRICT_WEBGPU_COMPLIANCE` の旗があるとき、4 つとも非対応（理由 `NotSupported`）になる

## Metal の動き

`crates/contract/src/backend_metal.rs` の `MetalDevice` が上書きする。

- 照らす順と返す値:
    1. ロストの後は `DeviceLost`
    2. 別の device の記録先は `DeviceMismatch`。識別子が 0 の記録先（通し番号が尽きたとき）は `InvalidArgument`
    3. 途中に NUL のある名前は `InvalidArgument`。文は欄の呼び名と NUL の位置だけで、名前の中身を載せない
- 空の名前は受ける。長さの上限は無い
- 何度呼んでもよく、最後に付けた名前が残る。拒否は前の名前を変えない
- 名前は投入のときに、投入 1 回につき 1 つのコマンドバッファへ `setLabel` で付ける。`submit_many` は、渡した順で最初に名前のある記録先の名前を使う（空の名前も名前のあるものとして数える）。常駐の集合を付ける投入（`submit_with_residency_sets`）でも同じ名前が付く
- 名前は記録の列に入らず、投入の可否・使用中の判定・完了の判定を変えない。記録先を投入せずに捨てると名前も捨てる
- 名前を渡さない印（`discard_labels`）が立つ device でも照らしと返す値は同じで、`setLabel` だけを呼ばない。`MetalDeviceProvider::request` が作る device では立たない
- `LABEL_DELIVERY` の答えは `CUSTOM_PORT_AVAILABLE` と同じ値で、捕捉した値にも `discard_labels` にもよらない

描画の記録先（`RenderEncoder`）には名前を付ける操作が無い。問合せの組の名前は [metal-query-set](metal-query-set.md) にある。

## ほかの背後実装

GL の device は上書きする（[gl-submit](gl-submit.md) の「記録先の名前」）。Vulkan・CUDA は上書きせず、既定の本体のまま。

## 捕捉

操作と値の型は [capture-types](capture-types.md) にある。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `dispatch_default_impl` の `set_encoder_label_is_unsupported_by_default` | 既定の本体の値 |
| `scoped_device_forward` の `an_encoder_label_passes_through_the_wrapper_unchanged` | 記録先と名前が変わらずに中へ届く |
| `validation_layer_forward` の `an_encoder_label_passes_through_the_layer_unchanged` | 同上 |
| `device_trace_ops` の `an_encoder_label_is_written_without_its_text` | 記録の行の全文 |
| `debug_capability_keys` の 2 本 | 鍵の文字列・並びと、ほかの一覧と重ならないこと |
| `strict_gate` の `strict_gates_every_extension_key` | 旗があるときの答え |
| `backend_metal` の `the_last_label_stays_and_a_rejected_one_changes_nothing`・`a_submission_takes_the_first_label_in_the_given_order_and_removes_all`・`closing_and_discarding_encoders_drop_their_labels` | Metal の名前の表の動き（device に触らない） |
| `backend_metal` の `label_delivery_is_available_for_every_capture` | Metal の鍵の答え（device に触らない） |
| `crates/contract/src/backend_metal/imp/label_device_tests.rs` の 5 本（`both_captures_are_unsupported` のほか） | コマンドバッファに付いた名前（常駐の集合を付ける投入を含む）・`discard_labels`・別の device の記録先・名前の有無で結果が変わらないこと（Metal の device が要る。`#[ignore]`） |
| `backend_metal` の `validation_report` の単体試験・`only_the_own_report_of_a_failed_submission_is_a_validation_failure` | 検証の報告の判定の順と説明の組み立て（device に触らない） |
| `crates/contract/src/backend_metal/imp/pipeline_validation_report.rs` の 4 本（うち 2 本はほかの 2 本が起動する子） | 報告のある投入が失敗になること・範囲の中だけの投入と指定の無い投入が通ること・待たない読み戻し（`download_async`）と読み取りの `map_async` が内容を渡さないこと・引き継ぎ・戻り値で返した報告が検証の範囲に写り受け口へ渡らないこと（Metal の device が要る。`#[ignore]`） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test dispatch_default_impl --test scoped_device_forward --test validation_layer_forward --test device_trace_ops --test debug_capability_keys --test strict_gate
cargo test -p fandhe-silicon-contract --all-features --lib -- dispatch_call_probe
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- label
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib -- --ignored label_device_tests
```
