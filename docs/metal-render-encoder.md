# Metal の背後実装の描画の記録先（TASK-843）の所在と本リポの現状

Metal の背後実装が、記録先に渡された描画先を照らす部品と、描画先の表の項目を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-843。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 描画先の表の項目 | `crates/contract/src/backend_metal.rs` の `imp` の中の `TargetEntry`（テクスチャ・幅・高さ・深度の設定 `Option<DepthConfig>`・その描画先を使っている投入の組 `in_flight`）。`MetalDevice::targets` の表の値 | 同ファイル |
| 事実の値 | 同ファイルの `TargetFacts`（識別子・幅・高さ・深度の設定。`imp` の外） | 同ファイル |
| 役割 | 同ファイルの `TargetRole`（`Color`・`Depth`。エラーの文に載せる名前は `color`・`depth`） | 同ファイル |
| 表の引き方 | 同ファイルの `resolve_render_target` | 同ファイル |
| 組の照らし | 同ファイルの `check_color_target`・`check_color_and_depth_targets` | 同ファイル |
| 消去の色 | 同ファイルの `DEFAULT_CLEAR_COLOR`・`clear_color_f64` | 同ファイル |
| 試験の module | `backend_metal::offscreen_target_tests`（device に触らない） | 下の「確かめ方」 |

## 描画先の表の項目

- 色の描画先は `depth: None`、深度の描画先は `create_offscreen_target_with_depth` に渡された `DepthConfig` を `Some` で持つ。幅と高さは作成の入力の値。
- 項目は保持するだけで、`create_offscreen_target`・`create_offscreen_target_with_depth` の外から見える振る舞いは変わらない。

## 照らす部品

