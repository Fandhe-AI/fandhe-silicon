# Metal の実機での試験の実行手順（TASK-19）

Metal の実機（Mac mini）の上で試験を流す回の手順を助けるスクリプトの振る舞いを案内する。
書くのは、本リポのスクリプトと回帰テストが示す振る舞いと、決定の所在のポインタだけ。
spec の本文と決定の内容は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

回の前後に人が行うこと、記録の作り方と戻し方は、private spec 側の記録に従う（`docs/spec/05-tasks.md` の TASK-19・TASK-28・TASK-2947。ポインタのみ）。本書は、本リポのスクリプトと検査の振る舞いだけを述べる。

## 所在

| 項目 | 所在 |
| ---- | ---- |
| タスクの中身と決定の記録 | private spec 側（`docs/spec/05-tasks.md` の TASK-19・TASK-28）。本リポには決定の内容・理由・経緯を置かない |
| 手順を助けるスクリプト | `scripts/metal-session.sh`（`probe` / `run` / `redact` / `scan`）。回帰テストは `scripts/test-metal-session.sh`（`make test-metal-session`） |
| 時計の 1 行の突き合わせ（形・置き場・probe の有無と形・取得不能・時間帯・電源・低電力・熱） | `scripts/test-perf-record-check.sh` の `clock:` で始まるケース。実物の 1 行は `measure/crates/clock-resolution/tests/clock_session.rs` |
| 回ごとの記録の形の検査 | `scripts/session-record-check.sh`。回帰テストは `scripts/test-session-record-check.sh`（`make test-session-record-check`）。記入例は [session-record.example.json](./session-record.example.json) |
| 回と run の記録の突き合わせの検査 | `scripts/perf-record-check.sh --session`（make ターゲットは無い）。回帰テストは `scripts/test-perf-record-check.sh`（`make test-perf-record-check`）。記録の並び（`<dir>/session.json` と `<dir>/runs/<ID>.json`）は [measurement-tool](./measurement-tool.md) の該当の表を指す |
| 実機の試験の CI での扱い | [ci-job-split](./ci-job-split.md) |
| 完了の条件との対応づけの記録 | 記録の正は private spec 側（`docs/spec/05-tasks.md` の TASK-19。ポインタのみ） |

`metal-session.sh` は設定を変えず、プロセスを止めず、`xcode-select` を呼ばない。読む・起動する・別のファイルへ書く、だけを行う。
値を含む記録（環境の値・ログ）は本リポに置かない。実ホスト名・アドレス・資格情報などの秘密情報は書かない（[security](../.claude/rules/security.md)）。

## コマンドの並び

1 回の回で、スクリプトを使う部分は次の順になる。`probe` は回の前と後の 2 回流す。回の終わりに、回の記録の `run_ids` を埋めてから、2 つの検査（形と突き合わせ）に通す。`<回のディレクトリ>` は回の記録（`session.json`）を置く場所で、値を含む記録を置くので本リポの作業ツリーの外を指す。回のディレクトリを作る親とその祖先は、実行者と root 以外が経路を差し替えられない場所に限る（どれも持ち主が実行者か root で、group・other が書けないか、`/tmp` のように sticky で、ほかの人が自分の項目の名前を変えられないこと。macOS の `$TMPDIR` や、実行者だけが書けるホームの下のディレクトリは満たす。`umask` は新しく作るものにしか効かず、既にある祖先は守らない）。macOS では、親に継承される拡張の ACL があると新しく作るディレクトリとファイルにも ACL が付き、検査は 2 で止める（拒む項目だけでも同じ）。作る前に `ls -lde <親のディレクトリ>` で親と祖先に ACL が無いことを確かめ、作った後も `ls -lde <回のディレクトリ>` で同じく確かめる（ACL があると mode の欄の末尾が `+` になり、`0: ...` のような番号付きの項目の行が続く。拡張属性も付いていると末尾は `@` になり、ACL は項目の行にだけ出るので、末尾の文字だけで判断せず項目の行が無いことも見る）。回のディレクトリは回ごとに新しく作り（前の回の出力先を使い直さない）、その中に `logs/`・`runs/`・`clock/` を作る。`mkdir` は名前が既にあれば失敗するので、これらの作成がすべて成功したときだけ先へ進む（例の `|| exit 1`）。新しく作ったディレクトリは自分だけが書けて名前が 1 つも無いので、probe のリダイレクトは必ず新しいファイルを作り、既にあるリンクや FIFO へは書かない。`set -o noclobber` は、同じ名前へ 2 回書く手違いを止めるための念のための設定。突き合わせの検査は、記録を置くディレクトリと記録を自分と root 以外が書き換えられると 2 で止めるので、回のディレクトリとその中のディレクトリ・記録は、group・other の書き込みのビットが付かない umask で作る。記録は環境の値を含むので、例では他人に読ませない `077` にする（`022` でも検査の条件は満たす。今の umask がもっと厳しければそのままでよい）。リダイレクトで作る probe もこの umask に従う。

