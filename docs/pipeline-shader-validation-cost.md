# シェーダーの検証の有無の時間の測定（TASK-1571）

シェーダーの検証（[pipeline-shader-validation](pipeline-shader-validation.md)）の有無で、Metal の GPU の時間とパイプラインを作る時間を比べる試験の所在と、流し方・出力の書式。
記録の正は private spec 側の TASK-1571（ポインタのみ）。測った値は本リポに置かない。

## 所在

| 対象 | 場所 |
| ---- | ---- |
| device の要る試験 | `crates/contract/src/backend_metal/imp/pipeline_validation_cost.rs` |
| 流す順・カーネルと CPU の参照・指定の読み・結果の 1 行の書式 | `crates/contract/src/backend_metal/validation_cost.rs` |
| 子プロセスの枠 | `crates/contract/src/backend_metal/validation_child.rs` |
| 結果の 1 行の見本（値は作り物） | [validation-cost-line.example.json](validation-cost-line.example.json) |
| 受ける device の名前と断る名前の例（書く側と読む側の試験が照らす） | [validation-cost-device-names.example.txt](validation-cost-device-names.example.txt) |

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
| 投入から完了まで | `submit` の直前から、`wait_blocking` の戻りまで。コマンドの記録は含まない |
| GPU の時間 | `gpu_timing` の開始と終了の差。取れなければ `null` で、0 で埋めない |

## 守り

- 変数 `FS_TEST_VALIDATION_COST` が無いか書式に合わなければ、子を起こさず、流し方を示す文で失敗にする。commit と Xcode の版の変数も同じ
- release のビルドでなければ断る（`debug_assertions` で見る）
- 子は、受けた Metal の変数が腕のとおりで、device で検証が使えるか（鍵 `cap:PIPELINE_SHADER_VALIDATION` の判定に使う値）も腕のとおりのときだけ測る
- device の名前が、記録の道具の受ける綴り（英数字・空白・`._()+,-`、128 文字まで。前後が空白でなく `_` で始まらない）でなければ、測る前に失敗にする
- 最後の投入の出力が CPU の参照とバイトで一致しなければ、結果の行を出さずに失敗にする。計算は整数だけで、許容差は無い
- 親は、60 秒に投入 1 回あたり 200 ms を足した時間を過ぎた子を止める。落ちた子があれば、残りを流さない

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
| `a_complete_request_is_accepted_in_a_release_build_only`・`a_missing_or_malformed_request_is_refused_without_its_value` | 流す人の指定と、release のビルド | 不要 |
| `the_plan_folds_the_arms_and_gives_each_six_runs`・`only_the_plain_arm_runs_without_the_variables` | 流す順と、腕の環境 | 不要 |
| `the_references_match_hand_computed_words`・`a_source_changes_only_in_its_constant` | CPU の参照とソース | 不要 |
| `a_gpu_time_is_never_filled_in`・`a_device_name_follows_the_shared_examples`・`the_line_is_the_documented_example` | 結果の 1 行 | 不要 |
| `the_limits_grow_with_the_counts` | 子の上限 | 不要 |

`imp/pipeline_validation_cost.rs` の `child` は、上の 2 本が子のプロセスとして起動する。

## 確かめ方

device の要らない試験。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,shader-validation --lib -- backend_metal::validation_cost backend_metal::validation_child
```

device の要る試験は、名前を 1 つずつ指定して、ほかの試験と並べずに流す。
変数の値は、投入の回数 `<cold>,<warmup>,<measured>`（合計 4,096 まで）・ソースの commit（40 桁）・Xcode の版（英数字と `.`・`-`・`+`）。

```sh
FS_TEST_VALIDATION_COST=<cold>,<warmup>,<measured> FS_TEST_VALIDATION_COST_COMMIT=<commit> FS_TEST_VALIDATION_COST_XCODE=<版> \
  cargo test --release -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,shader-validation --lib -- --ignored --test-threads=1 --nocapture cost_1_memory
```
