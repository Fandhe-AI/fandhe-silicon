# 成果物キャッシュの照合（TASK-483）の所在と本リポの現状

TASK-483 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-483。ポインタのみ）。内容・理由・経緯は本書に置かない。
`docs/spec` は submodule（`update = none`）で、指している版は `git ls-tree origin/main docs/spec` で確かめる。

前提のタスクと、それに当たる本リポの物は次のとおり。

| 前提（ポインタ） | 本リポの物 | 文書 |
| ---------------- | ---------- | ---- |
| TASK-470 | `crates/core/src/execution.rs`（`PipelineInput`・`CacheKey` ほか） | [artifact-input-types](artifact-input-types.md) |
| TASK-471 | `crates/core/src/hash.rs`（`sha256_bytes`・`sha256_u64`） | [sha256-hash](sha256-hash.md) |
| TASK-23 | `crates/core/src/test_frame*`（`test-support` の裏） | [test-frame](test-frame.md) |
| TASK-460 | —（本リポに対応する物は無い。private spec 側の記録に従う〔ポインタのみ〕） | — |

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `CacheKey` の形 | 公開フィールド 8 つの構造体。`Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash` を持ち、`#[non_exhaustive]` ではない。値を保持するだけで、キーの組み立てやハッシュの計算はしない | `crates/core/src/execution.rs`、`crates/core/tests/execution_cache_key.rs` |
| `hash` | 公開の関数は `sha256_bytes`（32 バイト）と `sha256_u64` の 2 つ。feature の条件なしで公開 | `grep -n 'pub fn' crates/core/src/hash.rs` |
| `execution` | 型が主で、公開の関数は `DType::byte_size` だけ（`pub const fn`） | `grep -n 'pub const fn\|pub fn' crates/core/src/execution.rs` |
| feature の配置 | `hash`・`execution` は条件なし。`parity`・`test_frame`・`rerun` は `test-support` の裏 | `crates/core/src/lib.rs` |
| 照合・記録の型と関数 | エントリの型 `CacheEntry`（2/8）と、読み込み時の照合（`RejectReason`・`LoadOutcome`・`verify_entry`・入れ物 `CacheStore`。3/8）は `artifact_cache` にある。背後実装へ渡すバイト列の SHA-256 を記録する台帳 `Ledger`（4/8）も `artifact_cache` にある | `git grep -n -i -c cache -- crates` |
| 依存・unsafe | `core` の外部依存は 0。`#![forbid(unsafe_code)]`。`deps-approved.toml` に `fandhe-silicon-core` を `used_by` に持つ記録は無い（記録は `crates/contract` の macOS 向けの 4 件だけ） | `crates/core/Cargo.toml`、`crates/core/src/lib.rs`、`grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml`（0 が返る） |
| `exec` の現状 | `Cargo.toml` と `src/lib.rs` だけの骨格 | `git ls-files crates/exec` |
| 依存の向き | contract → core、exec → core、upper → core・exec。`wasm/crates/glue` が `contract` に path で依存する（`core` に足すものは std だけで wasm32 でも通る必要がある） | 各 `Cargo.toml`、`wasm/crates/glue/Cargo.toml` |
| 走る場所 | `core` の試験は `make verify`（`--all-features`）で走る。GPU の実機は要らない | `scripts/verify.sh` |
| 本書の対象の言及 | TASK-483 の言及は本書、`CLAUDE.md`、`README.md`、`crates/core/src/artifact_cache.rs`、`crates/core/tests/artifact_cache_*.rs` にある。TASK-460 の言及は本書だけ | `git grep -n -e TASK-483 -e TASK-460 -- . ':!docs/spec'` |

補い: 上の表の `exec` の行は記録した時点の事実で、書き換えていない。いまの `crates/exec` は入口・選び方・報告の型を持つ（[exec-skeleton-types](exec-skeleton-types.md)）。

## 段の表

| 段 | イシュー | 内容 |
| -- | -------- | ---- |
| 1/8 | #4907 | 現状と前提の確認（本書） |
| 2/8〜4/8 | #4908・#4909・#4910 | 実装 |
| 5/8〜6/8 | #4911・#4912 | テスト |
| 7/8 | #4913 | 確かめ（本書の「確かめ（7/8）」） |
| 8/8 | #4914 | 完了の条件の確かめの記録（本書の「完了の条件の確かめ（8/8）」） |

## 現状の形（2/8）