- `resolve_render_target(op, role, handle_device_id, own_device_id, id, find)`: device の識別子が違えば `DeviceMismatch`（`find` は呼ばない）。表に無ければ `InvalidArgument`（文に操作の名前と役割の名前）。
- `check_color_target(op, color)`: 色の側が深度の設定を持てば `InvalidArgument`。
- `check_color_and_depth_targets(op, color, depth)`: 色が深度の設定を持つ、深度が深度の設定を持たない、同じ識別子、大きさの違い、の順に当て、最初の原因だけを `InvalidArgument`（文に操作の名前と原因）で返す。
- `clear_color_f64`: 各成分を `f64::from` で広げる。値の検査はしない。

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib backend_metal
```

| 試験 | 内容 |
| ---- | ---- |
| `resolve_rejects_a_foreign_device_without_looking_up` | 識別子が違えば `DeviceMismatch` で `find` を呼ばない |
| `resolve_names_the_operation_and_role_when_missing` | 表に無いとき文に操作の名前と色・深度の名前を含む |
| `resolve_returns_the_table_value` | 表にあれば値を返す |
| `color_target_check_rejects_only_a_depth_target` | 深度の設定の有無の 2 通り |
| `color_and_depth_check_reports_the_first_cause` | 通る組、原因ごとの組、複数に当たるときの最初の原因 |
| `clear_color_widens_each_component` | `DEFAULT_CLEAR_COLOR` の各成分が `f64::from` と等しい |

## `create_render_encoder`

色の描画先 1 つから、command buffer と render encoder まで作った記録先を返す。`create_render_encoder_with_depth` は次の節に書く。

### 照らす順と返す値

| 順 | 場合 | 返す記録先 |
| -- | ---- | ---------- |
| 1 | 自 device がロスト | `DeviceLost { generation }` を持つ記録先 |
| 2 | 描画先 handle の device の識別子が違う | `DeviceMismatch` を持つ記録先（自 device の表は引かない） |
| 3 | 描画先が自 device の表に無い | `InvalidArgument`（文に操作の名前と `color`）を持つ記録先 |
| 4 | 描画先が深度の設定を持つ | `InvalidArgument` を持つ記録先 |
| 5 | 開いている記録先が 32 個ある（下の「開いておける数」） | `CapacityExceeded { op: "create_render_encoder", backend: Metal, capacity: 32 }` を持つ記録先 |
| 6 | `commandBuffer`・`renderCommandEncoderWithDescriptor` が `None`、識別子が尽きた | `BackendFailure`（`op` は失敗した呼び出しの名前）を持つ記録先 |
| 7 | 成功 | 拒否の値を持たない記録先（世代は駆動の後の世代） |

- 1〜6 は記録先の識別子が 0 で、記録先の表に項目を足さず、描画先の表も変えない。識別子が尽きたときは、開いた encoder に `endEncoding` を呼んでから手放す。
- ロスト・駆動・ロストの順は `offscreen_target_request` を使い、`create_offscreen_target` と同じ。handle の欄は信じず、表から引いた値だけを使う。
- 表の錠は、描画先の事実とテクスチャの複製を取り出す間だけ取る。Metal の呼び出しの間は、描画先の表も記録先の表も握らない。

### 記録先の表

- `MetalDevice::render_encoders`（`TargetTable<RenderRecording>`）。識別子は 1 から払い出し、使い回さない。
- `RenderRecording` は command buffer・render encoder・作った時点の色のテクスチャ・深度のテクスチャ（`create_render_encoder` では `None`）・depth-stencil 状態を持つ。
- 記録先の作成が成功したときは、`commit` も `endEncoding` も呼ばない。単体試験のビルドの `submit_render` は、記録先を表から取り除いて `endEncoding` を呼ぶ（製品のビルドは次の節）。device の `Drop` は、表に残る render encoder に `endEncoding` を呼んでから手放す。

### 捨てた記録先

- 投入せずに捨てた記録先は、その場では閉じない。`RenderEncoder` の `Drop` の hook（`DiscardedRenderEncoders`）は、識別子を一覧に控えるだけで、表にも Metal の物にも触らない。記録先は別のスレッドや device の破棄の後に捨ててもよい。
- `close_discarded_render_encoders` が、控えた識別子の項目を表から外し、錠を全部放してから `endEncoding` を呼び、項目を落とす。
- 呼ぶのは次の所。どれかが呼ばれるまで、捨てた記録先は表に残る。残ったまま device を破棄すると `Drop` が閉じる。

| 所 | 口 |
| -- | -- |
| `new_render_recording` の先頭 | `create_render_encoder`・`create_render_encoder_with_depth`（描画先の照らしを通ったとき） |
| `release_finished` の先頭 | `allocate`・`submit`・`submit_many`・`poll`・`poll_ex`・`wait_blocking` と、単体試験のビルドの `submit_render` |
| `commit_records` の、錠を取る前 | `submit`・`submit_many` |
| `fill_zero_on_gpu` の、`commandBuffer()` より前 | `GpuOnly` の `allocate_placed` |
| 製品のビルドの `submit_render` | 渡された記録先を捨て、控えた分を閉じてから `Unsupported` を返す |

- `submit_render` が表から取り除いた記録先は、もう 1 度閉じない（識別子は表に無く、使い回さない）。

### 開いておける数

- 1 つの device で同時に開いておける記録先は 32 個（`MAX_OPEN_RENDER_ENCODERS`）。`create_render_encoder`・`create_render_encoder_with_depth` の合計で数える。
- `check_render_encoder_room` が、捨てた記録先を閉じた後、Metal の物を作る前に、記録先の表の項目を数える。拒否の値を持つ記録先と、`submit_render` に渡した記録先は、表に無いので数えない。
- 上限に達しているときの作成は、待たずに `CapacityExceeded`（`op` は呼んだ口の名前）を持つ記録先を返す。表・識別子・開いている記録先は変わらず、確保と計算の投入は続けて使える。
- その記録先への `draw`・`draw_ex` は同じ `CapacityExceeded` を返す。`submit_render` は、単体試験のビルドでは同じ値を、製品のビルドでは `Unsupported` を返す。
- 開いている記録先を捨てるか `submit_render` に渡すと、その数だけまた作れる。

### 描画パスの設定

- 色の添え物 0 は、テクスチャ・読み込み `Clear`・保存 `Store`・消去の色 `DEFAULT_CLEAR_COLOR`（各成分 `f64::from`）。
- 色の添え物は `color_attachment_zero` で取る。`unsafe` はこの 1 ブロックだけで、`// SAFETY:` に番号 0 が範囲に入る根拠を書く。
- `graphics` の転送に objc2-metal の header の feature `MTLRenderPass`・`MTLRenderCommandEncoder`・`MTLDepthStencil` を足している。

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib backend_metal
```

| 試験 | 内容 |
| ---- | ---- |
| `backend_metal_no_recording` | 描画の記録の語を禁じ、render encoder の語・`endEncoding` を決まった行と関数に固定し、header の feature の集合と `// SAFETY:` の数を固定する |
| `backend_metal_unsafe_count` | `unsafe` のブロックの数 |
| `try_insert_exhaustion_returns_the_resource_and_leaves_the_table_unchanged` | 識別子が尽きたとき、表を変えず資源を返す |
| `discarded_encoders_are_closed_once_at_the_next_call` | 捨てた記録先は次の `close_in` まで表にあり、捨てた順に 1 回だけ、錠の外で閉じる。開いている記録先は表から外さず、識別子は使い回さない |
| `encoders_taken_by_a_submission_are_not_closed_again` | 表から取り除いた後に捨てた記録先は、もう 1 度閉じない |
| `an_encoder_discarded_while_closing_waits_for_the_next_call` | 閉じる間に捨てた記録先は、次の呼び出しで閉じる |
| `an_encoder_can_outlive_the_table` | 表を先に手放しても、記録先を捨てられる |
| `backend_metal_discarded_recordings_are_closed_before_each_command_buffer` | `commandBuffer()` を呼ぶ 3 か所より前と、`release_finished` の先頭で閉じる（字句の検査） |
| `open_encoders_are_limited_to_thirty_two` | 32 個まで入り、33 個目は `CapacityExceeded` で表も次の識別子も変わらない。取り除くか、捨てて閉じると、また入る |
| `backend_metal_open_recordings_are_counted_before_anything_is_created` | 捨てた記録先を閉じる、数を照らす、Metal の物を作る、の順と、表に入れる所が 1 か所であること（字句の検査） |

