# 無害な変異体の検出の結果を数える道具（TASK-1083）の所在と現状の事実

無害な変異体の検出の結果を数える道具の現状について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1083。ポインタのみ）。spec の本文・値・規則は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

親 Issue は #1452。

## 段の表

| 段 | Issue |
| -- | ----- |
| 1/6 無害な変異体ごとの分類 | #14992 |
| 2/6 偽陽性率の下限・上限とラベル | #14993 |
| 3/6 経路ごとの合算と全経路で未達の読み | #14994 |
| 4/6 成功基準の集約と報告の書式 | #14995 |
| 5/6 集約を出すコマンドと境界の入力の試験 | #14996 |
| 6/6 完了の条件の確かめ | #14997 |

## 無害な変異体ごとの分類（1/6）

### 所在

| 物 | パス |
| -- | ---- |
| 分類の型と関数 | `measure/crates/detect/src/harmless.rs` |
| 数える組と結果の組の共通の検査 `check_pairs` | `measure/crates/detect/src/classify.rs` |

`classify::classify` と `harmless::classify_harmless` は同じ `check_pairs` を呼ぶ。

### 入力と分類

`harmless::classify_harmless` は `HarmlessInput` 1 件から `HarmlessClass` を返す純粋関数である。入力は `Ran` と `NotRun` の 2 形だけで、拒否・等価の形は無い。

| 入力 | 分類 |
| ---- | ---- |
| `NotRun { reason }` | `NotRun { reason }`（理由はそのまま写る） |
| `Ran`: どれかの組が `Positive` | `FalsePositive` |
| `Ran`: `Positive` が無く、どれかの組が `NotCompleted` | `Indeterminate` |
| `Ran`: すべての組が `Negative` | `Negative` |

`HarmlessClass::in_denominator` は `FalsePositive`・`Negative`・`Indeterminate` で真、`NotRun` で偽を返す。

### Err になる入力

`Ran` の入力は次の順に検査し、最初に当たったものを `DetectError` で返す（`classify` と同じ variant）。

| 入力 | variant |
| ---- | ------- |
| 数える組が空 | `EmptyCounted` |
| 数える組に重複 | `DuplicateCounted` |
| 数える組に無い組の結果 | `UnexpectedResult` |
| 同じ組の結果が重複 | `DuplicateResult` |
| 結果が無い組がある | `MissingResult` |

### 確かめ方

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib harmless`
- `make measure-verify`
