# Metal の背後実装の描画の投入（TASK-845）の所在と本リポの現状

Metal の背後実装の `submit_render` について、本リポのコードと試験で観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
関連の頁は [metal-render-draw](./metal-render-draw.md)・[metal-render-encoder](./metal-render-encoder.md)・[metal-render-pipeline](./metal-render-pipeline.md)・[metal-offscreen-target](./metal-offscreen-target.md)。

## 記録の所在

private spec 側の記録に従う（TASK-845。ポインタのみ）。

## 所在

実装は `crates/contract/src/backend_metal.rs`。名前は `git grep -n '<名前>' -- crates/contract` で引く。

| 項目 | 名前 |
| ---- | ---- |
| 口 | `MetalDevice` の `GraphicsOps::submit_render` |
| 門 | `RENDER_EXECUTION_ENABLED` |
| 受け付けの順の部品 | `render_submit_request`（中で `offscreen_target_request` を通す） |
| 照らしの部品 | `check_render_buffers`・`check_render_targets`・`reject_wait` |
| 本体 | `take_render_recording`・`commit_render`・`commit_render_inner` |
| 記録が持つ使用の一覧 | `RenderRecording` の `used_buffers`（識別子と世代）・`used_targets`（色と、あれば深度の識別子） |
| 描画先の手放しの遅延 | `TargetTable::destroy`・`TargetTable::take_finished`・`TargetEntry` の `in_flight`・`destroy_offscreen_target`・`release_finished` |

## 製品のビルドの動き（門）

`RENDER_EXECUTION_ENABLED` は `cfg!(test)`。製品のビルドの `submit_render` は、記録先も表も照らさず、渡された記録先を捨てて閉じ（[metal-render-encoder](./metal-render-encoder.md) の「捨てた記録先」）、`Unsupported { op: "submit_render", backend: Metal }` を返す。
先へ進むのは、この crate の単体試験のビルドだけ。頂点シェーダーが触る範囲は基盤が保証しない。単体試験が走らせるのは、試験の中の固定のシェーダー。

## 照らす順と拒む値

単体試験のビルドの順。当たった段で止まる。

| 順 | 照らし | 値 |
| -- | ------ | -- |
| 1 | ロスト、駆動と `release_finished`、もう 1 度ロスト | `DeviceLost`（記録は取り除かず、捨てた記録先になる） |
| 2 | 記録先の device の識別子 | `DeviceMismatch` |
| 3 | 記録先が持つ拒否の値 | その値の複製 |
| 4 | 記録先を表から取り除いて `endEncoding`。表に無ければ拒む | `InvalidArgument`（`submit_render: RenderEncoder is not in this device's table`） |
| 5 | `wait` が空でない | `Unsupported { op: "submit_render", .. }` |
| 6 | 使ったバッファが生きている（表にある・表の世代・今の世代） | `InvalidArgument`（`submit_render: a recorded buffer was freed before submit`） |
| 7 | 使う描画先が表にある | `InvalidArgument`（`submit_render: a recorded render target was destroyed before submit`） |
| 8 | 使うバッファを台帳に照らす（`ResolveLedger::check_submission`） | `InvalidArgument` |
| 9 | `download_async`・`download_blocking` の読み戻しの待ち | `InvalidArgument`（`buffer has a read-back waiting for its submissions`） |
| 10 | 投入済みの表の回収で見つけたロスト | `check_not_lost` の `Err`（`Err` でなければ `BackendFailure`） |
| 11 | 通し番号が尽きた | `BackendFailure` |
| 12 | `fault-injection` の門が仕込まれている | `Unsupported { op: "submit_render", .. }`（仕込みは残る） |

- 終わっていない CPU の解決が使うバッファに残るときは、錠の外で待って 6 からやり直す（照らす位置は 9 と 10 の間）
- 4 で取り除いた記録は、後の段で拒んでも表へ戻さない
- 1〜3 で拒んだ自 device の記録先は、表に残っていれば、捨てた記録先として次の口で閉じる
- 拒んだときは command buffer を確定せず、通し番号も登録も進めない

## 錠の順と確定

- 錠の順は、バッファの表 → 描画先の表 → 投入済みの表 → 門（`fault-injection`）→ `commit_hold`。読み戻しの待ちの表の錠は、9 の照らしの間だけ取る
- バッファの表の錠は 6 から、描画先の表の錠は 7 から、どちらも確定まで放さない
- 通ったら、投入済みの表への登録、使った各バッファと各描画先の `in_flight` への登録、確定の順に行い、`SubmitToken` を返す

## 描画先の手放し