```sh
umask 077
mkdir <回のディレクトリ> && mkdir <回のディレクトリ>/logs <回のディレクトリ>/runs <回のディレクトリ>/clock || exit 1
set -o noclobber
scripts/metal-session.sh probe > <回のディレクトリ>/logs/probe-before.json
scripts/metal-session.sh run --combination metal-mac-mini \
  --developer-dir <Xcode の Developer ディレクトリ> \
  -- cargo test -p fandhe-silicon-contract --features backend-metal
scripts/metal-session.sh probe > <回のディレクトリ>/logs/probe-after.json
scripts/session-record-check.sh <回の記録のパス>
scripts/perf-record-check.sh --session <回の記録のパス> [--clock <CPU の時計の 1 行のパス> ...] [<run の記録のパス> ...]
scripts/metal-session.sh redact <語の一覧> <ログ> <置き換え後のログ>
scripts/metal-session.sh scan <語の一覧> <置き換え後のログ>
```

### 1. `probe`（環境の値）

macOS の上でだけ動く（それ以外は終了コード 2。JSON を出さない）。読むだけのコマンドを 5 つ（`date -u`・`pmset -g`・`pmset -g batt`・`pmset -g therm`・`sysctl -n vm.loadavg`）呼び、必要な数値と決まった語だけを正規表現で取り出して JSON にする。
コマンドの出力は全文を流さないので、ホスト名・ユーザー名・プロセス名・識別子は出力に現れない。

| キー | 型 | 取り出し元 |
| ---- | -- | ---------- |
| `utc` | `YYYY-MM-DDTHH:MM:SSZ` | `date -u`（形と暦を検査する。`session-record-check.sh` の時刻と同じ形） |
| `power_source` | `ac` / `battery` / `ups` | `pmset -g batt` の先頭の `Now drawing from` の行 |
| `low_power_mode` | 真偽 | `pmset -g` の `lowpowermode`（0 / 1 のときだけ） |
| `thermal_warning` | 偽 | `pmset -g therm` に「警告の記録なし」の注記があるときだけ偽。注記が無ければ言い切れないので null |
| `loadavg` | 数 3 つ（各値は整数部 1〜6 桁、小数部は無しか 1〜3 桁。範囲の外は取れなかった値として null） | `sysctl -n vm.loadavg` |
| `reference` | オブジェクト | 回の記録の欄には入らない参考の値。`sleep_minutes`・`display_sleep_minutes`・`disk_sleep_minutes`（`pmset -g` の同名の行の整数） |
| `unavailable` | 文字列の配列 | 取れなかった値のキー名（`reference` の中は `reference.<名前>`） |
| `not_probed` | 文字列の配列 | 取らない欄（`resident_process_stopped`・`gui_login_state`）。スクリプトは触れない |

- 取れなかった値は null にして `unavailable` に名前を並べる。値が 1 つでも取れなければ、JSON を出したうえで標準エラーに `error: N value(s) unavailable` を出して終了コード 1 で終わる。既定値で埋めない
- `low_power_mode` は回ごとの記録の同名の欄と同じ型（真偽）で、同じ名前の欄に写せる

### 2. `run`（試験を流す）

| 引数 | 意味 |
| ---- | ---- |
| `--combination <name>` | 必須。環境変数 `FANDHE_SILICON_TEST_MACHINE_COMBINATION` に渡す。既定値を持たず、呼び出し側の環境の同名の変数も読まない。文字種は `[a-z0-9-]`・64 バイト以下 |
| `--permissions <csv>` | 付けたときだけ環境変数 `FANDHE_SILICON_TEST_PERMISSIONS` を設定する。付けないときは、呼び出し側の環境に同名の変数があっても取り除く。名前は `[a-z0-9-]`（64 バイト以下・16 個まで）をカンマで区切る。空は拒否 |
| `--validation-layer` | 付けたときだけ環境変数 `MTL_DEBUG_LAYER` と `MTL_SHADER_VALIDATION` をどちらも `1` にする。付けないときは、呼び出し側の環境に同名の変数があっても 2 つとも取り除く |
| `--gate-cell <id>` | 付けたときだけ環境変数 `FANDHE_SILICON_GEMM_GATE_CELL` に渡す（GEMM の門の run で流す 1 セルの識別名）。付けないときは取り除く。文字種は `[a-z0-9-]`・64 バイト以下・空は拒否。知らない識別名かどうかは枠が決める。1 セル = 1 プロセスなので、セルを回すループは呼び出し側が持つ |
| `--developer-dir <dir>` | `DEVELOPER_DIR` に渡す。省略時と空文字を渡したときは、呼び出し側の環境の `DEVELOPER_DIR`。どちらも無い・絶対パスでない・実在するディレクトリでないときは起動しない。既定の開発者ディレクトリは切り替えない |
| `--no-caffeinate` | 付けたときだけ `caffeinate -i` を使わない。既定は `caffeinate -i` の下で起動する。`caffeinate` が見つからず `--no-caffeinate` も無いときは起動しない（終了コード 2）。`--caffeinate` は受け付けない |
| `--` 以降 | 起動するコマンドと引数。配列のまま `exec` する（連結も `eval` もしない）。終了コードは起動したコマンドのもの |

- 環境変数の名前と受ける値は `crates/core/src/test_frame/setting.rs` が定める。試験の枠は `FANDHE_SILICON_TEST_MACHINE_COMBINATION` が未設定のとき「未実施」を返し、`FANDHE_SILICON_TEST_PERMISSIONS` が未設定のとき許可は 0 件として扱う（公開テスト: `crates/core/tests/test_frame_decide.rs` の `unset_combination_is_not_configured`・`unset_and_empty_permissions_mean_none_granted`）。試験の枠の現状は [test-frame](./test-frame.md)
- 門の run の 1 セルを検証レイヤーの下で流す例: `scripts/metal-session.sh run --combination metal-mac-mini --validation-layer --gate-cell g6-sq512-f32 -- cargo test -p fandhe-silicon-contract <腕の試験>`（`<腕の試験>` は各腕のタスクが置く。枠は [gemm-test-inputs](./gemm-test-inputs.md)）
- 組み合わせの名前の正は `crates/core/src/test_frame/combination.rs`
- feature の組は `scripts/build-profiles.sh` を指す