名前は仮。`crates/core/src/artifact_cache.rs`（feature の条件なし）に次を置く。

| 項目 | 事実 |
| ---- | ---- |
| 型 | `CacheEntry`。キー（`CacheKey`）・成果物のバイト列・そのバイト列の SHA-256 を private フィールドで持つ。`Debug`・`Clone`・`PartialEq`・`Eq` |
| 作り方 | `new(key, bytes)` は `hash::sha256_bytes` で SHA-256 を計算する。`from_parts(key, bytes, sha256)` は渡された値をそのまま保持し、再計算も照合もしない（バイト列と一致しない SHA-256 のエントリも表せる） |
| 読み出し | `key()`・`bytes()`・`sha256()`、分解は `into_parts()` |
| 持たないもの | 読み込み時の照合・拒否の理由・台帳 |

対応するテスト: `crates/core/tests/artifact_cache_entry.rs`。確かめ方: `cargo test -p fandhe-silicon-core --test artifact_cache_entry`。

## 現状の形（3/8）

名前は仮。同じ `crates/core/src/artifact_cache.rs`（feature の条件なし）に次を足した。

| 項目 | 事実 |
| ---- | ---- |
| 拒否の理由 | `RejectReason`（`KeyMismatch`・`HashMismatch`）。`#[non_exhaustive]` |
| 読み込みの結果 | `LoadOutcome<'a>`（`Hit(&CacheEntry)`・`Rejected(RejectReason)`）。`#[non_exhaustive]`。`Hit` は借用でバイト列を複製しない |
| 照合 | `verify_entry(&entry, &requested)`。判定の順序は固定: キーが違えば `KeyMismatch`（ハッシュは計算しない）、次にバイト列から SHA-256 を計算し直して保持する値と違えば `HashMismatch`、どちらも合えば `Ok`。計算量はバイト列の長さに比例 |
| 入れ物 | `CacheStore`（`Vec` の線形探索）。`new`・`insert`・`load`。`insert` は照合せず、同じキーがあれば置き換えて前のものを返す。`load` は `&self` で、キーが合うエントリが無ければ `Rejected(KeyMismatch)`、あれば `verify_entry` を通す。拒否したエントリも消さない |
| 持たないもの | 拒否の数え上げ・上限や追い出し（台帳は 4/8 の `Ledger`。入れ物は持たない） |

対応するテスト: `crates/core/tests/artifact_cache_load.rs` と `artifact_cache.rs` 内の網羅の試験。確かめ方: `cargo test -p fandhe-silicon-core --test artifact_cache_load`。

## 現状の形（4/8）

名前は仮。同じ `crates/core/src/artifact_cache.rs`（feature の条件なし）に次を足した。

| 項目 | 事実 |
| ---- | ---- |
| 型 | `Ledger`。SHA-256（32 バイト）の記録を private の `Vec` で持つ。`Debug`・`Clone`・`Default`・`PartialEq`・`Eq` |
| 作り方 | `new()`（`Default` と同じく空） |
| 記録 | `record(&mut self, bytes)` は渡されたバイト列から `hash::sha256_bytes` で SHA-256 を計算して末尾に足し、その値を返す。`CacheEntry::sha256()` の保持値は写さない（保持値と一致しないエントリでも、渡したバイト列の値が残る）。重複は除かない。計算量はバイト列の長さに比例 |
| 問合せ | `len()`・`is_empty()`・`records()`（記録順）・`contains(&sha256)`（線形探索） |
| 持たないもの | バイト列そのもの・背後実装への受け渡し・保存先・上限や削除。`CacheStore` は台帳を持たない |

対応するテスト: `crates/core/tests/artifact_cache_ledger.rs`。確かめ方: `cargo test -p fandhe-silicon-core --test artifact_cache_ledger`。

## 試験（5/8）

本体のコード（`src/`）は変えず、試験だけを足した。入れ物・照合・台帳をつないだ流れで、バイト列が壊れたエントリ（SHA-256 の不一致）の拒否と作り直しを確かめる。

| 確かめること | 事実 |
| ------------ | ---- |
| 件数の比較 | 拒否の前・拒否の後・作り直しの後で台帳の件数を比べる。拒否では増えず、作り直したバイト列を通したときに 1 件増え、最後の記録がその SHA-256 と等しい |
| 全記録との照合 | 壊れたバイト列の SHA-256 と一致する記録を、台帳の全記録を走査して数えると 0 件。作り直した側は 1 件 |
| 範囲 | 反転する位置（先頭・中央・末尾）、拒否の繰り返し、同じ入れ物の中のほかのエントリへの影響なし |
| 陽性対照 | 照合を通さず壊れたバイト列を記録した台帳では、同じ数え方が 1 件を返す |
| 件数だけでは足りない対照 | 件数が等しい 2 つの台帳でも、壊れたバイト列を記録した側は全記録との照合で 1 件になる |