- 使う投入が終わっていない描画先を `destroy_offscreen_target` すると、表からは消え、テクスチャの手放しは終わった後の `release_finished` まで遅れる
- 使う投入が終わっていれば、その場で手放す
- 別の device の handle と、表に無い識別子は何もしない
- `pending_release_count` はバッファの数で、手放しを遅らせた描画先を数えない

## 試験の一覧と件数

| 場所 | 件数 | `cfg` / feature | device |
| ---- | ---- | --------------- | ------ |
| `render_submit_check_tests` | 9（`ignore` 0） | `graphics` | 触らない |
| `offscreen_target_tests` のうち `destroy_returns_an_unused_resource_at_once`・`destroy_holds_a_resource_in_use_until_its_submissions_finish`・`destroy_of_a_missing_id_does_nothing_and_ids_are_not_reused` | 3 | `graphics` | 触らない |
| `tests/backend_metal_no_recording.rs` の `backend_metal_render_execution_gate_stays_closed_outside_unit_tests`・`backend_metal_render_submission_is_registered_before_the_commit` | 2 | なし（ソースの字句を照らす） | 触らない |
| `render_submit_device_tests` | 20（全部 `ignore`。うち 3 本は `faults` の中で `fault-injection` も要る。同じ module の `target_copies` の 12 本と `pixels` の 9 本と、`test-support` も要る `color_formats` は、この数に入れない） | macOS・`graphics`・`native-blocking-wait` | 要る |
| `render_encoder_device_tests::submit_render_completes_on_a_created_recording`・`render_draw_device_tests::submit_render_completes_after_draws` | 2（`ignore`） | macOS・`graphics` | 要る |
| `tests/backend_metal_render_draw.rs` の `submit_render_returns_unsupported_after_draws`・`refused_and_discarded_recordings_leave_room_for_new_ones`・`a_recording_over_the_open_limit_refuses_draws_and_leaves_the_device_usable`（製品のビルドの動き） | 3（`ignore`） | macOS・`backend-metal`・`graphics`・`fault-injection` | 要る |

### `render_submit_device_tests` の 20 本（`target_copies`・`pixels`・`color_formats` を除く）

同じ module の `target_copies` の 12 本は [metal-target-copy](metal-target-copy.md) にある。

| 試験 | 照らすこと |
| ---- | ---------- |
| `each_recording_completes_through_poll_on_complete_and_wait_blocking` | `Recording` の 3 値と `Waiting` の 3 値の 9 通りが完了し、command buffer はどれも `Completed` で `error` を持たない |
| `a_buffer_freed_after_recording_is_refused` | `draw` を 2 回記録してどちらか一方の頂点バッファを `free` すると `a recorded buffer was freed before submit`。続く新しい記録先の投入は完了する |
| `a_freed_buffer_is_refused_even_after_its_allocation_is_reused` | `free` の後の `allocate` が同じ枠を使っても、同じ `InvalidArgument` |
| `a_target_destroyed_after_recording_is_refused` | 色だけの記録先の色、深度つきの記録先の色、同じく深度を `destroy_offscreen_target` すると `a recorded render target was destroyed before submit` |
| `a_non_empty_wait_is_refused_and_drops_the_recording` | 空でない `wait` は `Unsupported` で、記録先は表に残らない |
| `foreign_rejected_and_unknown_recordings_are_refused` | 別の device の記録先、拒否の値を持つ記録先、表に無い記録先の拒否 |
| `a_buffer_with_a_waiting_read_is_refused` | `download_async` の結果が届く前のバッファを使う 2 つ目の記録先は `InvalidArgument`。届いた後の記録先は投入できる |
| `a_buffer_of_a_held_submission_rejects_uploads_until_completion` | `hold_commits` で終わらせない間の `upload` は `buffer is in use by an unfinished submission`。待ちの後の `upload` は `Ok` |
| `a_buffer_freed_during_a_held_submission_is_not_reused_until_completion` | `hold_commits` の間の `free` で `test_pending_release_count` が 1 になり、次の `allocate` は別の枠を使う。完了の後の `poll` で 0 になり、`allocate` が元の枠を使う |
| `a_target_destroyed_during_a_held_submission_is_kept_until_completion` | 投入の間に破棄した色の描画先は、表から消え、テクスチャは完了の後まで手放されない |
| `a_depth_target_destroyed_during_a_held_submission_is_kept_until_completion` | 同じことを深度の描画先で照らす |
| `recordings_sharing_a_target_and_a_buffer_complete_in_reverse_order` | 描画先と頂点バッファが同じ 2 つの記録先を後に作った方から投入し、各 `submit_render` の後に compute の `submit` を 1 回行う。4 つの印の `sequence` は 1 ずつ増え、どれも `Complete` |
| `recordings_made_after_a_loss_return_device_lost_on_draw_and_submit` | 模擬のロストの後に作った記録先（色だけと深度つき）への `draw`・`draw_ex`・`submit_render` は `DeviceLost` で、投入の件数は変わらない |
| `a_consumed_recording_id_is_refused_by_draw_and_submit` | 投入で消費した記録先と同じ識別子の `draw`・`draw_ex`・`submit_render` は `InvalidArgument` で、投入の件数・確保の回数・表の件数は変わらない。開いている別の記録先は投入でき、次の投入も完了する |
| `recordings_discarded_after_a_loss_leave_the_table_at_the_next_poll` | ロストの前に開いた記録先（深度なし・深度あり）をロストの後に捨てると、次の `poll`・`poll_ex` の 1 回で表から消える |
| `a_recording_api_failure_is_kept_by_the_encoder` | 記録先を作る呼び出し（`newDepthStencilStateWithDescriptor`・`commandBuffer`・`renderCommandEncoderWithDescriptor`）の失敗を深度の有無の 5 組で差し込むと、記録先は `BackendFailure` を持ち、`draw`・`draw_ex`・`submit_render` が同じ値を返す。表・開いている別の記録先・投入の件数は変わらず、続く作成・描画・投入は完了する |
| `a_recording_api_failure_releases_what_it_made` | 同じ 5 組を 100 回ずつ失敗させても、描画先のテクスチャの参照の数は戻り、表に項目は増えず、次の投入は完了する |
| `faults::a_simulated_loss_refuses_the_submission` | 模擬のロストの後は `DeviceLost` で、記録は表に残る |
| `faults::an_injected_failure_reaches_the_completion` | 差し込んだ失敗が完了の待ちに返り、次の投入は完了する |
| `faults::an_armed_gate_refuses_the_submission_and_stays_armed` | 門の仕込みがあると `Unsupported` で、仕込みは残り、次の計算の投入が待たされる |

