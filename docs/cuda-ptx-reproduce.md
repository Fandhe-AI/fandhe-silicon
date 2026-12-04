# CUDA の背後実装の PTX の再現の測定（TASK-536）の所在と本リポの現状

TASK-536 の作業のうち、CUDA C のカーネルを NVRTC で直接コンパイルした PTX が、作るたびに同じになるかを測る試験（1/2）の所在と、本リポで観測できる事実を置く。契約の `CudaC` の経路を通す測定（2/2）は本書の対象外。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-536。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験 | `crates/contract/src/cuda_ptx_reproduce_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | 下の「試験（1/2）」 |
| カーネルのソースと NVRTC のオプション | `crates/contract/src/cuda_ptx_device_tests.rs` の GEMM・Relu・部分 Top-k の 3 つの CUDA C と `NVRTC_OPTIONS`。[cuda-ptx-run](cuda-ptx-run.md)。この module は `pub(super)` で共有し、ソースを複製しない | 同左 |
| 有効になる条件 | 単体試験のビルドだけ。製品のビルドには入らない | `crates/contract/src/lib.rs` の `mod cuda_ptx_reproduce_device_tests` の `cfg` |

## 試験（1/2）

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-cuda`・`native-blocking-wait`・`test-support` の feature の組で有効になる。safe な `cudarc::nvrtc::compile_ptx_with_opts` だけで PTX のテキストを作り、契約の `create_pipeline` も GPU への投入も通らない。標本 1 つは 1 つの PTX のテキストの SHA-256 で、版は PTX の見出しの `Cuda compilation tools, release` の行から読む。期待の SHA-256 の値は持たず、標本どうしを比べる。

| 項目 | 値 |
| ---- | -- |
| 演算 | `gemm_main`・`elementwise_relu_main`・`topk_partial_main` の 3 つ |
| オプション（seed 付きの腕） | `--gpu-architecture=compute_121` と `--frandom-seed=0x5eed` |
| オプション（seed なしの腕） | `--gpu-architecture=compute_121` だけ |
| 標本の数 | 演算ごとに直列 2 + 並行 20（4 プロセス × 5 ラウンド）= 22、3 演算で 66 |

並行の腕は、試験のバイナリ自身（`std::env::current_exe()`）を `--exact <試験の名前> --ignored --nocapture --test-threads=1` で起こす。子の役の試験は別に無く、親の試験が環境変数 `FANDHE_PTX_REPRODUCE_ROLE` の有無で親と子を兼ねる。環境変数が無ければ親、`<ラウンド>-<子の番号>`（ラウンド 0〜4・子 0〜3）の形なら子で、子は 3 演算を seed 付きで 1 回ずつ作って 1 行ずつ出して終わる。それ以外の値は panic にし、親として動き直して子をさらに起こす連鎖を作らない。親は環境変数を `Command::env` でだけ渡し、環境は引き継ぐ。

子の扱い:

| 項目 | 振る舞い |
| ---- | -------- |
| 同時に生きる数 | ちょうど 4 つ。4 つ起こして 4 つとも終わるのを待ってから次のラウンド。5 つ以上を頼まれた呼び出しは何も起こさずに失敗 |
| 打ち切り | 子ごとに起こした時点から 60 秒。過ぎたら、起こした子をすべて `Child::kill` して `wait` まで行い、失敗にする。並行の部分は試験のスレッド自身で流し、`within` で包まない（切り離されたスレッドの `Drop` は走らないため） |
| panic | 子の入れ物の `Drop` が、終わっていない子を kill して wait し、標準出力の読み取りのスレッドを閉じる |
| 標準出力 | 子ごとの読み取りのスレッドが読み続け（1 MiB を超えた分は読み捨て）、子の書き込みは詰まらない。標準入力は無し、標準エラーは親のものを引き継ぐ |
| 結果の確認 | 終了コードだけで通さない。子ごとに 3 演算の行がちょうど 3 行あり、演算の並び・腕・seed・ラウンド・子の番号が頼んだ値と合うことを要求する（`--exact` が何にも当たらないと試験の枠は 0 件で正常に終わるため） |
| 外側の上限 | 直列の NVRTC の呼び出し（演算ごとに 2 回の計 6 回）だけを `within` で 60 秒に包む。並行の部分の最悪は 60 秒 × 5 ラウンド |