対応するテスト: `crates/core/tests/artifact_cache_ledger_flow.rs`。確かめ方: `cargo test -p fandhe-silicon-core --test artifact_cache_ledger_flow`。

## 試験（6/8）

本体のコード（`src/`）は変えず、試験だけを足した。キーの版の欄（`compiler_version`・`target`・`driver_version`）の 1 つだけが違い、バイト列は同じエントリについて、入れ物・照合・台帳をつないだ流れで確かめる。

| 確かめること | 事実 |
| ------------ | ---- |
| 拒否 | 版の欄を 1 つだけ変えたキーで読み込むと `KeyMismatch`。台帳の件数は増えない |
| 作り直し | 同じバイト列を新しいキーで作ったエントリの SHA-256 は、古いエントリの保持値と等しい。キーが違うので `insert` は前のエントリを返さず、古いエントリも残る |
| 全記録との照合 | 作り直したバイト列を通すと台帳は 1 件増え、古いエントリの保持値と一致する記録は 1 件。5/8 の「0 件」の確かめは当てはまらない |
| 読み出し | 古いキーでも新しいキーでも、返るバイト列は同じ |
| 対照 | バイト列が壊れた流れ（5/8）では壊れた側と作り直した側の SHA-256 が違い、キーの版の書き換えでは等しい |
| 迂回との対照 | 照合を通さず古いバイト列を記録した台帳と、拒否 → 作り直し → 記録の台帳は、記録が等しい。区別は読み込みの `KeyMismatch` で付く |
| 順序 | キーの書き換えとバイト列の破損が重なったエントリは、キーの判定が先で `KeyMismatch`。台帳は変わらない |

対応するテスト: `crates/core/tests/artifact_cache_key_rewrite.rs`。確かめ方: `cargo test -p fandhe-silicon-core --test artifact_cache_key_rewrite`。

## 確かめ（7/8）