### 画素の試験（`render_submit_device_tests::pixels`）

描いた投入の後の描画先を [描画先からバッファへの写し](metal-target-copy.md) で読み、画素の値を照らす（TASK-843）。どれも `ignore` で、Metal の device が要る。`draw`・`draw_ex` の画素の 3 本は TASK-844、深度の設定の 2 本は TASK-379。

| 試験 | 照らすこと |
| ---- | ---------- |
| `draw_ex_leaves_unpainted_pixels_at_the_default_clear_color` | 512×512 の `create_render_encoder` の記録先へ `draw_ex`（定数なし）で三角形を描くと、内は白、外は `(5, 5, 8, 255)` |
| `a_depth_recording_uses_the_clear_color_and_a_far_depth_clear` | `create_render_encoder_with_depth` の記録先の外の画素は、引数の色。深度の消去の値 1.0 と `Less` で、深度 0.999 の三角形は塗られ、後に描く 0.9995 の三角形は塗られない |
| `each_depth_compare_paints_only_the_draws_that_pass` | 1280×720 の深度つきの描画先で、`Less`・`LessEqual`・`Always` と書き込みの有無の 6 通り、深度の消去の値 0.5・0.25。消去の値より手前・等しい・奥の三角形を 1 回描くと、`Less` は手前だけ、`LessEqual` は手前と等しいもの、`Always` は 3 つとも塗られる |
| `a_depth_write_decides_whether_a_later_draw_is_visible` | 同じ 6 通りと消去の値で、消去の色の三角形の後に、その奥で消去の値より手前の白い三角形を描く。`Less`・`LessEqual` は書き込みがなければ塗られ、あれば塗られない。`Always` はどちらも塗られる |
| `unpainted_pixels_take_a_non_default_clear_color` | 既定と違う 3 つの `clear_color` で、外の画素が指定の色 |
| `draw_paints_the_same_pixels_as_draw_ex_without_constants` | `draw` と、定数なしの `draw_ex` が、同じ画素になる |
| `draw_ex_places_the_triangle_with_the_matrix_constant` | slot 1 の 4×4 の行列を掛けた三角形が、掛けた後の位置に塗られる。深度の描画先を持つ記録先でも同じ |
| `each_draw_ex_uses_the_constant_given_at_its_call` | 1 つの記録先の 2 回の `draw_ex` が、それぞれ呼んだ時点の行列の位置に塗る |
| `drawn_pixels_start_at_a_nonzero_destination_offset` | 512×512 と 1280×720 の描画先を `dst_offset` 4・256・257 へ写すと、画素が `dst_offset` から並んで期待と合い、範囲の前後は変わらない |

