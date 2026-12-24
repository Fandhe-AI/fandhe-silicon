# 行列積の性能の run（TASK-1065）

記録の正は private spec 側の TASK-1065（ポインタのみ）。

## 所在

| 対象 | 場所 |
| ---- | ---- |
| 1 セルの枠 | `crates/core/src/parity/gemm_perf.rs`（feature `test-support` の裏） |
| 試験 | `crates/core/tests/parity_gemm_perf.rs` |

## 1 セルの枠

`run_perf_selected_from_env`（名前から値を引く関数を渡す形は `run_perf_selected_from_lookup`）は、環境変数で選ばれた 1 セルを 1 プロセスで 1 回だけ流す。
腕は関数として渡し、セル・binary16 の入力・投入の回数を受けて `PerfSeries`（時間は ns の整数）を返す。枠は device に触れず、時計を持たない。

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| 未設定なら腕を呼ばない | `unselected_does_not_call_arm` |
| 不正な識別名は拒み、値をエラーに出さない | `invalid_selection_does_not_echo_value` |
| 受けるのは `g1`・`g2`・`g5`・`g7` の `f16acc` の 20 セル | `only_the_twenty_cells_are_accepted` |
| debug のビルドは断る | `debug_build_is_rejected` |
| 検証レイヤーの環境変数は未設定か `0` に限る | `validation_layer_must_be_off` |
| 回数は厳格に読み、合計は `MAX_PERF_SUBMISSIONS` まで | `counts_are_parsed_strictly` |
| パスは絶対パスに限り、結果のパスに何か在れば断る | `relative_paths_are_rejected`・`existing_output_is_not_overwritten` |
| 参照は長さ、sha256 の順に照らす | `reference_length_is_checked_before_digest`・`reference_digest_mismatch_is_rejected` |
| 読めない参照は `ReferenceUnreadable` | `unreadable_reference_is_rejected` |
| 2 つの検査に落ちる指定は、「検査の順」の先のエラーを返す | `earlier_check_wins` |
| 腕のエラーと戻り値の形の違いは、ファイルを書かずに返す | `arm_error_is_propagated_and_no_file_is_written`・`submission_count_must_match`・`mixed_gpu_times_are_rejected`・`wrong_output_length_is_rejected` |
| 腕の実行中に結果のパスに作られたファイルは上書きせず、`WriteFailed` を返す | `file_created_while_arm_runs_is_not_overwritten` |
| `T1` の外れはエラーにせず、件数を書く | `perturbed_output_is_reported_not_rejected` |
| 結果は 1 行の JSON で、キーの順は固定。device の名前は字と長さを検査する | `json_line_has_the_fixed_keys_in_order` |
| 同じプロセスの 2 度目は拒む | `second_run_in_process_is_rejected` |

## 環境変数

| 定数 | 変数 | 値 |
| ---- | ---- | -- |
| `PERF_CELL_ENV` | `FANDHE_SILICON_GEMM_PERF_CELL` | セルの識別名 |
| `PERF_COUNTS_ENV` | `FANDHE_SILICON_GEMM_PERF_COUNTS` | `<cold>,<warmup>,<measured>` |
| `PERF_REFERENCE_ENV` | `FANDHE_SILICON_GEMM_PERF_REFERENCE` | 参照のファイル（リトルエンディアンの f32、行優先の M×N）の絶対パス |
| `PERF_REFERENCE_SHA256_ENV` | `FANDHE_SILICON_GEMM_PERF_REFERENCE_SHA256` | 参照の sha256（64 桁の小文字の 16 進） |
| `PERF_OUTPUT_ENV` | `FANDHE_SILICON_GEMM_PERF_OUTPUT` | 結果を書く新しいファイルの絶対パス |

## 検査の順

前の検査で落ちたら、後には進まない。

1. セルの選択（`NotSelected`・`InvalidSelection`）
2. 同じプロセスの 2 度目（`AlreadyRanInProcess`）
3. 受けるセルか（`UnsupportedCell`）
4. ビルドの種類（`DebugBuild`）
5. 検証レイヤーの環境変数（`ValidationLayerEnabled`）
6. 回数（`InvalidCounts`）
7. 参照と結果のパス（`InvalidPath`・`OutputExists`）
8. 参照の読み込み（`ReferenceUnreadable`・`ReferenceLength`・`ReferenceDigest`）
9. 入力の生成と sha256
10. 腕の呼び出し（1 回）
11. 戻り値の形（`SubmissionCount`・`GpuTimeMixed`・`OutputLength`・`DeviceName`）
12. 参照との比べ
13. 新しいファイルへの 1 行の書き出しと同期（`WriteFailed`）

書き出しに失敗したファイルは残りうる。`Ok` が返ったときだけ結果として扱う。
検査と書き出しの間に親のディレクトリを差し替えられることは、枠は防がない。

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features test-support --test parity_gemm_perf
```