### 3. 回の記録の形の検査

回ごとの記録は JSON 1 ファイル。欄の一覧・値の形・`resident_process_stopped` と `gui_login_state` の値の一覧の正は `scripts/session-record-check.sh` の定数表で、本書には複製しない（記入例は値がすべてダミー）。

```sh
scripts/session-record-check.sh <記録のパス>
```

- 終了コード 0 が合格、1 が違反、2 が誤用・前提の不足
- 欄の集合・型・値の形を見る。JSON を解く段で、整数は数に変える前に 20 桁までに限り、超えれば違反（`owner_answer` を含むすべての整数に当たる桁数の制限で、極端に長い整数の変換に時間をかけない）。値の範囲はこれと別に欄ごとに見る（`owner_answer` は正の整数であることだけを見るので、20 桁までなら u64 の最大を超える値も通る）。`resident_process_stopped` と `gui_login_state` は、値の一覧に在る語だけを受ける（一覧に無い語は違反。値の一覧は private spec 側の記録に従う。`docs/spec/05-tasks.md` の TASK-19。ポインタのみ）。専有が成り立ったか、採るかどうかは見ない
- 入力の値と、表に無い欄の名前は出力に出さない
- `<記録のパス>` で渡した記録は、パスを OS の規則で解決して（解決できなければ 2）実体の身元を控え、リンクを解いた実体の親ディレクトリを開いて持ち、その持ち主が自分か root で group・other の書き込みのビットが無く（sticky でも同じ）、macOS では拡張の ACL が無いときだけ読む（満たさなければ 2）。その直下の名前を lstat で通常のファイルと確かめ、リンクをたどらず・待たずに開いた記述子を fstat で型と身元をもう一度確かめ、そのファイル自体も同じ条件（持ち主・書き込みのビット・ACL。持ち主と書き込みのビットは開く前のメタデータでも見る）を満たすときだけ読む（満たさなければ 2。大きさの違反の 1 より先に出す）。置き場のディレクトリは読み取りの権限が無く検索の権限だけがあっても、検索だけの記述子で開いて読む
- `<記録のパス>` の代わりに `--input-fd <番号>` を渡すと、呼び出し側が開いて渡した記述子（パイプでもよい）から終わりまで読む（通常のファイルかどうかは見ない）。番号は 3 以上の 10 進（先頭のゼロは付けてよい。0 は検査の本体を渡すのに使うので読めず、1・2 は出力。ほかの値・数でない値・開いていない記述子は 2 で、値は出さない。引数の解析の誤りも、入力の値を含まない固定の文言で 2）。`perf-record-check.sh --session` が 1 回だけ読んだバイト列を渡すための口で、パスと同時にも、2 回以上も渡せない（2）。`-` で始まるパスは `--` の後に置く（`scripts/session-record-check.sh -- <記録のパス>`）

### 4. `run_ids` を埋めて突き合わせる

回の終わりに人が行うのは 1 手順で、回の記録と同じディレクトリの `runs/` にある run の記録のファイル名から `.json` を除いた ID を、回の記録の `run_ids` に書く。run の記録が無い回は `run_ids` を空の配列 `[]` のままにする。書いたあと、3 節の形の検査を通し、続けて突き合わせの検査を流す。

```sh
scripts/session-record-check.sh <回の記録のパス>
scripts/perf-record-check.sh --session <回の記録のパス> [<run の記録のパス> ...]
```

