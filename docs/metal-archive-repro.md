# Metal の binary archive の書き出しの再現の試験（TASK-497）の所在と本リポの現状

`ArtifactHooks::compile_and_write_binary_archive` で書き出した binary archive が、別プロセス・別の一時ディレクトリで直列に 2 回書いた 2 つの archive から作ったパイプラインが、同じ出力を返すかを確かめる試験の枠と、その試験の所在を置く。
バイト列が同じかどうかは行に出すだけで、合否にしない。
既定の数学モード（`Fast`）の archive も、直列に 2 回書いた SHA-256 を行に出すだけで、同じかどうかを合否にしない。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-497。ポインタのみ）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| module | `crates/contract/src/metal_archive_repro_device_tests.rs`（契約の crate の単体試験のビルドの中だけ） |
| 有効になる条件 | `crates/contract/src/lib.rs` の `cfg`。単体試験で feature `backend-metal`・`test-support`・`artifact-inspection`・`native-blocking-wait` がすべて有効 |
| カーネル | `metal_options_parity_device_tests` の GEMM・Relu・部分 Top-k の MSL と入口名（`pub(crate)`）。数学モードは `Safe` |
| 既定の数学モードの観察 | `Fast` で書き出す（5/6）。archive は実行しない |
| device に触る部分 | macOS の `device` module。試験は `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |

## 部品と直列の試験（2/6）

子は試験のバイナリ自身（`std::env::current_exe()`）を `--exact <試験の名前> --ignored --nocapture --test-threads=1` で起こしたもの。子の役は専用の試験 1 本で、環境変数が無ければ何もしない。

| 環境変数 | 値 |
| -------- | -- |
| `FANDHE_ARCHIVE_REPRO_ROLE` | `<gemm\|relu\|topk>-<safe\|fast>` の 6 通りだけ。ほかの値は panic にし、子が親として動き直さない |
| `FANDHE_ARCHIVE_REPRO_OUT` | 書き出し先の絶対パス |
| `FANDHE_ARCHIVE_REPRO_GATE` | 開始の合図のファイルのパス。あれば、現れるまで 10 ms 間隔で最大 30 秒待ってから書き出す |

親は子の `Command` から `MTL_SHADER_VALIDATION` を外し、親の環境にそれがあれば固定の文言で試験を失敗にする（値は文言に含めない）。

| 項目 | 振る舞い |
| ---- | -------- |
| 同時に生きる数 | 4 まで。5 つ以上を頼まれた呼び出しは何も起こさずに失敗 |
| 打ち切り | 子ごとに起こした時点から 120 秒。過ぎたら起こした子をすべて `Child::kill` して `wait` し、失敗にする。入れ物の `Drop` でも止める。子を持つ部分は `within` で包まない |
| 標準出力 | 読み取りのスレッドが 1 MiB まで取り、残りは読み捨てる。標準エラーは親のものを引き継ぐ |
| 結果の確認 | 終了コードだけで通さない。子の行がちょうど 1 行で役が頼んだ値と合うこと、行の長さと SHA-256 が書き出したファイルのバイト列と合うこと、空でないことを要求する |
| 一時ディレクトリ | `temp_dir()` の下に、PID と呼び出しごとの連番を含む名前で `create_dir`（既にあれば失敗）。子ごとに別で、`Drop` で消す |
| archive の読み取り | 通常のファイルだけを、上限つきで読む |

バイトの差の関数 `byte_diff` は、最初に違う位置・違うバイトの数（長さの差の分を含む）・2 つの長さを返す。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_constants_and_operation_order_are_fixed` | 幅 4・直列 2・子の上限 120 秒・合図の上限 30 秒と間隔 10 ms・演算の並び・入口名 |
| `the_test_names_used_to_start_children_are_listed_as_expected` | `--list` に子の試験の名前（macOS のみ）とダミーの子の名前が `name: test` でちょうど 1 件 |
| `the_role_accepts_only_the_six_operation_and_mode_pairs` | 役の 6 通りの往復と、不正な値の拒否 |
| `child_and_serial_lines_have_fixed_shapes` | 行の書式の往復。試験の名前が前に付いた行からも読める |
| `malformed_child_lines_are_not_read` | 欄の違い・桁・大文字の 16 進・余分な欄を読まない |
| `child_output_must_hold_exactly_one_line_of_the_requested_role` | 0 行・2 行・役の違いは失敗 |
| `the_written_bytes_must_match_the_line` | 長さの違い・SHA-256 の違い・空は失敗 |
| `a_parent_with_shader_validation_set_fails_with_a_fixed_message` | 無ければ通り、あれば値を含まない文言で失敗 |
| `byte_diff_reports_the_first_position_and_the_count` | 同じ・1 バイト違い・複数・長さ違い・空 |
| `scratch_directories_are_distinct_removed_on_drop_and_never_reused` | 名前の違い・PID を含む・`Drop` で消える・既存への作成は失敗 |
| `an_archive_is_read_only_as_a_regular_file_within_the_limit` | 上限・通常のファイル以外・無いファイルの拒否 |
| `the_gate_wait_returns_at_once_when_present_and_gives_up_at_the_limit` | 合図があれば戻り、無ければ上限で失敗 |
| `a_round_wider_than_four_starts_no_child` | 5 つで `TooWide` |
| `a_round_of_four_collects_each_childs_standard_output` | ダミーの子 4 つの出力を集める |
| `a_child_that_exits_with_failure_fails_the_round` | 失敗の終了コードでラウンドが失敗 |
| `a_child_past_its_limit_is_killed_and_the_round_fails_without_waiting_for_it` | 上限を過ぎた子を止めて早く戻る |
| `a_panic_while_a_guard_is_alive_still_stops_the_child` | 入れ物を持ったまま panic しても子が止まる |
| `the_child_command_names_one_test_passes_the_role_and_drops_shader_validation` | 引数の並びと環境変数、`MTL_SHADER_VALIDATION` を外す指定 |