7/8（#4913）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-483）。GPU の実機なしで、末尾の base で実行した値。件数は実測。完了の条件の正は private spec 側の記録に従う（ポインタのみ）。本体のコード（`src/`）と試験は変えていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| A1 | 統合テスト（feature なし） | `cargo test -p fandhe-silicon-core` のうち `artifact_cache_entry`・`_load`・`_ledger`・`_ledger_flow`・`_key_rewrite` | 8・13・9・7・5 件。すべて 0 failed / 0 ignored |
| A2 | モジュール内の試験 | `cargo test -p fandhe-silicon-core --lib artifact_cache` | 2 passed / 0 failed / 0 ignored |
| A3 | `--all-features` | 同じ 5 つと `--lib`（`cargo test -p fandhe-silicon-core --all-features`） | A1 と同じ件数がすべて通る（`--lib` 全体は 21 passed） |
| A4 | 5/8 の流れの試験の名前 | `grep -n '^fn ' crates/core/tests/artifact_cache_ledger_flow.rs` | 「試験（5/8）」の 7 つの試験関数が実在し、7 passed |
| A5 | 6/8 の流れの試験の名前 | `grep -n '^fn ' crates/core/tests/artifact_cache_key_rewrite.rs` | 5 つの試験関数が実在し、5 passed |
| A6 | 置き場と制約 | `crates/core/src/lib.rs`、`cargo tree -p fandhe-silicon-core -e normal --depth 1`、`deps-approved.toml` | `pub mod artifact_cache;` は feature の条件なし。外部依存 0。承認の記録 0 件 |
| A7 | wasm32 | `make wasm-verify` | 終了コード 0 |
| A8 | 公開 API の検査 | `make public-api-check`・`make public-name-check`・`make public-api-sdk-check` | いずれも終了コード 0 |
| A9 | base の CI | `gh run list --branch main --workflow ci.yml` | base のコミットの run 39154798476 が completed / success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check` | いずれも終了コード 0 |

### 試験関数との対応

TASK-483 に当たる試験関数（複数の項目をまたぐ索引は作らない。説明は「試験（5/8）」「試験（6/8）」の節に従う）。

| 段 | 試験関数（`crates/core/tests/`） |
| -- | -------------------------------- |
| 5/8 | `artifact_cache_ledger_flow.rs` の `counts_before_reject_after_reject_and_after_rebuild`・`corrupted_sha256_is_absent_from_every_record`・`corruption_at_first_middle_last_byte`・`repeated_rejections_add_no_records`・`other_entries_in_store_are_unaffected`・`check_detects_ledger_that_recorded_corrupted_bytes`（陽性対照）・`equal_counts_do_not_rule_out_corrupted_record`（件数だけでは足りない対照） |
| 6/8 | `artifact_cache_key_rewrite.rs` の `rewritten_key_is_rejected_and_ledger_unchanged`・`rebuilt_entry_has_same_sha256_and_one_matching_record`・`hash_mismatch_differs_but_key_rewrite_does_not`・`bypassing_load_gives_equal_records_but_load_tells_them_apart`・`key_rewrite_with_corrupted_bytes_is_key_mismatch_first` |

### 範囲の外

- `exec`・`contract` の受け渡し口への組み込み、保存先、上限や追い出しは本書の範囲の外（置き場は TASK-460 の決定の記録に従う。ポインタのみ）
- 完了の条件の確かめの記録のまとめは 8/8（#4914）で扱う

### 再実行の契機

`crates/core/src/artifact_cache.rs`・`crates/core/src/hash.rs`・`crates/core/src/execution.rs` の `CacheKey`・`crates/core/tests/artifact_cache_*.rs`・`crates/core/src/lib.rs` の feature の配置・`docs/spec` の gitlink を変えたとき。

確かめた base は `10bedf09feae998041f6fe8a809dc22274d9aec7`、`docs/spec` の gitlink は `86641485a76d52552027eada422e38a5a9ca411d`。

## 完了の条件の確かめ（8/8）

8/8（#4914）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-483）。結果は GPU の実機なしで、末尾の base で実行した値。件数は実測。本体のコード（`src/`）と試験は変えていない。

### 成果物と本書の置き場の対応

| 成果物 | 置き場 | 本書の節 |
| ------ | ------ | -------- |
| 照合・台帳の実装 | `crates/core/src/artifact_cache.rs` | 「現状の形（2/8）」〜「現状の形（4/8）」 |
| 台帳の試験 | `crates/core/tests/artifact_cache_ledger.rs`・`artifact_cache_ledger_flow.rs`・`artifact_cache_key_rewrite.rs` | 「試験（5/8）」「試験（6/8）」 |

### 確かめ

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| B1 | 統合テスト（feature なし） | `cargo test -p fandhe-silicon-core` の `artifact_cache_entry`・`_load`・`_ledger`・`_ledger_flow`・`_key_rewrite` | 8・13・9・7・5 件。すべて 0 failed / 0 ignored |
| B2 | モジュール内の試験 | `cargo test -p fandhe-silicon-core --lib artifact_cache` | 2 passed / 0 failed / 0 ignored |
| B3 | `--all-features` | `cargo test -p fandhe-silicon-core --all-features` | B1 と同じ件数がすべて通る（`--lib` 全体は 21 passed。feature なしは 11 passed） |
| B4 | 台帳の全記録との照合と対照 | `artifact_cache_ledger_flow.rs` の `corrupted_sha256_is_absent_from_every_record`・`check_detects_ledger_that_recorded_corrupted_bytes`（陽性対照）・`equal_counts_do_not_rule_out_corrupted_record`（件数だけでは足りない対照）・`counts_before_reject_after_reject_and_after_rebuild` | 4 つとも実在し、同ファイルの 7 passed に含まれる |
| B5 | キーの書き換えと作り直し | `artifact_cache_key_rewrite.rs` の `rebuilt_entry_has_same_sha256_and_one_matching_record`・`hash_mismatch_differs_but_key_rewrite_does_not`・`bypassing_load_gives_equal_records_but_load_tells_them_apart` | 3 つとも実在し、同ファイルの 5 passed に含まれる。説明は「試験（6/8）」に従う |
| C1 | 置き場と制約 | `crates/core/src/lib.rs`、`cargo tree -p fandhe-silicon-core -e normal --depth 1`、`deps-approved.toml` | `pub mod artifact_cache;` は feature の条件なし。外部依存 0。承認の記録 0 件。`#![forbid(unsafe_code)]` |
| C2 | 製品の経路からの参照 | `git grep -n -e artifact_cache -e CacheStore -e CacheEntry -e Ledger -e verify_entry -- crates/exec crates/contract crates/upper wasm measure baseline-wgpu` | 0 件。置き場は TASK-460 の決定の記録に従う（ポインタのみ） |
| C3 | wasm32 | `make wasm-verify` | 終了コード 0 |
| C4 | 公開 API の検査 | `make public-api-check`・`make public-name-check`・`make public-api-sdk-check` | いずれも終了コード 0 |
| E1 | base の CI | `gh run list --branch main --workflow ci.yml` | base のコミットの run 39155992280 が completed / success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check` | いずれも終了コード 0 |

### 再実行の契機

「確かめ（7/8）」の「再実行の契機」と同じ。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-483）。

確かめた base は `7fb7a23966c854503a984414238a034bc997ae4e`、`docs/spec` の gitlink は `86641485a76d52552027eada422e38a5a9ca411d`。

## 本リポでの反映の方針

- 本書には現状の事実だけを置く。具体の形（型・関数・名前・置き場）は、受け持つ段の PR のコードと公開テストが示し、その PR で本書に節を足す
- 置き場は TASK-460 の決定の記録に従う（ポインタのみ）
- `core` に足す場合は、外部依存 0・`forbid(unsafe_code)`・wasm32 でも通る形を保つ
- 守る規約: [poc-carry-over](../.claude/rules/poc-carry-over.md)・[dependency-policy](../.claude/rules/dependency-policy.md)・[coding-rust](../.claude/rules/coding-rust.md)・[spec-confidentiality](../.claude/rules/spec-confidentiality.md)・[code-comment-style](../.claude/rules/code-comment-style.md)

## 関連

[artifact-input-types](artifact-input-types.md)・[sha256-hash](sha256-hash.md)・[test-frame](test-frame.md)・[spec-confidentiality](../.claude/rules/spec-confidentiality.md)

## 利用者が与える保存・読み込みの口

型と関数は `fandhe_silicon_core::artifact_cache` にある（TASK-1701）。保存先は呼び出し側が trait `CacheStorage` を実装して与える。

| 型・trait の操作 | 内容 |
| ---------------- | ---- |
| `IsolationKey::new` | 1〜`IsolationKey::MAX_BYTES`（256）バイトを写して区画のキーを作る。外れる長さは `ContractError::InvalidArgument` |
| `IsolationKey::as_bytes` | 区画のキーのバイト列を返す。`Debug` は長さだけを出す |
| `CacheStorage::load` | 区画とキーに対応するバイト列と SHA-256 を返す。無ければ `None` |
| `CacheStorage::store` | バイト列と渡された SHA-256 を保存する |

| 関数 | 条件 | 返す値 |
| ---- | ---- | ------ |
| `store_entry` | SHA-256 を計算して `store` を 1 回呼ぶ | `store` の結果そのまま |
| `load_entry` | `load` が `None` | `Err(RejectReason::KeyMismatch)` |
| `load_entry` | 返った SHA-256 がバイト列と一致しない | `Err(RejectReason::HashMismatch)` |
| `load_entry` | 返った SHA-256 がバイト列と一致する | `Ok(CacheEntry)`（キーは求めたキー） |

`load_entry` が確かめるのはバイト列と SHA-256 の一致だけで、区画とキーに合う内容を返すのは実装する側の責務である。

確かめるコマンド:

```bash
cargo test -p fandhe-silicon-core --lib artifact_cache
cargo test -p fandhe-silicon-core --doc artifact_cache
cargo test -p fandhe-silicon-core --test artifact_cache_storage
```

`crates/core/tests/artifact_cache_storage.rs` の試験:

- `store_passes_scope_key_bytes_and_sha256`
- `round_trip_returns_the_same_entry`
- `flipped_bytes_are_rejected`
- `rewritten_sha256_is_rejected`
- `absent_entry_is_a_key_mismatch`
- `another_scope_does_not_see_the_entry`
- `store_error_is_returned_unchanged`
- `rejection_does_not_call_the_storage_again`
- `load_trusts_the_storage_for_the_key`

## 完了の条件の確かめ（TASK-1701 の 3/3）

基準は main のコミット `d1ff3364`。

| 段 | PR | 短い SHA | 足した `#[test]` の本数 |
| -- | -- | -------- | ----------------------- |
| 1/3 | #22728 | `379e4b05` | 4 |
| 2/3 | #22734 | `d1ff3364` | 9 |

