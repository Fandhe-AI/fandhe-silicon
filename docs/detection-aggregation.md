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

## 偽陽性率の下限・上限とラベル（2/6）

### 所在

| 物 | パス |
| -- | ---- |
| 閾値・ラベルの関数・集計 | `measure/crates/detect/src/false_positive.rs` |
| 判定不能の理由の定数 | `measure/crates/detect/src/rate.rs` |

### 閾値の定数

`FALSE_POSITIVE_THRESHOLD` は `Fraction { 1, 20 }` の定数で、呼び手は読めるが変えられない。差し替える口は無い。

### false_positive_label

`Bounds` を閾値と比べる。`rate::label` とは比べる向きが違う。

| 入力 | 返し |
| ---- | ---- |
| どちらかの分母が 0 | `Err(ZeroDenominator)` |
| 上限 <= 閾値 | `Ok(Ok)` |
| 下限 > 閾値 | `Ok(Ng)` |
| ほか | `Ok(Indeterminate { reason: REASON_BETWEEN_BOUNDS })` |
| 積があふれた | `Err(Overflow)` |

上限がちょうど閾値なら `Ok`、下限がちょうど閾値でも `Ng` にならない。

### judge_false_positive

`HarmlessClass` の列を受けて `FalsePositiveResult` を返す。

| 項目 | 動き |
| ---- | ---- |
| 数える欄 | 誤検出・陰性・判定不能。分母はこの 3 つの和 |
| `NotRun` | 分母に入れず、理由の昇順の件数だけ持つ |
| 分母が 0 | `Err` にならず、`bounds` は `None`、ラベルは `Indeterminate { reason: REASON_EMPTY_DENOMINATOR }` |
| 分母が 0 より大きい | `rate::bounds` と `false_positive_label` を呼ぶ。分母 1 でもラベルが出る |
| 件数のあふれ | `Err(Overflow)` |

### 判定不能の理由の定数

`REASON_EMPTY_DENOMINATOR`（`no mutants in the denominator`）と `REASON_BETWEEN_BOUNDS` を使う。

### 確かめ方

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib false_positive`
- `make measure-verify`

## 経路ごとの合算と全経路で未達の読み（3/6）

### 所在

| 物 | パス |
| -- | ---- |
| 経路の型・合算・全経路の関数 | `measure/crates/detect/src/route.rs` |

### Route

`Metal`・`Vulkan`・`Cuda` の 3 つ。`Route::ALL` はこの順。

### judge_route

`Route` と `CellResult` の列を受けて `RouteResult` を返す。

| 項目 | 動き |
| ---- | ---- |
| 足す欄 | 検出・見逃し・判定不能。セルのラベルに関わらず足す |
| 足さない欄 | 型で拒否・等価・流していない |
| 分母が 0 | `Err` にならず、`bounds` は `None`、ラベルは `Indeterminate { reason: REASON_EMPTY_DENOMINATOR }` |
| 分母が 0 より大きい | `rate::bounds` と `rate::label` を呼ぶ |
| 件数のあふれ | `Err(Overflow)` |

セルの規則と違い、`MIN_CELL_DENOMINATOR` と未接続の規則は当てない。件数 5 のセル 1 つでも経路のラベルが出る。

### all_routes

3 経路の `RouteResult` を受けて `Result<AllRoutes, DetectError>` を返す。

| 入力 | 返し |
| ---- | ---- |
| 同じ経路の結果が重複 | `Err(DuplicateResult)` |
| 3 つすべてのラベルが `Ng` | `Ok(Hits)` |
| どれかのラベルが `Ok` | `Ok(DoesNotHit)` |
| ほか | `Ok(Indeterminate)` |

### 確かめ方

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib route`
- `make measure-verify`
