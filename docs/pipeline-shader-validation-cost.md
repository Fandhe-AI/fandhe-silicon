# シェーダーの検証の有無の時間の測定（TASK-1571）

シェーダーの検証（[pipeline-shader-validation](pipeline-shader-validation.md)）の有無で、Metal の GPU の時間とパイプラインを作る時間を比べる試験と、結果を run の記録にして比べる道具の所在と、流し方・書式。
記録の正は private spec 側の TASK-1571（ポインタのみ）。測った値は本リポに置かない。

## 所在

| 対象 | 場所 |
| ---- | ---- |
| device の要る試験 | `crates/contract/src/backend_metal/imp/pipeline_validation_cost.rs` |
| 流す順・カーネルと CPU の参照・指定の読み・結果の 1 行の書式 | `crates/contract/src/backend_metal/validation_cost.rs` |
| 子プロセスの枠 | `crates/contract/src/backend_metal/validation_child.rs` |
| 結果の 1 行の見本（値は作り物） | [validation-cost-line.example.json](validation-cost-line.example.json) |
| 受ける device の名前と断る名前の例（書く側と読む側の試験が照らす） | [validation-cost-device-names.example.txt](validation-cost-device-names.example.txt) |
| 行の読み・記録・比べの道具 | `measure/crates/validation-cost/`（package `measure-validation-cost`、bin `validation-cost`） |
| 同じく試験 | `measure/crates/validation-cost/tests/` |

## 測る組

投入するのは、確保した範囲の中だけを触る正しいカーネルだけ。1 つの組（カーネル・腕・run）を、子プロセス 1 つで測る。

| カーネル | 語数（`u32`。スレッドの数と同じ） | 1 スレッドの仕事 |
| -------- | ------------------------------ | ---------------- |
| `memory` | 1,048,576 | 8 語を読み、1 語を書く |
| `arithmetic` | 65,536 | 1 語を読み、256 段の計算をして、1 語を書く |

| 腕 | 子に渡す Metal の変数 | パイプラインの検証の指定 |
| -- | -------------------- | ------------------------ |
| `plain` | 無し | `Default` |
| `loaded` | `MTL_SHADER_VALIDATION=1` と `MTL_SHADER_VALIDATION_DEFAULT_STATE=none` | `Default` |
| `enabled` | 同上 | `Enabled` |

カーネルごとに、`plain`・`loaded`・`enabled` とその逆順を 3 周流す。腕ごとの run は 6 で、子は 18。

| 測る時間 | 区間 |
| -------- | ---- |
| パイプラインを作る時間（21 回） | `create_pipeline_with_validation` の呼び出し。前に作った物の写しを使わせないよう、毎回ソースの定数を変える |
| 投入から完了まで | `submit` の直前から、期限なしの `wait_blocking` の戻りまで。コマンドの記録は含まない |
| GPU の時間 | `gpu_timing` の開始と終了の差。取れなければ `null` で、0 で埋めない |

期限つきの `wait_blocking` は使わない。1 ms 間隔で完了を確かめるので区間がその刻みになり、`gpu_timing` の時刻も残さないため。

`enabled` の投入の待ちは、検証の報告を読む完了の通知が結果を書くまで戻らないので、報告を読む時間も「投入から完了まで」に入る。
完了の後に結果がまだ無ければ 1 ms 間隔で確かめ、その分も入る。10 秒を過ぎれば投入は失敗になり、子は結果の行を出さない。ほかの 2 つの腕は通知を登録しないので、この待ちは無い。

## 守り

- 変数 `FS_TEST_VALIDATION_COST` が無いか書式に合わなければ、子を起こさず、流し方を示す文で失敗にする。commit と Xcode の版の変数も同じ
- release のビルドでなければ断る（`debug_assert!` が働くかを実行時に見る）
- 子は、受けた Metal の変数が腕のとおりで、device で検証が使えるか（鍵 `cap:PIPELINE_SHADER_VALIDATION` の判定に使う値）も腕のとおりのときだけ測る
- device の名前が、記録の道具の受ける綴り（英数字・空白・`._()+,-`、128 文字まで。前後が空白でなく `_` で始まらない）でなければ、測る前に失敗にする
- 最後の投入の出力が CPU の参照とバイトで一致しなければ、結果の行を出さずに失敗にする。計算は整数だけで、許容差は無い
- 投入が全部完了しても、GPU の時間が 1 つも取れなければ、結果の行を出さずに失敗にする。一部だけ取れないときは `null` のまま出す
- 親は、60 秒に投入 1 回あたり 200 ms を足した時間を過ぎた子を止める。子も、その 60 秒後に自分で終わる。終わらない投入を止めるのはこの 2 つで、投入ごとの期限は無い。落ちた子があれば、残りを流さない