口と試験の対応は次のとおり（口の置き場は `crates/core/src/artifact_cache.rs`）。

| コードの振る舞い | 試験の名前 |
| ---------- | ---------- |
| `store_entry` は区画・キー・バイト列・SHA-256 を `CacheStorage::store` へ渡し、`load_entry` は区画とキーを `CacheStorage::load` へ渡す。区画ごとに内容を持つ試験のスタブでは、保存したのと別の区画を読むと `load` が `None` を返し、`Err(RejectReason::KeyMismatch)` になる | `store_passes_scope_key_bytes_and_sha256`・`absent_entry_is_a_key_mismatch`・`another_scope_does_not_see_the_entry` |
| `CacheStorage::load` が返したバイト列と SHA-256 が一致しないと、`load_entry` は `Err(RejectReason::HashMismatch)` | `flipped_bytes_are_rejected`・`rewritten_sha256_is_rejected`・`load_entry_rejects_content_that_does_not_match_the_sha256` |

- 1/3 の 4 本（`src/artifact_cache.rs` の `mod tests`）: `isolation_key_accepts_one_to_max_bytes`・`isolation_key_bytes_do_not_appear_in_messages`・`load_entry_rejects_content_that_does_not_match_the_sha256`・`store_entry_passes_values_once_and_returns_the_error_unchanged`。doctest も 2 つ足した
- 2/3 の 9 本は前の節の一覧のとおり
- `cargo test -p fandhe-silicon-core --lib artifact_cache`: 6 passed / 0 failed / 0 ignored（1/3 の 4 本と、前からある 2 本）
- `cargo test -p fandhe-silicon-core --doc artifact_cache`: 2 passed / 0 failed / 0 ignored
- `cargo test -p fandhe-silicon-core --test artifact_cache_storage`: 9 passed / 0 failed / 0 ignored