- 終了コード 0 が合格（`session: eligible`）、1 が除外、2 が誤用・前提の不足
- 回の記録は `--clock` の有無によらず上限（形の検査と同じ 1 MiB。超えれば形の検査を起動せず 1）つきで 1 回だけ読み、そのバイト列をパイプで形の検査（`session-record-check.sh --input-fd <番号>`）に渡して、判定にも同じバイト列を使う（パスを開き直さないので、形の検査の後に記録を差し替えられても、検査を通っていない内容で判定しない）。`--clock` の有無によらず、回のディレクトリ（それ自体のリンクはたどる）を記述子で 1 回だけ開いて持ち、回の記録と `runs/` をその記述子から参照する。回の記録はその直下のリンクでない通常のファイルに限り（リンク・FIFO などは 2）、置き場とファイル自体の権限を確かめてから（権限の 2 は大きさの違反より先に出す）読む
- `run_ids` の ID のうち、回の記録の隣の `runs/<ID>.json` が通常のファイル（リンクでない）として無いものがあれば `session: excluded: run-record-missing` を出して 1 で終わる。標準エラーには `run_ids[N]` の番号だけを出し、ID の値は出さない。ファイルの中身は読まない
- 渡した run の `run_id` が `run_ids` に無ければ、その run は `excluded: not-in-run-ids`（1）。`run_ids` が空の回に run を渡したときも同じ。`runs/` にあるのに `run_ids` へ書き忘れた run は、渡したときにここで落ちる
- `run_ids` が空で run を渡さなければ合格
- `--clock` に CPU の時計の分解能の 1 行（bin `clock-resolution` の出力。TASK-2950）を渡すと、run の行の後に `clock N: eligible` または `clock N: excluded: <理由>` を出す（N は `--clock` の並び順）。渡さなければ `logs/` は読まず、`clock N:` の行も出さない。回の記録と `runs/` の置き方と権限の条件は `--clock` の有無によらず同じで、`--clock` を渡さない呼び出しにも当たる（回の記録がリンクや FIFO なら 2、`runs/<ID>.json` がリンクなら欠け、置き場やファイルを他人が書き換えられる・検索できないなら 2）。このため、これらの条件が入る前の版で通った置き方でも、結果が変わりうる。`--session` なしの `--clock` は誤用（2）
- 回のディレクトリの並びは `<dir>/session.json`・`<dir>/runs/<ID>.json`・`<dir>/clock/<名前>.json`・`<dir>/logs/probe-before.json`・`<dir>/logs/probe-after.json`。`--clock` のファイルは `<dir>/clock/` の直下の通常のファイルでなければならず（`clock/` はリンクでない実体のディレクトリに限る。ファイル自体もリンクでない通常のファイルに限り、同じ `clock/` の中の通常のファイルを指すリンクでも不可。親のディレクトリは、リンクを解いた実体が `clock/` と同じかで照らす）、違えば出力の前に 2 で止まる
- 時計の 1 行の中身は 1 行（末尾の改行は 1 つまで。CR を含まない）でなければならず、整形し直した複数行は `invalid-shape`。大きさの上限は run の記録の 8 MiB でなく、書き出しの形から出した時計の 1 行の上限（約 30 MB。差の組が高々 999,999 個で 1 組 30 バイトまで）で、超えるものは `invalid-shape`。JSON として展開する前に、同じく書き出しの形から出した構造の上限（オブジェクトは 1 つ・入れ子は 3 段・配列は 1,000,000 個まで・カンマは 1,999,998 + 16 個まで・文字列は 32 個まで・数値は 20 桁まで）を字句で数え、超えるものも `invalid-shape`（展開でメモリを使い切らせない）。書き出しは逃がしを出さないので、バックスラッシュを含む・閉じていない文字列も `invalid-shape`（数え上げは入力の長さに線形）
- `--clock` と run を混ぜて渡したときは、読めない・JSON として解けない run もその run の `invalid-shape` にして、時計の行の判定を続ける（記述子が尽きたときと、置き場のディレクトリを他人が書き換えられるときは 2 で止める）。run の記録は、渡したパスを OS の規則で解決して（無い途中の要素の後の `..` を畳まない。通常のファイルの後の `/` は解決できず 2）実体の身元を控え、リンクを解いた実体の親ディレクトリを開いて持ち、その直下の名前を lstat で通常のファイルと確かめてから、リンクをたどらず・待たずに開き、同じ記述子で通常のファイルと身元を確かめてから読む（FIFO などに差し替えられても止まらない）
- `--clock` があるとき、上の回のディレクトリの記述子から `clock/`・`logs/` も参照する（回の記録・`runs/`・`clock/`・`logs/` をすべて同じ記述子から引く）。回の記録はその直下のリンクでない通常のファイルに限り（違えば 2）、開いて記述子を持ったまま時計の行の置き場を確かめてから（置き場の誤用の 2 を、回の記録の大きさなどの違反より先に出す）、上限つきで 1 回だけ読んだバイト列をパイプで形の検査（`session-record-check.sh --input-fd <番号>`）に渡し、判定にも同じバイト列を使う（ファイルを作らない）。`runs/` も `<ID>.json` もリンクをたどらない（リンクの先の run の記録は無いものとして回を除外する）。`--clock` のパスの親は OS の解決の順で開き、持っている `clock/` と同じディレクトリであることを照らす。回の記録・時計の行・probe は、開く前に lstat で型を見て（リンク・装置・FIFO などは開かない）、リンクをたどらず・待たずに開き、型の判定は開いた記述子の fstat を正にして、その記述子の中身だけを読む（名前を開き直さない。開く前の確かめと開くまでの間に別の種類のものへ差し替えられたら、時計の行と回の記録は 2、probe は `probe-missing`。開けない時計の行はその行の除外）。時計の行は置き場の検査のときに開いて読むまで記述子を持つので、`--clock` は 1 回に 64 まで（超えれば 2。ファイルやディレクトリを開くときに記述子が尽きたときも、run の記録を混ぜて渡したときを含めて、入力の欠けや違反と区別して 2。判定の行は貯めて最後にまとめて書き、記述子が尽きて止まるときは途中までの行も標準出力に出さない）。probe は 16 KiB まで（超えれば `probe-invalid`）で、回との突き合わせ（`no-session` から `outside-session-window` まで）を通った行でだけ読む。どの記録も、JSON を解く段で整数は数に変える前に 20 桁までに限り、超えれば形の違反にする（極端に長い整数の変換に時間をかけない桁数の制限。値の範囲はこれと別に欄ごとの検査で見る）。記録を読むディレクトリ（回のディレクトリ・`runs/`・`clock/`・`logs/`、パスで渡した run の記録と回の記録のリンクを解いた実体の親）と、採否に使うファイル（回の記録・run の記録・時計の行・probe。開く前のメタデータと開いた記述子の両方で見るので、読み取りの権限が無く開けないものも見落とさない。macOS で読み取りを拒む ACL のために開けないものは、中身を読まずに名前から ACL を見て 2）は、持ち主が自分か root で group・other の書き込みのビットが無く（sticky でも同じ）、macOS では拡張の ACL が無い（拒む項目だけの ACL でも同じ）ことを確かめ、満たさなければ入力の違反と区別して 2 で止める（型を確かめてから開くまでの間に、他人に名前を装置などへ差し替えさせず、`runs/` や `logs/` に名前を足させず、ディレクトリに書けない他人にファイルの中身を書き換えさせない。macOS の既定の umask 022 で作ったファイルとディレクトリは満たす）。名前の一覧は読まないので、読み取りの権限が無く検索の権限だけがあるディレクトリも検索だけの記述子（Linux は `O_PATH`、macOS は `O_SEARCH`）で開いて使い、`run_ids` の実在の確かめに使う `runs/<ID>.json` も、位置引数で渡さなくても同じ権限の条件で見る（満たさなければ 2）。検索できず名前を確かめられないときは欠け（`run-record-missing`・`probe-missing`）や、`--clock` と混ぜた run の除外にせず 2 で止める。守るのは、置き場の確かめと読みの間に名前を別のものへ差し替えられても、置き場の直下で開いた通常のファイルの中身しか読まないことまでで、回のディレクトリに書ける者がファイルの中身を書き換えることは防がない（回のディレクトリは測る人のものを前提にする）。`logs/` も同じくリンクでない実体のディレクトリに限り、その直下のリンクでない通常のファイルでない probe は `probe-missing`
- 時計の 1 行の除外の理由は次の順に見る: `invalid-shape`（形・JSON として読めない・置き場を確かめた後に開けない場合を含む。その行だけを除外し、次の行の判定は続ける）・`session-excluded`・`duplicate-run-id`（別の `--clock` の行または渡した run と同じ run_id）・`no-session`・`session-mismatch`・`in-run-ids`（時計の行の run_id は回の `run_ids` に載らない）・`outside-session-window`・`probe-missing`（前後どちらかの probe が `logs/` の直下の通常のファイルとして無い）・`probe-invalid`（JSON として読めない・欄の欠けや型の違い・表に無い欄がある〔欄の集合は `utc`・`power_source`・`low_power_mode`・`thermal_warning`・`loadavg`・`reference`・`unavailable`・`not_probed` の 8 つと完全に一致〕。`reference`〔`sleep_minutes`・`display_sleep_minutes`・`disk_sleep_minutes` の 3 つのキー（順は問わない）で、値は 0 以上 u64 の上限以下の整数または null。負の数や上限を超える数は `probe-invalid`〕・`unavailable`・`not_probed`〔`resident_process_stopped`・`gui_login_state` の 2 つ（順は問わない）。ほかの名前・欠け・重複は矛盾として退ける〕の欄と型も見る）・`unavailable-field`（probe の `unavailable` が空でない・必須の値や `reference` の値が null・時計の行の `repo_commit` が null）・`outside-probe-window`（前の probe の `utc` <= 開始 かつ 終了 <= 後の probe の `utc`）・`power-not-ac`・`low-power-mode`・`thermal-warning`。比べる値が欠ける除外を先に置き、欠けた値を通さない
- 一部の run だけを渡しても検査できる。渡した run の集合と `run_ids` の集合の一致は見ない
- ディレクトリは走査しない。`runs/` にある、`run_ids` に載っていないファイルは無視する。パスは回の記録の場所から決まり、cwd に依らない。`--clock` の有無によらず、`runs/` は回の記録のパスの親を OS の解決の順で開いた記述子から開く（途中のリンクの後の `..` を字句で畳んだ先の `runs/` は見ない）。`run_ids` が空の回は `runs/` を開かず、権限も確かめない
- 低電力・中断による回の除外は、`run-record-missing` より先に出る
- 記入例（[session-record.example.json](./session-record.example.json)）は隣に `runs/` を持たないので、直接渡すと `run-record-missing` になる。並びの作り方は [measurement-tool](./measurement-tool.md) を指す
- 記録を持ち帰る前の確認として、値を含む記録は本リポに置かない（所在の節のとおり）