時間の大きさは合否にしない。

## 出力

子ごとに、印 `validation-cost: ` の後に 1 行の JSON を標準出力へ出す。キーの順は見本のとおり。

| キー | 値 |
| ---- | -- |
| `run` | 腕ごとに 1〜6 |
| `launch_unix_ns` | 親の試験が起動ごとに 1 つ作り、18 の子の全部に渡す時刻（UTC の ns） |
| `repo_commit`・`xcode_version` | 流す人が変数で渡した値 |
| `os_version`・`device_name` | 子が実行中に読んだ値 |
| `creation_ns` | 作る時間（ns）。流した順で、最初の 1 回はコンパイラの用意を含む |
| `submissions` | 投入ごとの `[投入から完了まで, GPU の時間]`（ns）。cold・warmup・計測の順 |
| `kernel_sha256`・`input_sha256`・`output_sha256` | 投入したカーネルのソース・入力・出力 |
| `program_sha256` | 流した試験の実行ファイル |
| `started_unix_s`・`ended_unix_s` | 作り始めと、最後の投入の終わりの時刻（UTC の秒） |

## 試験

| 試験 | 確かめること | device |
| ---- | ------------ | ------ |
| `cost_1_memory`・`cost_2_arithmetic` | カーネルごとの 18 の子 | 要（Apple6 以上・macOS 15 以降） |
| `a_complete_request_is_accepted_in_a_release_build_only`・`a_debug_build_is_told_from_a_release_build`・`a_missing_or_malformed_request_is_refused_without_its_value` | 流す人の指定と、release のビルド | 不要 |
| `the_plan_folds_the_arms_and_gives_each_six_runs`・`only_the_plain_arm_runs_without_the_variables` | 流す順と、腕の環境 | 不要 |
| `the_references_match_hand_computed_words`・`a_source_changes_only_in_its_constant` | CPU の参照とソース | 不要 |
| `a_child_without_any_gpu_time_is_refused` | GPU の時間が 1 つも無い子を断る判定 | 不要 |
| `backend_metal_pipeline_validation_source` の `the_measured_submission_is_waited_for_without_a_timeout` | 期限なしの待ちと、上の判定のつなぎの字句 | 不要 |
| `a_gpu_time_is_never_filled_in`・`a_device_name_follows_the_shared_examples`・`the_line_is_the_documented_example` | 結果の 1 行 | 不要 |
| `the_limits_grow_with_the_counts` | 子の上限 | 不要 |

`imp/pipeline_validation_cost.rs` の `child` は、上の 2 本が子のプロセスとして起動する。

## 記録

`validation-cost record` は、試験の標準出力から測定の行を読み、run ごとの記録（[measurement-record](measurement-record.md)）を `<runs-dir>/<run の ID>.json` に書いて `records=<数>` を出す。
引数は全部必須で、値の形の誤りは終了コード 2、ほかの失敗は 1。エラーは標準エラーに英語 1 行で、値とパスを出さない。

| 引数 | 値 |
| ---- | -- |
| `--log` | 試験の標準出力のファイル。2 つのカーネルを別々に流したときは、流した順につないだもの |
| `--runs-dir` | 在るディレクトリ。形の検査を通すには、ほかの利用者が書けない権限にする |
| `--probe-before`・`--probe-after` | 測る前と後の `scripts/metal-session.sh probe` の出力 |
| `--session-ref`・`--run-prefix` | 回の ID と、run の ID の先頭 |
| `--cpu`・`--rustc-version`・`--metal-toolchain` | CPU の名前と版 |
| `--lockfile` | 試験をビルドした workspace の `Cargo.lock` |
| `--features` | 試験のビルドで有効にした feature（`,` 区切り） |

device の名前・OS の版・Xcode の版・commit は引数で受けず、測定の行の値を使う。

次の出力は 1 件も書かずに断る。