増減は squash ごとに測った。`379e4b05`・`d1ff3364` のどちらも次のとおり。

| 項目 | 増減 | 測ったコマンド |
| ---- | ---- | -------------- |
| `crates/` の unsafe を含む行 | 0 | `git diff -U0 <SHA>^ <SHA> -- crates` の足し引きの行を `unsafe` で数える |
| 依存（`*.toml`・`*.lock`） | 差なし | `git diff --name-only <SHA>^ <SHA> -- '*.toml' '*.lock'` |
| `#[ignore]` | 0 | `git diff -U0 <SHA>^ <SHA> -- crates` の足し引きの行を `#[ignore` で数える |

2/3 の squash の main の push の CI は、run `50960820123`（headSha `d1ff33642a92919abf6f99b249db21157e819d91`）で、結論は `success`。

## 依存の承認の件数の現状

上の確かめの表と本書の記録の、依存の承認の件数（0 件）は記録時点の値で、書き換えない。今の値は次のとおり。

- `core` の外部依存は 0 のまま（`cargo tree -p fandhe-silicon-core -e normal --depth 1` が自身だけを出す）
- `grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml` は 0 が返る（`core` を `used_by` に持つ記録は無い）
- `grep -c '^\[\[approval\]\]' deps-approved.toml` は 4 が返る。4 件は `crates/contract` を `used_by` に持つ macOS 向けの記録（`objc2` 系）

## 今の値の補い（base 3e32680）

記録時点の表と既存の節は書き換えない。以下は base `3e32680` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 冒頭の表の「依存・unsafe」の行 | 記録は `crates/contract` の macOS 向けの 4 件だけ → 記録は `crates/contract` の 5 件（macOS 向けの `objc2` 系 4 件と、wasm32 以外向けの `cudarc` 1 件）。`fandhe-silicon-core` を `used_by` に持つ記録は 0 件のまま | `grep -c '^\[\[approval\]\]' deps-approved.toml`（5 が返る）、`grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml`（0 が返る） |
| 「依存の承認の件数の現状」の節の `grep -c '^\[\[approval\]\]'` の行 | 4 が返る（4 件は `crates/contract` を `used_by` に持つ macOS 向けの `objc2` 系）→ 5 が返る（`objc2` 系 4 件に、wasm32 以外向けの `cudarc` の 1 件が加わった。5 件とも `used_by` は `fandhe-silicon-contract`） | `grep -c '^\[\[approval\]\]' deps-approved.toml`、`grep -c '^name = "objc2' deps-approved.toml`（4 が返る）、`grep -n -A3 '^name = "cudarc"' deps-approved.toml` |