### 5. `redact` / `scan`（置き換えと検索）

```sh
scripts/metal-session.sh redact <語の一覧> <入力> <出力>
scripts/metal-session.sh scan <語の一覧> <ファイル>...
```

語の一覧は、1 行に「語 TAB 印」（UTF-8・BOM なし・1 MiB 以下）。印は `<` + `[A-Za-z0-9-]+` + `>` の形だけを受ける（機材の別名に英大文字を含んでよい。空白・記号・山括弧の入れ子・空は拒否）。例（作り物）:

```text
example-host<TAB><example-machine>
example-dir<TAB><example-place>
```

- 一覧は git の作業ツリーの外に置く（中にあると拒否する。条件は下）。語と印の対応（どの語をどの印にするか）は一覧が持ち、スクリプトは既定の印を持たない
- 拒否する一覧（終了コード 2）: 空・空行だけ、TAB の無い行（印なし）、形の違う印、IP アドレスや UUID の形をした印、空または空白だけの語、同じ語の重複（印が同じでも別でも）、印の中に語が含まれる（置き換えの後の検索が必ず残りを見つけるため。形の置き換えの予約の印 `<ip>`・`<uuid>` の中に含まれる語も同じ）。空行は読み飛ばす。予約の印を一覧の印として使うのは許す（人が値を一覧に足して同じ印にできる）
- 一覧の実パスの親ディレクトリが git の作業ツリーの中（`.git` の中、別の worktree、別のリポジトリを含む）にあるとき、または祖先に `.git` があるときは、一覧も `redact` の出力先も拒否する（終了コード 2）。シンボリックリンクは実パスで判定する。ハードリンクは検出しない
- 語は固定の文字列で、正規表現として解釈しない。大文字小文字を区別するので、表記の揺れは別々の語として並べる。重なる語は長い方を先に置き換える
- `redact` は語を一覧の印に置き換え、そのあとで形で拾う値（下）を決まった印に置き換えて、入力とは別の新しいファイル（権限 600）へ書く。出力が既に在る（リンクを含む）・出力の置き場が無いときは、何も書かずに終了コード 2 で終わる。置き換えの結果に語か形が残る場合（印との境目で語ができる場合、置き換えで前後の文字が印に変わって別の形が現れる場合）は、書かずに終了コード 1 で終わる（残った形は種類ごとの件数と行番号を標準エラーへ出す。値は出さない）。バイナリ・UTF-8 でない入力・通常ファイルでない入力・64 MiB を超える入力は終了コード 1
- `scan` は 1 つ以上のファイルに、語の一覧の語と、下の「形で拾う値」が残っていないことを確かめる。残っていれば終了コード 1。バイナリを含むファイルも対象にする
- 形で拾う値（前もって値を知らないもの）は、IPv4 アドレス・IPv6 アドレス・UUID の 3 種。`scan` は語の一覧の有無にかかわらず常にこの 3 種も探し、検出を切るオプションは無い。**`redact` は語の置き換えのあと、`scan` と同じ判定で拾った範囲を、IPv4・IPv6 は `<ip>`、UUID は `<uuid>` に置き換える**（切るオプションは無い）。標準出力には語の置き換えの件数（`ok: replaced N occurrence(s)`）に続けて、種類ごとの置き換えの件数と先頭の行番号（20 行まで）を `replaced N ipv4-shaped value(s) on line(s) ...` の形で出す。値も印も出さない
- 形は取りこぼすより**置き換えすぎる**側に倒す。置き換えすぎた行（版の番号の 4 つ組が `<ip>` になる、2 桁の組が 8 つ以上続く並びが `<ip>` になる、など）は止まらずに置き換わる。件数と行番号が出るので、人が元のファイルと見比べて、置き換えすぎを確かめる（除外の指定は無い）。IPv6 の候補が直前の 16 進の文字を取り込んで切り分けが一意にできないとき（`src:` や `IPv6:` の直前の文字が 16 進のとき。例: `IPv6:` の直後のアドレスは、ラベルの末尾の `6` まで）は、ラベルの末尾の文字が失われても値が残らないよう、候補の全体（先頭と末尾の単独のコロンを除く）を置き換える。IPv6 の末尾に IPv4 が続く形のように種類をまたいで重なる範囲は、1 つの印にまとめる。拾うものと拾わないもの（拾うもの = 置き換わるもの）:

    | 種類 | 拾う（`<ip>`・`<uuid>` に置き換わる） | 拾わない（そのまま残る） |
    | ---- | -------------- | -------- |
    | IPv4 | 前後が何であっても、0〜255 の 1〜3 桁の数（先頭ゼロつきを含む）が 4 つドットでつながっている部分。版の番号の 4 つ組・5 つ組の先頭の 4 つ組、ポートをドットで連結した形、英数字が直前に付く形、4 桁以上の数字の一部（4 桁の数の後ろ 3 桁から始まる 4 つ組）も置き換わる | 3 つ組以下、各部が英字、ドットが続けて 2 つ、ドットの前後に空白がある形、全角の点で区切った形 |
    | IPv6 | 16 進数とコロンだけの区間のうち、その中の連続した一部が IPv6 の形になるもの。`::` を含む 1〜7 組または 8 組ちょうどの表記、`::` の無い 8 組以上の並び（9 組を含む。16 進で終わるラベル〔`src:` など〕の直後のアドレスもここで止まる）、`::` のどちらかの側に正しい組が接する並び（`::` が 2 つ以上の並びを含む）。`addr:` や `IPv6:` の直後、末尾に区切りのコロンが付く形、ゾーン付き、角括弧とポート付き、2 桁 8 組の EUI-64、`a::b`、識別子につながっていない `::a`、数字を含む 1 組の `::1`・`x::1` も置き換わる。2 桁の組が 8 つ以上続く並び（フィンガープリントなど）も置き換わる | 時刻（`12:34:56`）、6 組の MAC アドレス、7 組以下で `::` の無い並び、前後の両方が語の文字に接する `::`（`std::fmt::Display` など）、Rust のパスの `::`（`::` と英字だけの 1 組〔a〜f〕の形で、その組の外側に g〜z・下線が直接つながるもの。`>::drop`・`<T as Trait>::from`・`Foo::<T>::bar`・`std::{fmt}`・`alloc::{vec}` など。英字だけで `::` が 2 つ以上の並びは、前後のどちらかが識別子の文字なら拾わない）、全角のコロン。限界: この線引きで、`::dead` のような英字だけの 1 組が識別子の文字に直接つながっているアドレスの形も置き換わらない |
    | UUID | ハイフンつきの 8-4-4-4-12 の並びが**含まれて**いれば置き換わる（その並びの前後に何が付いていても。先頭の組が 8 桁に満たない並びは置き換わらない） | ハイフンなしの 32 桁（コミットのハッシュや SHA-256 と区別できず、持ち帰るログのほとんどが止まるため）、桁数の足りない並び |