device に触らない試験（`pure_tests`。NVRTC も cudarc の呼び出しも使わない）:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_plan_is_22_samples_per_operation_and_66_in_all_with_at_most_4_children` | 直列 2・幅 4・ラウンド 5、演算ごとの標本 22、合計 66、並行は 20 |
| `the_test_names_used_to_start_children_are_listed_exactly_once` | 子として起こす試験の名前が、試験のバイナリの `--list` に `name: test` でちょうど 1 件ある |
| `a_line_round_trips_and_is_read_after_a_test_name_prefix` | 出力の行の書式の往復。行頭に試験の名前が付いた行（単独で流した試験の枠の出力）からも読める |
| `malformed_lines_are_not_read` | 演算名・腕・seed・ラウンド・SHA-256 の桁と文字・版・余分な欄が違う行や、試験の枠の行は読まない |
| `the_role_accepts_only_a_round_and_a_child_inside_the_plan` | 環境変数の照合。無ければ親、範囲内の `<ラウンド>-<子>` だけが子、それ以外（範囲外・区切りの違い・任意の文字列）は失敗 |
| `child_output_must_hold_the_three_lines_of_the_requested_role` | 頼んだ役と合う 3 行だけを通す。役の違い・0 件・並びの違い・4 行は失敗 |
| `the_samples_must_match_the_plan_and_agree_per_operation` | 66 個が計画どおりで、演算ごとに SHA-256 が 1 つに揃うときだけ通る。数の不足・SHA-256 の食い違い・版の違い・番号の重なり・seed なしの標本の混入は失敗 |
| `the_reference_arm_reports_whether_two_runs_were_identical_per_operation` | 参考の腕の「同じだったか」の演算ごとの判定 |
| `a_round_wider_than_four_starts_no_child` | 5 つを頼むと `TooWide` で、何も起こさない |
| `a_round_of_four_collects_each_childs_standard_output` | ダミーの子 4 つの標準出力を子ごとに集める |
| `a_child_that_exits_with_failure_fails_the_round` | 終了コードが成功でない子があるとラウンドは失敗 |
| `a_child_past_its_limit_is_killed_and_the_round_fails_without_waiting_for_it` | 寝ている子 2 つが 1.5 秒の上限を過ぎると、先に起こした子の番号で `TimedOut` を返し、2 つとも止めて、寝る長さの半分より前に戻る |
| `a_panic_while_a_guard_is_alive_still_stops_the_child` | 入れ物を持ったまま panic した後、子の標準出力が閉じて読み取りが終わる（子が止まっている） |
| `the_child_command_starts_only_the_named_test_and_passes_the_role_by_environment` | 子の引数が `--exact <名前> --ignored --nocapture --test-threads=1` で、環境変数は 1 件だけ |
| `the_limits_leave_the_childrens_own_deadlines_to_fire_first` | 子の打ち切りのラウンド数分の和が 300 秒以内 |
| `dummy_child` | 上の試験が子として起こすダミー。環境変数が無ければ何もしない |

device の要る試験（`device`。`#[ignore = "requires a CUDA device"]`。NVRTC が要る）:

| 試験 | 照らす値 |
| ---- | -------- |
| `ptx_is_identical_across_serial_and_parallel_runs_with_a_seed` | seed 付きの 66 個の PTX の SHA-256 が演算ごとにすべて同じで、版がすべて `13.0`。個数（演算ごとに 22・合計 66）も照らす |
| `ptx_without_a_seed_is_printed_for_two_serial_runs` | seed なしの参考の腕。演算ごとに直列 2 回作れたことと個数だけを照らし、SHA-256 が同じだったかは出力するだけで合否にしない |

標準出力へ出す行（パス・ホスト名・環境変数の中身・PID は含めない）:

| 行 | 内容 |
| -- | ---- |
| `ptx entry=<入口名> release=<版> sha256=<64 桁> arm=<serial\|parallel> seed=<on\|off> round=<番号> child=<番号または ->` | 標本 1 つ。直列の腕は `child=-` |
| `ptx samples total=<数>` | seed 付きの標本の合計 |
| `ptx-reference entry=<入口名> seed=off identical=<true\|false>` | 参考の腕の演算ごとの判定 |

## 流し方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_ptx_reproduce_device_tests -- --ignored --nocapture --test-threads=1
```

子の役の試験は別に無いので、`--ignored` をまとめて流しても、子の役が単独で流れて素通りすることはない。親の試験を名指しするときは `--exact cuda_ptx_reproduce_device_tests::device::ptx_is_identical_across_serial_and_parallel_runs_with_a_seed` を付ける。環境変数 `FANDHE_PTX_REPRODUCE_ROLE` を外から与えて流すと、その試験は子の役で 3 行を出して終わる（試験の枠の判定ではない）。

device に触らない試験は、feature の組を同じにして `--ignored` なしで流す。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_ptx_reproduce_device_tests
```

16 件が通り、2 件が `ignored` と数えられる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | NVRTC を直接呼ぶ経路の再現の試験 | #5022・#5023 |