device の要る試験（`device`。`#[ignore]`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `archive_child_writes_one_archive_for_its_role` | 子の役。archive を 1 つ書き、行を 1 つ出す |
| `serial_archives_of_the_three_kernels_match_in_their_outputs` | 3 演算を `Safe` で別プロセスに 2 回ずつ書かせ、2 つの archive から作ったパイプラインの全ケースの出力が演算ごとに一致。バイト列は行に出すだけ |

標準出力へ出す行（パス・PID・環境変数の中身は含めない）:

| 行 | 内容 |
| -- | ---- |
| `repro child op=<演算> mode=<モード> len=<長さ> sha256=<64 桁>` | 子が書き出した archive |
| `repro serial op=<演算> sha256=<64 桁> same=<true\|false>` | 直列 2 回のバイト列が同じかどうか（`assert` しない） |
| `repro serial-output op=<演算> cases=<件数> output_differing=<件数>` | 直列 2 回の archive から作ったパイプラインの出力の比べ（7/7） |

## 並行の試験（3/6）

演算（GEMM・Relu・部分 Top-k）ごとに `Safe` の archive を 22 件書かせる。直列 2 件（1 件目が基準）と、4 プロセス同時 × 5 ラウンドの 20 件。

| 項目 | 振る舞い |
| ---- | -------- |
| 合図つきのラウンド | `run_gated_round` は子を全員起こした後に合図のファイルを `create_new` で作る。子は合図が現れるまで書き出さない |
| 失敗 | 5 つ以上は `TooWide`（子も合図も作らない）。合図のファイルが既にある・作れなければ `Gate`。打ち切り・終了コードは通常のラウンドと同じ |
| 1 ラウンドの子 | 子ごとに別の一時ディレクトリ。ラウンドが終わってから次へ進むので、同時に生きる子は 4 まで |
| バイト列の比べ | 基準と違う件数を数えて行に出す。違っても失敗にしない |
| 出力の比べ | 親が 1 つの device で、22 件の archive それぞれから `fail_on_archive_miss=true` でパイプラインを作り、その演算の全ケース（GEMM 14・Relu 1・Top-k 2）を `dispatch_checked` で流す。出力のバイト列が基準の archive の出力と違う件数が 0 であることを `assert` する |