- 置き換えの範囲は、検出した一致より広い。元の値の断片を印の隣に残さないため、一致が成立した後で次のように伸ばす（検出の判定は `scan` と同じで、伸ばすのは `redact` の置き換えだけ）:
    - IPv4: 一致を含む、数字とドットの連続した並びの全体を 1 つの `<ip>` にする（直前に数字が付く形、5 つ組以上、英数字に続く形、ポートをドットで連結した形のポートも含む）。並びの端のドット（文の終わりのピリオドなど）は含めない。コロンで区切られたポートは残る
    - UUID: 一致を含む、16 進数字とハイフンの連続した並びの全体を 1 つの `<uuid>` にする（前後に 16 進数字が付く形、UUID が連結した形を含む）。並びの端のハイフンと、`0x` の接頭辞は含めない
    - IPv6: アドレスの直後の `%` に続くゾーンの名前（英数字・`_`・`.`・`-` の連続。`%25` の形を含む）も `<ip>` に含める。ゾーンの名前が無い `%` は残る
    - 伸ばした範囲が隣の一致と重なるときは 1 つにまとめる。伸ばすのは数字・ドット、または 16 進数字・ハイフンの連続だけなので、時刻・Rust のパスの `::`・前後の普通の語は巻き込まない（回帰テスト `redact shapes: each form becomes its mark`・`redact shapes: output matches the expected text exactly`）
