# 失敗した起動の印の表（TASK-1576）の所在と本リポの現状

TASK-1576 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1576。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 失敗した起動の印の表（3/8）

### 所在

- ファイル: `crates/core/src/launch_failure_mark.rs`
- 公開のパス: `fandhe_silicon_core::launch_failure_mark`（feature の条件なし）

### 型と method

| 名前 | 内容 |
| ---- | ---- |
| `LaunchFailureMarks` | バッファごとの印の表。欄は非公開。錠を持たない |
| `observe` | 完了の値が `RuntimeError` のときだけ、渡した束縛のすべてに根の印を付ける |
| `check_launch` | 記録の時点の照らし。束縛に印があれば `PropagatedFailure { op }` を返す |
| `check_submission` | 投入の時点の照らし。起動ごとの束縛の列を受ける |
| `on_upload` | 全範囲の書き込みで印を消す。部分の書き込みは何もしない |
| `on_free` | 解放でそのバッファの印と行を除く |

### 振る舞い

- 表の鍵は device の識別子と id の組で、`size()` は使わない
- 束縛のどれにも印が無ければ `Ok(())` で、表を変えない
- 印があれば、束縛のすべて（`check_submission` は全部の起動の束縛）に伝わった印を付ける。根の印は消さない
- 全範囲は `dst_offset == 0` かつ `len` が `allocated_len` と等しいとき。比較は `u64::try_from` で行い、panic しない
- 全範囲の書き込みと解放は、そのバッファの印を消し、ほかのバッファの根の集合からも除く。空になった行は除かれる
- `Unknown` など `RuntimeError` 以外の完了の値では印を付けない

### 試験

- doctest 2 本（根の印の後の照らしと全範囲の書き込み・`Unknown` で印が付かないこと）
- module 内の試験 7 本（根の書き直しで伝わった印が消えること・解放で行が 0 になること・全起動への伝播・通常サイズの部分書き込みで印が残ること・複数の根の片方を書き直しても他方が残ること・別 device の同じ id が干渉しないこと・長さの極値で panic しないこと）

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --lib launch_failure_mark
cargo test -p fandhe-silicon-core --doc launch_failure_mark
```

## ロストと検査と印の順の関数（4/8）

`TASK-1576` の 4 段目。`crates/core/src/launch_failure_mark.rs` の同じ module に、順を 1 か所で固定する純粋関数を 2 つ足した。
公開のパスは `fandhe_silicon_core::launch_failure_mark::{admit_launch, admit_submission}`。`Device` の経路には配線しない。

| 名前 | 内容 |
| ---- | ---- |
| `admit_launch` | 起動の記録の時点。束縛を渡し、最後に `check_launch` の値を返す |
| `admit_submission` | 投入の時点。起動ごとの束縛の列を渡し、最後に `check_submission` の値を返す |

### 順

1. `lost` が `Some(generation)` なら `DeviceLost { generation }` を返す。`check_arguments` を呼ばず、表を変えない
2. `check_arguments` が `Err` ならそのまま返す。表を変えない
3. 最後に表の照らしの値を返す。束縛に印があれば `PropagatedFailure { op }`
- 引数と能力の検査（`entry_gate::admit_entry` を含む）は `check_arguments` の中で行う
- ロストの後は、`check_arguments` の値にも印にも依らず `DeviceLost` が返る
- 書き込みと解放は印で止めないので、この 2 関数を通さず `on_upload`・`on_free` を直に呼ぶ

### 試験

- doctest 3 本（ロストで `check_arguments` が呼ばれないこと・検査の失敗がそのまま返り表が変わらないこと・投入の列の 1 つの束縛の印で `PropagatedFailure` になること）
- module 内の試験 4 本（ロストが検査の実行と表の変更より先に返ること・検査の失敗がそのまま返り表が変わらないこと・印が無ければ通ること・印があれば `PropagatedFailure` になること）

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --lib launch_failure_mark
cargo test -p fandhe-silicon-core --doc launch_failure_mark
```

## 印の付け方と消し方の試験（5/8）

`TASK-1576` の 5 段目。公開のパスだけを使う統合試験を足した。期待はリテラルで書く。

- 所在: `crates/core/tests/launch_failure_mark_rules.rs`

### 試験（8 本）

| 確かめる動き | 内容 |
| ------------ | ---- |
| 書き直しで通る | 失敗した起動の出力を束縛する後続は止まり、出力の全範囲の書き込みの後は通る |
| 全束縛への伝播 | 止まった起動の束縛のどれか 1 つだけを束縛する起動も止まり、根の書き直しで通る |
| 入力の印 | 入力も束縛する後続は出力を書き直しても止まり、入力も全範囲で書き直すと通る |
| 部分の書き込み | 開始位置が 0 でない・短い・長い書き込みでは印が残る |
| 完了の値 | `RuntimeError` 以外の完了の値では印が付かない |
| 投入 | 1 つの起動の束縛に印があれば投入が止まり、ほかの起動の束縛だけの照らしも止まる |
| 解放 | 根の印のあるバッファの解放の後は、そこから伝わった印のバッファも通る |
| device | id が同じで device の違うバッファは印を共有しない |

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --test launch_failure_mark_rules
```

## ロストと起動の前の検査の順の試験（6/8）

`TASK-1576` の 6 段目。ロスト、引数と能力の検査、印の照らしの順を公開のパスだけで確かめる統合試験を足した。

- 所在: `crates/core/tests/launch_failure_mark_order.rs`

### 試験（5 本）

| 確かめる動き | 内容 |
| ------------ | ---- |
| ロストが先 | ロストの値があれば、印の有無と検査の結果に依らず同じ `DeviceLost` が返り、検査は呼ばれず表も変わらない。投入でも同じ |
| 検査の失敗と表 | 検査が失敗した起動は、束縛のどれにも印を伝えず、元の印も消さない |
| 失敗の種別 | 検査の失敗は `DeviceLost` と別の種別で返り、続く検査の通る起動は通る |
| 印は最後 | 検査が通ったときだけ印を照らす。印があれば `PropagatedFailure`、検査の失敗とロストはそれより先に返る。投入でも同じ |
| 止めた値 | `PropagatedFailure` の欄は `op` だけで、文にバッファの id・長さは載らない |

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --test launch_failure_mark_order
```