device に触らない試験の追加:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_concurrent_plan_is_five_rounds_of_four_and_22_archives_per_operation` | ラウンド 5・4 × 5 = 20・計 22 |
| `the_cases_split_into_14_gemm_1_relu_and_2_topk` | 演算ごとのケースの件数 |
| `the_concurrent_line_has_a_fixed_shape` | 行の書式 |
| `the_gated_dummy_is_listed_exactly_once` | 合図を待つダミーの子の名前が `--list` にちょうど 1 件 |
| `a_gated_round_wider_than_four_starts_no_child_and_opens_no_gate` | 5 つで `TooWide`、合図は作られない |
| `a_gated_round_refuses_a_gate_that_already_exists` | 既にある合図で `Gate` |
| `a_gated_round_of_four_starts_children_waiting_for_the_gate` | 合図を待つ 4 つの子が合図で動き、待ちの上限より十分早く終わる |

device の要る試験の追加（`#[ignore]`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `concurrent_archives_match_the_serial_baseline_in_their_outputs` | 上の表の流れ。演算ごとに出力の違う件数が 0 |

追加の行: `repro concurrent op=<演算> total=<件数> byte_differing=<件数> output_differing=<件数>`。

## 差の位置の行とスレッド並列の試験（4/6）

並行の試験は、基準とバイト列が違う archive ごとに、最初に違う位置・違うバイトの数・長さの行を出す（既存の判定は変えない）。
行は違う archive 1 件につき 1 行で、直列の 2 件目が違うときは `round=serial` の欄で出す。パス・PID・環境変数の中身は含めない。

スレッド並列の試験は、1 つのプロセスの中で 4 スレッドが、それぞれ自分の device と一時ディレクトリで archive を書く。
演算ごとに、別プロセスの直列 2 件（1 件目が基準）と、4 スレッド同時 5 ラウンドの計 22 件を書かせる。
各スレッドは準備（一時ディレクトリとパス）を終えてから `Barrier` で揃い、揃ってから device を作って書き出す。
準備が失敗しても panic しても揃えの待ちには着くので、ほかのスレッドは止まり続けない。幅が 4 を超えるとスレッドは起こさない。
判定は並行の試験と同じで、親の 1 つの device で各 archive から `fail_on_archive_miss=true` でパイプラインを作って全ケースを流し、
出力が基準と違う件数が 0 であることを `assert` する。バイト列の違いは数えるだけで失敗にしない。

device に触らない試験の追加:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_diff_line_has_a_fixed_shape` | 位置あり・`none`・直列の 3 通りの行の書式 |
| `the_slot_follows_the_order_the_archives_are_written` | 書き出した順の番号と直列・ラウンド・子の対応 |
| `the_threaded_line_has_a_fixed_shape` | 行の書式 |
| `a_threaded_round_wider_than_four_starts_no_thread` | 5 つで `TooWide`、準備は 1 回も呼ばれない |
| `a_threaded_round_of_four_releases_the_threads_together` | 全員の準備が終わってから本体が始まり、結果が番号順 |
| `a_failed_or_panicking_preparation_does_not_hang_the_round` | 準備の失敗・panic で `Prepare` が返り、ラウンドが止まらない |

device の要る試験の追加（`#[ignore]`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `threaded_archives_match_the_serial_baseline_in_their_outputs` | 上の流れ。演算ごとに出力の違う件数が 0 |

追加の行:

- `repro diff op=<演算> round=<番号|serial> child=<番号> len=<長さ> base_len=<基準の長さ> first_diff_at=<位置|none> diff_bytes=<件数>`
- `repro threaded op=<演算> total=<件数> byte_differing=<件数> output_differing=<件数>`

## 既定の数学モードの観察（5/6）

演算ごとに `Fast` の archive を、別プロセス・別の一時ディレクトリで直列に 2 回書かせる。
子の行とファイルを照らし、書き出しが成功して空でないことを `assert` する。2 つが同じかどうかは行に出すだけで、`assert` しない。
`Fast` の archive からパイプラインは作らず、dispatch もしない。

device に触らない試験の追加:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_observe_line_has_a_fixed_shape` | 行の書式（`same` が偽・真の 2 通り） |

device の要る試験の追加（`#[ignore]`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `default_math_mode_archives_are_observed_without_a_verdict` | 上の流れ。書き出しの成功と空でないこと |