- 書式の違う行がある、release でない、印の付いた行が 1 つも無い、`elements` がカーネルの語数でない、作る回数が 21 でない
- カーネルごとの 18 の組が、決まった順でちょうどそろっていない（片方のカーネルだけの出力は受ける）
- 全部の行の間で `device_name`・`os_version`・`xcode_version`・`repo_commit`・`program_sha256`・`counts` のどれかが違う
- 同じカーネルの行の間で `launch_unix_ns`（別の起動の行をつないだもの）・`kernel_sha256`・`input_sha256`・`output_sha256` のどれかが違う
- 測る前と後の断面が全部の run を挟んでいない、run の時刻が重なる、書く名前が既に在る

1 つの行から 2 つの記録を作る。

| 欄 | 投入の時間（`…-submit`） | 作る時間（`…-create`） |
| -- | ------------------------ | ---------------------- |
| `cpu_ns` | 投入から完了まで | `creation_ns`。最初の 1 回を cold、残りを計測とする |
| `gpu_ns` | GPU の時間 | `null` |
| `submission_count`・`dispatch_count` | 投入の合計 | 0 |
| `processed_count` | `elements` | `null` |
| 入力と出力の sha256 | 行の値 | 空の表と `_no-output` |

`machine`・`machine_combination` は固定の値（`mac-mini`・`metal-mac-mini`）で、測定の行から読み取った物ではない。行にあるのは device の名前だけなので、同じチップの別の計算機で流した行は区別できない。
電源・低電力・熱の警告は、測る前と後の値をそのまま書き、状態によっては断らない（断るのは比べるとき）。
腕は `shader_compile_options` に、渡した Metal の変数と `shaderValidation=default`・`shaderValidation=enabled` で書く。
`validation_layers` は `plain` が `disabled`、`loaded`・`enabled` が `enabled`。ラベルは `pending`。実行ファイルの sha256 は `artifact_sha256` の `program`。
記録は `scripts/perf-record-check.sh` の形の検査を通る。`--session` を付けた検査は、`validation_layers` が `enabled` の記録を判定に使えないとする。

## 比べ

`validation-cost compare --runs-dir <ディレクトリ>` は、直下の全部の記録を読み、カーネルごとに run 間の中央値・最小・最大（ns）と腕の間の比を 1 行の JSON（`validation-cost-compare/1`）で出す。
比は中央値の比を 10,000 倍して四捨五入した整数で、分母の中央値が 0 なら `null`。GPU の時間を読めない投入が計測の区間に 1 つでもあれば `gpu_ns` は `null`。閾値は持たない。

次は値を出さずに断る。

- `<ディレクトリ>` の直下に、読める記録でない物が 1 つでもある（`.DS_Store` のような、記録と関係の無いファイルやディレクトリも含む）
- 記録から値を読んで `record` と同じ組み立てで書き直した字句が、元のファイルとバイトで一致しない。全部の記録で同じように違っていても断る。次はどれもこれに当たる
    - 知らない欄がある、欄が欠けている、欄の順や空白が違う
    - 値が欄の書式に合わない（sha256・commit・UTC の時刻・版・名前・列挙の語など）か、取得不能（投入の記録の `gpu_ns` の `null` は受ける）
    - `record` が決まった値を書く欄（`schema_version`・`task_ids`・`behavior_ids`・`machine`・`machine_combination`・`label`・`label_reason`・`body_kind`・`adapter_backend`・`os_name`・`build_profile`・`target_features`・`library_versions`・`instructions_found`）が、その値でない
    - `kernel_sha256`・`artifact_sha256`・`input_sha256` の表の名前が、`record` の書く 1 つ（作る時間の記録の `input_sha256` は空）でない
    - `shader_compile_options` と `validation_layers` の組がどの腕とも合わない、`adapter_name` と `gpu` が違う、終了が開始より前
    - `sample_counts`・`submission_count`・`dispatch_count`・`stats` が、標本から数えた値や計算した値と違う
    - 投入の記録の `processed_count` がカーネルの語数でない。作る時間の記録の標本が cold 1・warmup 0・計測 20 でない、投入の数が 0 でない、`gpu_ns` に `null` でない値がある
- 測る前と後の断面の時刻が、run を挟んでいない
- 測る前か後の断面が、電源（`power_source`）が `ac`・`low_power_mode` が `false`・`thermal_warning` が `false` でない
- run の ID が、ただ 1 つの先頭の r1〜r6 と、カーネル（記録にある物の全部）・腕・2 つの時間ごとにちょうど一致しない。ID のカーネル・腕・時間が記録の中身と違う。ID が重なる
- 次の「違ってよい欄」に無い欄が、記録の間で違う