## `create_render_encoder_with_depth`

色と深度の描画先と消去の色 `clear_color` を受けて記録先を作る。記録先の表と `Drop` は `create_render_encoder` と共有する。この節は、公開の試験が確かめている範囲だけを書く。

### 照らす順と返す値

| 順 | 場合 | 返す記録先 |
| -- | ---- | ---------- |
| 1 | 自 device がロスト | `DeviceLost { generation }` を持つ記録先 |
| 2 | 色・深度いずれかの handle の device の識別子が違う | `DeviceMismatch` を持つ記録先 |
| 3 | 色、深度の順に表を引いて、表に無い | `InvalidArgument`（文に操作の名前と `color` または `depth`）を持つ記録先 |
| 4 | 組の照らし `check_color_and_depth_targets` に当たる | `InvalidArgument`（文に操作の名前と原因）を持つ記録先 |
| 5 | 深度の設定を持たない、比較関数を写せない | `InvalidArgument` または `Unsupported` を持つ記録先 |
| 6 | 開いている記録先が 32 個ある（上の「開いておける数」） | `CapacityExceeded { op: "create_render_encoder_with_depth", backend: Metal, capacity: 32 }` を持つ記録先 |
| 7 | depth-stencil 状態・command buffer・render encoder の作成が `None`、識別子が尽きた | `BackendFailure` を持つ記録先 |
| 8 | 成功 | 拒否の値を持たない記録先 |

- 1〜7 は記録先の識別子が 0 で、記録先の表にも描画先の表にも項目を足さない。

### 描画パスの設定

- 色の添え物 0 の消去の色は引数 `clear_color` を `clear_color_f64` で広げた値。読み込み `Clear`・保存 `Store`。
- 深度の添え物は読み込み `Clear`・保存 `Store`・消去の深度は `clear_value` を `f64::from` で広げた値。
- depth-stencil 状態の比較関数は描画先の `DepthConfig` から写し、書き込みの許可も同じ。状態は encoder の作成の後に設定する。
- 作る順は、開いている数の照らしの後に、描画パスの記述子、depth-stencil 状態、command buffer、render encoder、記録先の表への登録。

### 確かめている範囲

- `backend_metal_no_recording` は、`setDepthStencilState` が `new_render_recording` の 1 行だけにあることを固定する（字句の検査）。
- `backend_metal_unsafe_count` は、`unsafe` の数が変わらないことを確かめる。
- 描画パスの設定と拒否の値は、次の節の device の要る試験が確かめる。

## device の要る試験

`#[cfg(test)]` の下にだけある読み出しの口 `MetalDevice::recorded_encoder` と、`RenderRecording` の欄 `descriptor` を使う。製品のビルドには無い。
module は `backend_metal::render_encoder_device_tests`。

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_encoder_device_tests -- --ignored
```

| 試験（すべて `#[ignore]`） | 内容 |
| ---- | ---- |
| `create_render_encoder_has_the_fixed_clear_color` | 512x512 の色の描画先から作った記録先の大きさ・形式・`DEFAULT_CLEAR_COLOR`・`Clear`・`Store`・深度なし |
| `create_render_encoder_with_depth_passes_the_clear_color_and_depth_value` | 消去の深度 2 通り、比較関数 3 通り、書き込みの許可 2 通りで、消去の色と深度の消去の値・形式・動作 |
| `create_render_encoder_with_depth_accepts_a_non_default_clear_color` | 3 つの消去の色が読み出しにそのまま出る |
| `lost_and_foreign_device_are_rejected_without_touching_the_tables` | 別の device の描画先の `DeviceMismatch`、ロストの後の `DeviceLost`。識別子 0・表は不変 |
| `unknown_and_mismatched_targets_are_rejected_with_the_operation_name` | 破棄した描画先・表に無い識別子・組の拒否が `InvalidArgument` で操作の名前を含み、表は不変。その後の作成は通る |
| `identifiers_count_up_and_rejections_do_not_skip` | 成功は 1・2・3 と進み、拒否の値は 0 で識別子を飛ばさない |
| `dropping_the_device_with_open_recordings_is_safe` | 開いている記録先と捨てた記録先を表に残して device を破棄し、その後に記録先を捨てても落ちない |
| `discarded_recordings_leave_the_table_at_the_next_call` | 捨てた記録先は `allocate`・`submit`・`submit_many`・`poll`・`poll_ex`・`submit_render`・`create_render_encoder` のどれでも表から消え、開いている記録先は残る |
| `creating_and_submitting_return_after_many_discards` | 記録先を 200 個作っては捨てても、次の作成と計算の投入が戻る（別のスレッドで流し、60 秒を上限にする） |
| `the_thirty_third_open_recording_is_refused_until_one_is_closed` | 32 個まで作れ、33 個目は 2 つの口とも `CapacityExceeded` で、表は変わらない。確保と計算の投入は戻り、1 つ捨てるか投入するとまた作れる（別のスレッドで流し、60 秒を上限にする） |
| `submit_render_completes_on_a_created_recording` | 単体試験のビルドでは `submit_render` が投入の印を返し、`poll` が完了になる |