## スタブと故障の差し込みで印を確かめる試験（7/8）

`TASK-1576` の 7 段目。試験用の device と故障の差し込みの公開の口で得た完了の値・世代を、印の表と順の関数に渡して確かめる統合試験を足した。

- 所在: `crates/core/tests/launch_failure_mark_fault.rs`（feature `test-support`・`fault-injection` が要る）

### 試験（5 本）

| 確かめる動き | 内容 |
| ------------ | ---- |
| 実行時エラーの筋書き | 包みが返す `RuntimeError` で束縛に印が付き、後続は止まる。全範囲の書き込みで通り、根の解放で伝わった印も消える |
| 完了不明の筋書き | `Unknown` が返り、印は付かない |
| そのまま通す筋書き | 内側の `Complete` が返り、印は付かない |
| device | id が同じで device の違うバッファは印を共有しない |
| ロスト | 模擬のロストの後、device の世代を渡した `DeviceLost` が返り、検査は呼ばれず印の表も変わらない |

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --features test-support,fault-injection --test launch_failure_mark_fault
```

## 完了の条件の確かめ

本書の節は、本リポで観測できる値だけを書く。完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1576）。

### 名前の `git grep` の件数

`git grep -n -w '<名前>' -- crates/core` の行数（公開の型・口・試験の名前。基準の tree で引いた値）。メソッド名の `observe`・`check_launch`・`check_submission`・`on_upload`・`on_free` は `git grep -n 'fn <名前>' -- crates/core/src/launch_failure_mark.rs` の行数で、どれも各 1。

| 段 | PR | squash | 名前と件数 |
| -- | -- | ------ | ---------- |
| 2/8 | #22538 | `1f968820` | `PropagatedFailure` 45 |
| 3/8 | #22542 | `5e549ed7` | `LaunchFailureMarks` 50・試験 `propagated_roots_vanish_when_root_is_rewritten`・`free_removes_rows`・`check_submission_propagates_to_all_launches`・`partial_upload_keeps_marks`・`rewriting_one_of_multiple_roots_keeps_the_other`・`same_id_on_different_devices_is_independent`・`extreme_lengths_do_not_panic`（各 1） |
| 4/8 | #22550 | `3fd41fd6` | `admit_launch` 22・`admit_submission` 12・試験 `admit_lost_wins_without_running_check_or_touching_marks`・`admit_check_failure_is_returned_and_marks_unchanged`・`admit_passes_when_unmarked`・`admit_propagates_when_marked`（各 1） |
| 5/8 | #22555 | `0e6cea77` | `launch_failure_mark_rules.rs` の試験 8 本（各 1） |
| 6/8 | #22570 | `1f008ff7` | `launch_failure_mark_order.rs` の試験 5 本（各 1） |
| 7/8 | #22572 | `20f8be1b` | `launch_failure_mark_fault.rs` の試験 5 本（各 1）・`crates/core/Cargo.toml` の `[[test]]` の項目 `launch_failure_mark_fault` 1 |

引いた tree は `98daac72fb3d5b9448a583df7493a38a2bcbd593`。

### 試験の件数

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --test launch_failure_mark_rules` | 8 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --test launch_failure_mark_order` | 5 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --lib launch_failure_mark` | 11 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --doc launch_failure_mark` | 5 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --features test-support,fault-injection --test launch_failure_mark_fault` | 5 passed; 0 failed; 0 ignored |

2/8 で追従した既存の試験 10 本（`error_debug_format` 6・`error_display` 9・`error_failure_class` 5・`error_fields` 14・`error_non_exhaustive` 6・`error_non_exhaustive_eight` 1・`error_scope_capture` 11・`error_scope_nesting` 11・`error_types` 4・`failure_class_contract` 13）は、`--features test-support,fault-injection --test <名前>` でどれも 0 failed; 0 ignored。

### 差と run

| 項目 | 値 |
| ---- | -- |
| `#[ignore` の行頭の属性の数（`launch_failure_mark.rs` と 3 本の試験ファイル） | 0 |
| `#[ignore` の増減（各 squash の差の行） | 6 つの squash とも 0 |
| 依存の差（各 squash で `Cargo.lock`・ルートの `Cargo.toml`・`deps-approved.toml`） | 6 つの squash ともファイル 0 |
| `crates/core/Cargo.toml` の差 | 7/8 だけで `[[test]]` の 1 項目（4 行）。依存の欄の差は 0 |
| unsafe の差（各 squash の `crates` の追加・削除行で `unsafe` を含む行） | 6 つの squash とも 0 行 |
| CI の run | main の push の run `50317009289`（head `20f8be1b`。7/8 の squash）が success |

確かめた base は `afed8077975bb27a0f719a2983298fd295944ea0`。