| 記録の組 | 違ってよい欄 |
| -------- | ------------ |
| 同じカーネル・同じ時間 | `run_id`・`started_utc`・`ended_utc`・`shader_compile_options`・`validation_layers`・`cpu_ns`・`gpu_ns`・`stats` |
| 同じカーネルの、投入の時間と作る時間 | 上に加えて `input_sha256`・`output_sha256`・`sample_counts`・`submission_count`・`dispatch_count`・`processed_count` |
| 別のカーネルの、同じ時間 | 最初の行に加えて `kernel_sha256`・`input_sha256`・`output_sha256`・`processed_count` |
| 別のカーネルの、投入の時間と作る時間 | 上の全部 |

断面の時刻と負荷平均も同じでなければならないので、比べられるのは 1 組の断面で書いた記録だけ。

違う欄の名前をエラーに出すのは最後の項目だけ。電源の状態は `power-not-ac`・`low-power-mode`・`thermal-warning` を出し、run を挟まない断面は `record` と同じ文を出す。ほかは「記録が読めない」「run の組がそろわない」「ID が重なる」という固定の文で、どの記録のどの欄かは出さない。

| 振る舞い | 対応する試験 |
| -------- | ------------ |
| 行の読み | `the_documented_example_is_read`・`a_line_with_any_other_shape_is_rejected`・`a_line_with_unplanned_creations_or_elements_is_rejected`・`a_device_name_follows_the_shared_examples`・`an_unreadable_gpu_time_stays_unreadable` |
| 出力の照らし | `a_complete_output_is_read_in_order`・`an_incomplete_or_reordered_output_is_rejected`・`every_condition_must_be_the_same_in_all_lines` |
| 記録 | `every_run_becomes_two_records`・`the_arm_is_written_in_the_options_and_the_layers`・`the_two_records_hold_the_two_times`・`the_records_pass_the_shape_check`・`nothing_is_written_when_a_record_exists`・`the_probes_must_surround_the_runs`・`a_malformed_argument_value_is_a_usage_error` |
| 比べの値 | `complete_records_give_the_medians_and_the_ratios`・`a_ratio_to_zero_is_null`・`a_missing_gpu_time_leaves_the_gpu_comparison_out` |
| 比べの条件 | `every_condition_must_be_the_same_in_all_records`・`a_condition_that_differs_between_whole_arms_is_rejected`・`the_two_times_must_come_from_the_same_kernel`・`the_kernels_must_have_the_same_submission_counts`・`a_condition_that_differs_between_kernels_is_rejected`・`unplanned_elements_or_creations_are_rejected`・`a_run_outside_the_power_state_is_rejected` |
| 記録の形 | `the_same_bad_value_in_every_record_is_rejected_for_every_field`・`fields_that_contradict_each_other_are_rejected`・`another_number_of_creations_is_rejected`・`probes_that_do_not_surround_the_run_are_rejected`・`a_record_written_in_another_way_is_rejected`・`a_record_with_other_fields_is_rejected`・`a_record_with_a_mixed_up_arm_is_rejected`・`an_unavailable_condition_is_rejected` |
| run の組 | `a_missing_run_arm_or_time_is_rejected`・`a_repeated_run_is_rejected`・`a_run_id_outside_the_plan_is_rejected` |
| コマンド | `the_command_records_and_compares` |

## 確かめ方

device の要らない試験。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,shader-validation --lib -- backend_metal::validation_cost backend_metal::validation_child
cargo test -p fandhe-silicon-contract --features backend-metal,shader-validation --test backend_metal_pipeline_validation_source
```

道具の試験。

```sh
cargo test --manifest-path measure/Cargo.toml -p measure-validation-cost --locked
```

device の要る試験は、名前を 1 つずつ指定して、ほかの試験と並べずに流す。
変数の値は、投入の回数 `<cold>,<warmup>,<measured>`（合計 4,096 まで）・ソースの commit（40 桁）・Xcode の版（英数字と `.`・`-`・`+`）。

```sh
FS_TEST_VALIDATION_COST=<cold>,<warmup>,<measured> FS_TEST_VALIDATION_COST_COMMIT=<commit> FS_TEST_VALIDATION_COST_XCODE=<版> \
  cargo test --release -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,shader-validation --lib -- --ignored --test-threads=1 --nocapture cost_1_memory
```