期待の画素は、device に触らない `render_pixel_expectation` が求める（単体試験 8 本。`ignore` なし）。

- 画素の中心が三角形の辺から 1/16 画素より近い画素は照らさない
- 色は 255 倍して丸めた値と一致させる。255 倍の端数が 1/2 に近い成分は使わない
- `Always` では、深度の書き込みの有無は色の画素に現れないので、深度の設定の 2 本はこの 2 通りを見分けない

## 確かめ方

device に触らない確かめ。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_submit_check_tests
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_pixel_expectation
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib offscreen_target_tests
cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count
make darwin-clippy
```

`offscreen_target_tests` は、上の表の 3 本のほかの試験も一緒に走る。

Metal の device のある環境での流し方。下の確かめでは流していない。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics,native-blocking-wait,fault-injection --lib render_submit_device_tests -- --ignored --nocapture --test-threads=1
```

このコマンドは、`target_copies` の 12 本と `pixels` の 9 本も一緒に流す（合わせて 41 本）。`test-support` を含まないので、`color_formats`（TASK-849）は流さない。`color_formats` を流すコマンドは [metal-color-format](./metal-color-format.md) にある。

## 確かめ（4/4）

時点のコミットは `48a00c65`。3 つの段の PR と squash は次のとおり。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/4 | #22936 | `ff501b20` |
| 2/4 | #22951 | `689ef193` |
| 3/4 | #22983 | `2c3d662c` |

### 件数

`#[test]` と `#[ignore` の属性の行を、3/4 の squash の module の範囲で数える（bash）。

```text
$ f=crates/contract/src/backend_metal.rs
$ for m in render_submit_device_tests render_submit_check_tests; do git show "2c3d662c:$f" | awk -v m="$m" '$0 ~ "^ *mod " m " \\{" {match($0, /^ */); end = substr($0, 1, RLENGTH) "}"; on = 1} on {print} on && $0 == end {exit}' | awk -v m="$m" '/^ *#\[test\]/ {t++} /^ *#\[ignore/ {i++} END {print m, "test=" t+0, "ignore=" i+0}'; done
render_submit_device_tests test=15 ignore=15
render_submit_check_tests test=8 ignore=0
```

### device に触らない試験

「確かめ方」の `cargo test` のうち、`render_submit_check_tests`・`offscreen_target_tests`・`--test backend_metal_no_recording --test backend_metal_unsafe_count` の 3 つの `test result:` の行（順に `render_submit_check_tests`・`offscreen_target_tests`・`backend_metal_no_recording`・`backend_metal_unsafe_count`）。

```text
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 633 filtered out; finished in 0.00s
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 623 filtered out; finished in 0.01s
test result: ok. 27 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.13s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.54s
```

`make check`・`make verify`・`make darwin-clippy`・`make deny`・`make deps-check`・`make build-profiles`・`make profile-test-count-check`・`make public-api-check`・`make public-api-sdk-check`・`make wasm-verify` はどれも終了コード 0。
Metal の device の要る試験は流していない。

### unsafe と依存の差

コメントの行を除く、`unsafe` を含む増減の行の数。続けて出る依存の差（`git diff --stat`）は、3 つとも空。

```text
$ for c in ff501b20 689ef193 2c3d662c; do echo "$c unsafe=$(git diff -U0 "$c^" "$c" -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -vE '^[-+] *//' | grep -c unsafe)"; git diff --stat "$c^" "$c" -- Cargo.lock deps-approved.toml crates/core crates/contract/Cargo.toml; done
ff501b20 unsafe=0
689ef193 unsafe=0
2c3d662c unsafe=0
```

### main の push の CI

run `51517320635`（headSha `e9013286`。`2c3d662c` を祖先に持つ）の結論は `success`。ジョブの結論は次のとおり。

| ジョブ | 結論 |
| ------ | ---- |
| `make verify + build-profiles (macos-latest)` | `success` |
| `make verify (fmt + clippy + test)` | `success` |
| `make check (editorconfig-checker + shellcheck)` | `success` |
| `make deny (cargo-deny)` | `success` |
| `wasm32 build + size + node (ubuntu-24.04-arm)` | `success` |
| `hook script tests (ubuntu-latest)` | `success` |
| `hook script tests (macos-latest)` | `success` |
| `ci-complete` | `success` |
| `PR title (Conventional Commits)` | `skipped` |