- **語の一覧に書けない語**: 予約の印 `<ip>`・`<uuid>` や一覧の印の中に現れる語（`i`・`p`・`u`・`d`・`ip`・`id`・`ui`・`uid`・`uuid` など）は一覧に書けず（`redact`・`scan` とも終了コード 2）、したがって**置き換えも検索もされない**（回帰テスト `redact shapes: the word '...' cannot be listed (redact)`・`(scan)`）
- 置き換えの後に別の形が現れて書けない（終了コード 1）ときは、標準エラーの行番号で元のファイルを見て、その並びを語の一覧に印つきで足してやり直す。語の置き換えが先に働くので通る（回帰テスト `redact shapes: a shape revealed by the replacement is refused`・`redact shapes: adding the revealed sequence to the list lets the rerun pass`）

- **`redact` と `scan` が通っても、形で拾えない値は残りうる**（上の「拾わない」のほか、別の綴り・分割された値。ハイフンなしの 32 桁の UUID や全角の区切りは置き換わらない）。語の一覧に載せた語だけが確実に消える。`redact` のあとは必ず `scan` で確かめる
- 形で拾えない値・語の一覧の漏れが `scan` や人の目で見つかったときは、その値を語の一覧に印つき（例: `<example-address>`）で足して `redact` をやり直す。値は固定の文字列として置き換わり、一覧を付けた `scan` が検出する（回帰テスト `flow: ...`）
- 標準出力・標準エラーに語も印も形で拾った値も出ない。出すのは件数と（形は種類ごとの件数）、ファイルの順番と行番号（20 行まで）だけ

## 振る舞いと回帰テスト

`make test-metal-session` のケース名の接頭辞と、`make test-session-record-check`・`make test-perf-record-check` のケース名で示す。

