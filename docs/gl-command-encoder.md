# GL の背後実装の記録先と命令の列（TASK-2686）

GL の背後実装が、記録先（`CommandEncoder`）ごとに命令の列を持つ部品の所在と、模擬で確かめた動きを置く。
対応は TASK-2686（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 記録中の表 | `crates/contract/src/backend_gl/encoder.rs` の `OpenEncoders`。記録先の識別子ごとに命令の列を持つ。子モジュールは非公開で、`#![forbid(unsafe_code)]` | 同ファイル |
| 命令 | 同じファイルの `Command`。束縛の組の資源を束縛する `Bind`（[gl-bind-group](gl-bind-group.md)）、問合せの `BeginQuery`・`EndQuery`・`WriteTimestamp`・`ResolveQuerySet`（[gl-query-set](gl-query-set.md)）、バッファのコピーの `CopyBuffer` と 0 で埋める `ClearBuffer`（[gl-buffer-transfer](gl-buffer-transfer.md)）、バッファからテクスチャへのコピーの `CopyBufferToTexture`（[gl-buffer-to-texture](gl-buffer-to-texture.md)）、用途の遷移の `BufferBarrier`・`TextureBarrier`（[gl-transition](gl-transition.md)）、直接と間接の dispatch の `Dispatch`・`DispatchIndirect` と使ったことだけを残す `Use`（[gl-pipeline-input](gl-pipeline-input.md)）と、試験のビルドにだけ在る `Numbered`・`BindBuffer`。`Command::used` が、使う物（`Used`）を答える | 同ファイル |
| 記録先を作る所 | `crates/contract/src/backend_gl/device.rs` の `create_encoder`。device（[gl-device](gl-device.md)）が表を 1 つ持つ | 同ファイル |
| 列を取り出す所 | `OpenEncoders::finish`。呼ぶのは投入（[gl-submit](gl-submit.md)）と試験だけ | `grep -rn 'encoders.finish' crates/contract/src/backend_gl` |
| GL の呼び出し | 無い。`encoder.rs` は `Current`（[gl-backend-skeleton](gl-backend-skeleton.md)）を受け取らない | 同ファイルの `use` と署名 |
| 試験 | `backend_gl::encoder::tests` と `backend_gl::device::tests` | 下のコマンド |

## 動き

| 操作 | 動き | 試験 |
| ---- | ---- | ---- |
| 始める（`begin`） | 空の命令の列を表に入れる | `encoder` の `a_finished_recording_returns_its_commands_in_order` |
| 記録する（`record`） | 列の末尾に命令を足す。表に無い識別子は `InvalidArgument` | 同上・`a_closed_recording_is_gone_and_the_others_stay` |
| 列を見て記録する（`record_with`） | 列を渡した関数が返した命令を、末尾に足す。関数がエラーを返せば何も足さず、表に無い識別子では関数を呼ばずに `InvalidArgument` | `device::query_sets` の `one_occlusion_query_is_open_at_a_time_in_a_recording`・`a_query_the_set_does_not_hold_is_not_recorded` |
| まとめて記録する（`record_all`） | 列の末尾に命令を順に足す。間にほかの命令は入らない。表に無い識別子では `InvalidArgument` | `device::bind_groups` の `a_set_group_is_recorded_at_the_slots_of_the_pipeline_layout`・`a_group_is_set_only_where_the_pipeline_layout_has_its_layout` |
| 終える（`finish`） | 渡した識別子の順に列を取り出し、表から外す | `a_finished_recording_returns_its_commands_in_order`・`a_finished_recording_takes_no_more_commands` |
| 終えられない | 表に無い識別子か、同じ識別子が 2 回あれば `InvalidArgument`。どの列も表に残る | `a_rejected_finish_ends_no_recording` |
| 破棄する（`close`） | その識別子の列だけを消す。表に無ければ何もしない | `a_closed_recording_is_gone_and_the_others_stay` |
| 記録中の数（`count`） | 記録先を作ると増え、`CommandEncoder` を落とすか `submit` に渡すと減る | `device` の `encoders_are_counted_until_dropped_and_call_no_gl_function` |
| ほかの device の記録先 | 記録も取り出しもできない | 同上 |
| device より後に落とす記録先 | 表は記録先と共有しているので、列を消せる | `device` の `an_encoder_may_outlive_its_device` |

作る・記録する・落とすの間に GL の関数を呼ばないことは、`device` の 2 つの試験が、模擬の GL の呼び出しの列が空なことで照らす。

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::encoder` と、同じ組の `--lib backend_gl::device`。

試験は模擬の口だけを使う。本物の GL の context での結果は、この頁に無い。

## 完了の条件の確かめ（TASK-2686 の 2/2）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `3f7678ff7ca2dd502975e09397a7ac34b1d7b77d`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/2 の squash と PR | `git merge-base --is-ancestor 3f7678ff <時点のコミット>` | `3f7678ff`（#23217）。終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 218 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | 「動き」の節の試験（手元） | 2 の出力と、同じ節のコマンド 2 本の出力にある試験の名前との照らし | 表の 6 個がすべてあり、ok。2 本はどちらも終了コード 0（`backend_gl::encoder` は 4 passed、`backend_gl::device` は 17 passed。0 failed） |
| 4 | main の push の CI | `gh run view 51977398193` と `git merge-base --is-ancestor 3f7678ff ee6fcf985e5032e6b9ad5365e01747302d85d875` | run `51977398193`（headSha `ee6fcf985e5032e6b9ad5365e01747302d85d875`）は completed / success。祖先の確かめは終了コード 0 |

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
- [gl-submit](gl-submit.md)
- [compute-encoder-lifetime-check](compute-encoder-lifetime-check.md)