追加の行: `repro observe op=<演算> mode=fast sha256_a=<64 桁> sha256_b=<64 桁> same=<true|false>`。

## 出力の一致で判定する形（7/7）

直列の試験は、演算ごとに `Safe` の archive を別プロセス・別の一時ディレクトリで 2 回書かせる。
親は 1 つの device で、2 つの archive それぞれから `fail_on_archive_miss=true` でパイプラインを作り、その演算の全ケース（GEMM 14・Relu 1・Top-k 2）を `dispatch_checked` で流す。
出力のバイト列が全ケースで同じであること（違うケースの数が 0）を `assert` する。
2 つの archive のバイト列が同じかどうかは `repro serial` の行に出すだけで、`assert` しない。
ケースごとの比べは、並行・スレッド並列の試験と同じ関数 `differing_cases` で、片方にしかないケースも違いとして数える。
`MTL_SHADER_VALIDATION` を親の環境が持てば失敗にする点は変えない。

device に触らない試験の追加:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_serial_output_line_has_a_fixed_shape_and_reads_back` | `repro serial-output` の書式の往復。ほかの行と読み合わない |
| `malformed_serial_output_lines_are_not_read` | 欄の違い・符号・欄の順・余分な欄・欠けを読まない |
| `differing_cases_lists_each_case_whose_output_bytes_differ` | 同じ・1 件違い・複数・長さの違い・空 |

追加の行: `repro serial-output op=<演算> cases=<件数> output_differing=<件数>`。

## device の要る試験の一覧

macOS の `device` module の `#[ignore]` 付きの 5 本。`#[ignore]` の理由はどれも `touches the Metal device; run only in a dedicated device session`。

| 試験 | 照らす値 |
| ---- | -------- |
| `archive_child_writes_one_archive_for_its_role` | 子の役。archive を 1 つ書き、行を 1 つ出す |
| `serial_archives_of_the_three_kernels_match_in_their_outputs` | `Safe` の直列 2 回の archive から作ったパイプラインの出力が演算ごとに一致。バイト列は行に出すだけ |
| `concurrent_archives_match_the_serial_baseline_in_their_outputs` | 22 件の archive の出力が基準と一致 |
| `threaded_archives_match_the_serial_baseline_in_their_outputs` | スレッド並列の 22 件の出力が基準と一致 |
| `default_math_mode_archives_are_observed_without_a_verdict` | `Fast` の書き出しと SHA-256 の行 |

## 行の書式の一覧

| 行 | 出す試験 |
| -- | -------- |
| `repro child` | 子の役 |
| `repro serial` | 直列 |
| `repro serial-output` | 直列 |
| `repro concurrent` | 並行 |
| `repro diff` | 並行・スレッド並列 |
| `repro threaded` | スレッド並列 |
| `repro observe` | 既定の数学モードの観察 |

## ダミーの子

次の 2 本は `#[test]` で、ほかの試験が子として起こすダミー。環境変数が無ければ何もしない。

| 試験 | 内容 |
| ---- | ---- |
| `dummy_child` | 環境変数の値に応じて、行を出す・寝る・失敗で終わる子 |
| `gated_dummy_child` | 準備完了のファイルを作り、合図のファイルが現れるまで待つ子 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,artifact-inspection,test-support,native-blocking-wait --lib metal_archive_repro_device_tests
```

device の要る試験は `#[ignore]` で数えられ、`--ignored` を付けたときだけ流れる。

この環境（Linux）では `device` module が入らないので、上のコマンドは次の件数で通る。

```text
test result: ok. 37 passed; 0 failed; 0 ignored; 0 measured; 653 filtered out
```

macOS の `device` module の `#[ignore]` 付きの試験は、次のコマンドの出力で数えられる。

```sh
grep -c '#\[ignore = "touches the Metal device' crates/contract/src/metal_archive_repro_device_tests.rs
```

```text
5
```

unsafe の行と依存の記録の差は、ベースとの比べで 0 件。

```sh
git diff -U0 "$B" -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
git diff --stat "$B" -- Cargo.toml Cargo.lock deps-approved.toml
```

```text
0
```

2 つ目のコマンドの出力は空。