| 振る舞い | 確かめるケース |
| -------- | -------------- |
| `probe` が決まった入力から決まった JSON を出す | `probe: values from fixed input`・`probe: time comes from date` |
| コマンドが混ぜた余計な文字列を出力に出さない | `probe: noise from commands not echoed` |
| 取れない値・範囲外の値・不正な時刻を null と一覧で示し、1 で終わる | `probe: ... unavailable`・`probe: ... exits 1`・`probe: all values null and listed` |
| 読むだけのコマンドしか呼ばない | `probe: only read-only queries issued`・`probe: never calls xcode-select` |
| macOS 以外では 0 を返さない | `probe: non-macOS fails` |
| `run` が環境変数と `DEVELOPER_DIR` を子に渡す | `run: env reaches child`・`run: env developer dir reaches child` |
| 組み合わせの既定を持たない | `run: no default combination even if the caller's env has one` |
| 許可は明示したときだけ渡す | `run: caller's permissions not passed on`・`run: permissions passed when given` |
| `DEVELOPER_DIR` が実在しないときは起動しない | `run: missing developer dir`・`run: developer dir required`・`run: child not started ...` |
| 空の `--developer-dir` は環境の値に回る | `run: empty developer dir option falls through to required` |
| `xcode-select` を呼ばない | `run: never calls xcode-select` |
| 既定で `caffeinate -i`、`--no-caffeinate` で外す、無ければ起動しない | `run: caffeinate -i wraps the command by default`・`run: caffeinate not called with --no-caffeinate`・`run: missing caffeinate refuses to start`・`run: the old --caffeinate option is misuse` |
| 終了コードの伝播 | `run: child exit code propagates`・`run: exit code propagates through caffeinate` |
| 空白・`;`・`$()` を含む引数が 1 つの引数のまま渡る | `run: odd arguments arrive as single arguments`・`run: nothing was evaluated` |
| 検証レイヤーと門のセルは明示したときだけ渡す | `run: validation layer variables reach child`・`run: gate cell reaches child`・`run: caller's validation and cell not passed on` |
| 不正な値・引数を拒否する | `run: bad gate cell ...`・`run: gate cell over 64 bytes`・`run: bad combination ...`・`run: bad permissions ...`・`run: unknown option` |
| `redact` が語ごとの印に置き換え、入力を変えない | `redact: replaces words`・`redact: each word gets its own mark`・`redact: input is not modified` |
| 既存の出力を上書きしない | `redact: existing output is not overwritten`・`redact: output symlink is refused` |
| 語が固定の文字列として扱われる | `redact: words are fixed strings, not regexes`・`scan: regex characters in words are literal` |
| 置き換えの後に語が残るなら書かない | `redact: a word formed at the mark boundary is refused`・`scan: finds remaining words` |
| 出力に語も印も出ない | `redact: replaces words`・`scan: finds remaining words` |
| 件数と先頭の行番号が正しい | `scan: many matching lines`・`scan: several matches per line counted once per line` |
| 印が英大文字を受け、形の違う印は拒否のまま | `marks: ...`・`words: malformed mark ...` |
| IPv4・IPv6・UUID の形を種類ごとの件数と行番号で止める（値は出さない）。誤検出の範囲を固定する | `shapes: each kind reports its own lines`・`shapes: look-alikes and unsupported spellings pass`・`shapes: words and shapes are both reported` |
| 形で拾えない値を一覧に足して `redact` をやり直すと置き換わる | `flow: ...` |
| 長い 1 行・コロンやドットだらけの入力でも結果が正しい | `perf: ...` |
| `redact` が IPv4・IPv6 を `<ip>`、UUID を `<uuid>` に置き換え、種類ごとの件数と行番号だけを出す（語が先。重なる範囲は 1 つの印） | `redact shapes: each form becomes its mark`・`redact shapes: output matches the expected text exactly`・`redact shapes: words and a shape on one line`・`redact shapes: overlap with a word leaves the rest as text`・`redact shapes: every hit form is replaced and counted per kind` |
| 置き換えの後の `scan` が通る。拾わない形は置き換わらない | `redact shapes: scan passes ...`・`redact shapes: look-alikes are not replaced ...`・`redact shapes: look-alike text is unchanged ...` |
| 置き換えの範囲が一致を含む並びの全体（数字とドット、16 進とハイフン、ゾーン）で、断片が残らない。普通の語・時刻・コロン区切りのポートは残る | `redact shapes: output matches the expected text exactly` |
| 置き換えの結果に形が残る（前後の文字が印に変わって現れる）なら書かずに 1 で終わる | `redact shapes: a shape revealed by the replacement is refused`・`redact shapes: nothing is written for the refused case` |
| 予約の印を一覧の印にできる。予約の印の中に含まれる語の一覧は拒否する（置き換えも検索もされない） | `redact shapes: a list may use the reserved mark`・`redact shapes: the word '...' cannot be listed ...`・`redact shapes: a word inside the reserved ...` |
| 書けなくなった並びを一覧に足してやり直すと通る | `redact shapes: adding the revealed sequence to the list lets the rerun pass`・`redact shapes: scan passes after the rerun ...` |
| 多数の行・大きな入力でも結果が正しい（`scan` と `redact`） | `shapes: many shaped lines`・`shapes: 60 MiB input finds ...`・`redact shapes: 60 MiB ...`・`perf: redact ...` |
| 一覧の形の拒否（印なし・形の違う印・重複・印に語が含まれる・空） | `words: ...` |
| 作業ツリーの中の一覧と出力先の拒否 | `words: ... inside a git work tree refused`・`words: file in another worktree refused`・`words: file inside the .git directory refused`・`words: ancestor with a .git entry refused ...`・`redact: output inside ... refused` |
| 入力の種類と大きさの拒否 | `input: ...` |
| 環境変数の名前と組み合わせの名前が Rust 側と揃う | `sync: ...` |
| 回の `run_ids` と run の記録の突き合わせ（所属・実在・空の回） | `scripts/test-perf-record-check.sh` の `session: run_id not in run_ids`・`session: empty run_ids and no run`・`session: empty run_ids with a run`・`session: missing run record`・`session: subset of runs is enough`・`session: extra file in runs is ignored`・`session: runs entry is a directory`・`session: relative paths from another cwd` |
| 回ごとの記録の形の検査 | `scripts/test-session-record-check.sh` の `set:`・`type:`・`form:`・`word:`・`input:`・`misuse:`・`secret:`・`sync:` |

## 確かめ方

```sh
make test-metal-session
make test-session-record-check
make test-perf-record-check
scripts/session-record-check.sh docs/session-record.example.json
```

`scripts/metal-session.sh` を変更したら `make test-metal-session` を通す。`make test-perf-record-check` は CI の `deny` ジョブが呼ぶ。回帰テストは、自分を動かしている bash でスクリプト本体を起動する。
CI は `test-hooks` ジョブ（ubuntu・macOS）が呼ぶ。`test-hooks` ジョブの macOS では、`/bin/bash`（標準の 3.2）で `scripts/test-session-record-check.sh` と `scripts/test-metal-session.sh` を直接実行する step もある（check 名は増えない。[ci-job-split](./ci-job-split.md)）。

## 関連

[ci-job-split](./ci-job-split.md)・[measurement-tool](./measurement-tool.md)・[measurement-record](./measurement-record.md)・[test-frame](./test-frame.md)・[security](../.claude/rules/security.md)・[spec-confidentiality](../.claude/rules/spec-confidentiality.md)
