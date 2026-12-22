# Metal の背後実装の feature native-handles とネイティブの物を受け渡す 5 つの行の問合せの値

private spec 側の記録に従う（ポインタのみ）。TASK-198 の 2/7。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| feature の宣言 | `crates/contract/Cargo.toml` の `native-handles` |
| 値の分岐 | `crates/contract/src/backend_metal.rs` の `metal_capability_of` |
| device に触れない試験 | 同ファイルの `native_port_tests`（どの OS でも流れる） |
| feature の一覧の試験 | `crates/contract/tests/feature_default_scope.rs`（`OFF_BY_DEFAULT`） |
| 組の登録 | `scripts/build-profiles.sh` の `NATIVE_SETS` |
| device のネイティブの物を取り出す口（macOS） | `crates/contract/src/backend_metal.rs` の `native_device_objects`（`unsafe fn`。`native-handles` の裏） |
| 返す型 | 同ファイルの `NativeDeviceObjects`（どの OS でも公開される。借用の寿命の doctest 付き） |
| 照らす順の部品と試験 | 同ファイルの `take_native_objects` と `native_objects_tests`（どの OS でも流れる） |
| ネイティブのバッファを取り込む口（macOS） | 同ファイルの `buffer_from_native`（`unsafe fn`。`native-handles` の裏） |
| バッファの取り込みの純粋な部品と試験 | 同ファイルの `check_native_buffer`・`register_native_buffer`・`retire_disposition`・`native_non_null` と `native_buffer_tests`（どの OS でも流れる） |
| ネイティブのテクスチャを取り込む口（macOS） | 同ファイルの `texture_from_native`（`unsafe fn`。`native-handles` と `graphics` の裏） |
| 取り込みの純粋な部品と試験 | 同ファイルの `check_native_texture`・`register_native_texture`・`native_non_null` と `native_texture_tests`（どの OS でも流れる） |
| device の要る試験（macOS・`#[ignore]`） | 同ファイルの `imp` の `native_handles_device_tests`（`native-handles` の裏。テクスチャの試験は `graphics` も要る） |

鍵と値の型・共通の検査は [capability-native-ports](capability-native-ports.md)。

## feature

- `native-handles` は既定で無効で、ほかの feature を含意しない（依存も足さない）。`default` と本番の組の含意に入らないことを `feature_default_scope.rs` が確かめる。
- `backend-metal` が無いビルドでは働きが無い。

## 問合せの値

5 つの鍵は鍵の一覧・機能の表・形式の表・compute の拡張の表・表示先の表・probe・台帳のどれにも無く、捕捉の値と probe の結果によらない。`query` と `query_ex` は同じ関数を通る。

| 鍵 | feature なし | `native-handles` のみ | `native-handles` と `graphics` |
| -- | ------------ | --------------------- | ------------------------------ |
| `API_INSTANCE_FROM_HAL` | `NATIVE_PORT_NO_API` | `NATIVE_PORT_NO_API` | `NATIVE_PORT_NO_API` |
| `API_INSTANCE_AS_HAL` | `NATIVE_PORT_NO_API` | `NATIVE_PORT_NO_API` | `NATIVE_PORT_NO_API` |
| `API_DEVICE_AS_HAL` | `NATIVE_PORT_NOT_BUILT` | `NATIVE_PORT_AVAILABLE` | `NATIVE_PORT_AVAILABLE` |
| `API_DEVICE_CREATE_BUFFER_FROM_HAL` | `NATIVE_PORT_NOT_BUILT` | `NATIVE_PORT_AVAILABLE` | `NATIVE_PORT_AVAILABLE` |
| `API_DEVICE_CREATE_TEXTURE_FROM_HAL` | `NATIVE_PORT_NOT_BUILT` | `NATIVE_PORT_NOT_BUILT` | `NATIVE_PORT_AVAILABLE` |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib native_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-handles,graphics --lib native_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-handles --lib native_port_tests
cargo test -p fandhe-silicon-contract --test feature_default_scope
```

## 段の表

| 段 | 内容 |
| -- | ---- |
| 2/7 | feature と Metal の返し |
| 3/7 | device のネイティブの物の取り出し |
| 4/7 | ネイティブのテクスチャの取り込み |
| 5/7 | ネイティブのバッファの取り込み |
| 6/7 | device の要る試験 |
| 7/7 | 完了の条件の確かめ |

## device のネイティブの物の取り出し（3/7）

`native_device_objects(&'d dyn Device)` は、基盤の Metal の device（`ProductIndependent`・`Imported`・`Shared` のどれでも）から、ネイティブの `MTLDevice` と `MTLCommandQueue` の生のポインタを `NativeDeviceObjects<'d>` で返す。

- 照らす順: Metal の device か（違えば `InvalidCombination`）、ロスト済みか（`DeviceLost`。呼んだ時点の世代）、取り出し。拒否はポインタを取り出す前に返る（`take_native_objects` の試験が呼び出しの回数で確かめる）。
- retain・release はせず、参照のカウントを変えない。返す型は `'d` に結ばれ、生のポインタを持つので `Send`・`Sync` ではない。公開の署名に objc2 系の型は出ない。
- `/// # Safety` の約束は、ポインタが基盤の device の生きている間だけ有効なこと・取り出した物を壊さず置き換えず基盤の値より長く使わないこと・外部の同期を守ること。
- 規約の例外は `.claude/rules/coding-rust.md` と `docs/unsafe-policy.md` に書く。

```text
cargo test -p fandhe-silicon-contract --features backend-metal,native-handles --lib native_objects_tests
RUSTC_BOOTSTRAP=1 cargo test --doc -p fandhe-silicon-contract --all-features
cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count
make darwin-clippy
```

## ネイティブのテクスチャの取り込み（4/7）

`texture_from_native(&dyn Device, *mut c_void, &TextureDescriptor)` は、呼び出し元が持つ `MTLTexture` を基盤のテクスチャの表に登録し、`TextureHandle` を返す。

- 照らす順: Metal の device か（`InvalidCombination`）、ロスト済みか（`DeviceLost`）、null か（`InvalidArgument`）、`create_texture` と同じ記述子の計画・BC・MSL の版・サンプル数・形式の写しの検査、物の性質と計画の照合（`check_native_texture`）、表への登録（識別子が尽きたら `AllocationFailed`）。
- 照合する性質は、device・種類・幅・高さ・奥行き・配列の長さ・mip の段数・サンプル数・形式・用途の旗 5 つ・メモリレス。device の違いは `DeviceMismatch`、ほかは性質の名前を載せた `InvalidArgument`。用途は計画が求める旗を物が全部持てばよく、メモリレスは計画と等しいこと。
- どの `Err` でも表は変わらず、基盤が retain した参照だけを落とす。登録した後の `destroy_texture` と device の破棄も表の参照を落とすだけで、呼び出し元の参照は残る。表の錠は登録の間だけ取り、物の性質は錠の外で読む。
- `/// # Safety` の約束は、有効な `MTLTexture` を指すこと・基盤の device と handle が使われる間その物を生かし壊さず置き換えないこと・外部の同期を守ること。公開の署名に objc2 系の型は出ない。

```text
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,native-handles --lib native_texture_tests
cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count
make darwin-clippy
```

## ネイティブのバッファの取り込み（5/7）

`buffer_from_native(&dyn Device, *mut c_void, byte_len, BufferUsage)` は、呼び出し元が持つ `MTLBuffer` を基盤のバッファの表に登録し、`BufferHandle` を返す。`graphics` は要らない。

- 照らす順: Metal の device か（`InvalidCombination`）、ロスト済みか（`DeviceLost`）、null か（`InvalidArgument`）、大きさが 0 でなく上限以下か（`InvalidArgument`）、物の性質の照合（`check_native_buffer`）、表への登録（識別子か slot が尽きたら `AllocationFailed`）。大きさの検査までは物に触れない。
- 照合する性質は、device（違えば `DeviceMismatch`）・`length()` が `byte_len` と等しいこと・保存の形が shared であること（外れたら `InvalidArgument`）。
- どの `Err` でも表は変わらず、基盤が retain した参照だけを落とす。表の錠は登録の間だけ取り、物の性質は錠の外で読む。
- 登録したバッファは表の項目に取り込みの印を持つ。`free`・解放の保留の回収・device の破棄では、表の参照を落とすだけで、ゼロ化も再利用の一覧への回しもしない（判定は `retire_disposition`）。呼び出し元の参照は残る。基盤が確保したバッファの動きは変わらない。
- `/// # Safety` の約束は、有効な `MTLBuffer` を指すこと・基盤の device と handle が使われる間その物を生かし壊さず置き換えないこと・外部の同期を守ること（基盤の使用中に中身を読み書きしない、同じ物を 2 度取り込まない）。公開の署名に objc2 系の型は出ない。

```text
cargo test -p fandhe-silicon-contract --features backend-metal,native-handles --lib native_buffer_tests
cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count
make darwin-clippy
```

## device の要る試験（6/7）

3 つの口と 5 つの鍵の値を、Metal の device の上で確かめる。すべて `#[ignore]` 付きで、通常の `cargo test` では流れない。

- 取り出し（`native_objects_match_the_base_device_and_queue`）: 返したポインタが基盤の device・コマンドキューと一致し、`ProductIndependent`・`Shared`・`Imported` のどれでも取れる。`Imported` は渡した device のポインタと一致する。
- Metal の device でない値（`a_non_metal_device_is_rejected`）: 取り出す口と 2 つの取り込む口が `InvalidCombination`。
- テクスチャ（`imported_texture_answers_the_descriptor_and_survives_destroy`・`mismatched_textures_are_rejected_without_skipping_ids`）: handle の 9 つの問い合わせが記述子の値を返し、`destroy_texture` の後も元の物の幅・高さを読める。幅・形式・用途の旗が合わない記述子と null は `InvalidArgument` で、拒否の後の `create_texture` の識別子が飛ばない。
- バッファ（`imported_buffer_round_trips`・`freeing_an_imported_buffer_keeps_its_contents_and_the_pool`・`mismatched_buffers_are_rejected`・`freeing_an_imported_buffer_used_by_a_submission_is_deferred`）: 書き込みと読み戻しが通る。`free` の後も元の内容が 0 にならず、再利用の一覧の件数と確保 API の回数が変わらない。長さが違う物・private の物・null は `InvalidArgument` で表の件数が変わらない。投入に使った後の `free` は完了まで保留される。
- 鍵（`native_port_keys_return_the_built_values_over_the_device`）: 5 つの鍵が「問合せの値」の表のとおりの値を `query_ex` で返し、`query` が同じ段階を返す。

```text
make darwin-clippy
cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count
cargo test -p fandhe-silicon-contract --features backend-metal,native-handles,graphics --lib native_handles_device_tests -- --ignored
```

## 完了の条件の確かめ（7/7）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-198。ポインタのみ）。

時点のコミット: `834a3844`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `backend_metal.rs` の `native_port_tests`・`native_objects_tests`・`native_texture_tests`・`native_buffer_tests`・`native_handles_device_tests` を `awk` で切り出して `grep -c '^[[:space:]]*#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`。`capability_native_ports.rs` は `#[test]` を数える。試験の名前は下の (1) の `git grep` | `#[test]` は順に 8・4・7・6・9、`#[ignore` は順に 0・0・0・0・9。`capability_native_ports.rs` の `#[test]` は 11 |
| 2 | instance の 2 行の値 | `cargo test -p fandhe-silicon-core --features test-support --test capability_native_ports`、`cargo test -p fandhe-silicon-contract --features backend-metal,test-support[,native-handles[,graphics]] --lib native_port_tests`（3 つの組。`--ignored` は付けていない） | core は `test result: ok. 11 passed; 0 failed; 0 ignored`。contract は 3 組とも `test result: ok. 6 passed; 0 failed; 0 ignored` |
| 3 | device の取り出し | `cargo test -p fandhe-silicon-contract --features backend-metal,native-handles --lib native_objects_tests`、`RUSTC_BOOTSTRAP=1 cargo test --doc -p fandhe-silicon-contract --all-features NativeDeviceObjects` | `test result: ok. 4 passed; 0 failed; 0 ignored`。doctest は 2 つで、借用の例が `ok`、`compile_fail,E0505` の例が `compile fail ... ok` |
| 4 | テクスチャの取り込み | `cargo test -p fandhe-silicon-contract --features backend-metal,graphics,native-handles --lib native_texture_tests` | `test result: ok. 7 passed; 0 failed; 0 ignored` |
| 5 | バッファの取り込み | `cargo test -p fandhe-silicon-contract --features backend-metal,native-handles --lib native_buffer_tests` | `test result: ok. 6 passed; 0 failed; 0 ignored` |
| 6 | 型検査 | `make darwin-clippy`、`cargo clippy -p fandhe-silicon-contract --all-targets --all-features -- -D warnings` | 2 つとも終了コード 0 |
| 7 | 依存の差 0 | 1/7〜6/7 の squash（`87323650`・`d3b8a855`・`52eace4d`・`216afce6`・`bd7a24a7`・`834a3844`）それぞれに `git diff --stat <c>^ <c> -- Cargo.lock deps-approved.toml crates/core/Cargo.toml crates/exec/Cargo.toml crates/upper/Cargo.toml crates/contract/Cargo.toml`、`make deps-check` | 2/7 の `crates/contract/Cargo.toml` の 2 行（feature の 1 行とコメントの 1 行）のほかは出力なし。`make deps-check` は終了コード 0 |
| 8 | unsafe の差 | 各 squash の `*.rs` の差の `+` 行（コメント行を除く）に語 `unsafe` を数える。unsafe の許可の属性の `+` 行を数える。`backend_metal_unsafe_count.rs` の期待値の差。`cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count` | `unsafe` の語は 1/7 が 0、2/7 が 0、3/7 が 1、4/7 が 2、5/7 が 2、6/7 が 5（すべて `backend_metal.rs`）。ほかのファイルは 0。unsafe の許可の属性の `+` 行は 6 段とも 0。期待値は 3/7 で `func` が 1、4/7 で `block` 21 → 22・`func` 1 → 2、5/7 で `block` 22 → 23・`func` 2 → 3、6/7 で `block` 23 → 28。個数の試験は `test result: ok. 1 passed; 0 failed` |
| 9 | main の push の CI | `gh run view 48318446013 --json conclusion,headSha,jobs` | run の conclusion `success`、headSha `834a3844373cc7335614688c0b6b88eaeee035d9`（時点のコミットそのもの）。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` が `success` |

(8) の 3/7〜6/7 の数は、各段の PR 本文の unsafe の表と合う。2/7 の PR 本文の「なし」と 0 が合う。1/7 は squash の差で語の数が 0。

(1) の出力（`git grep -n "fn native_objects_match_the_base_device_and_queue\|fn a_non_metal_device_is_rejected\|fn imported_texture_answers_the_descriptor_and_survives_destroy\|fn mismatched_textures_are_rejected_without_skipping_ids\|fn imported_buffer_round_trips\|fn freeing_an_imported_buffer_keeps_its_contents_and_the_pool\|fn mismatched_buffers_are_rejected\|fn freeing_an_imported_buffer_used_by_a_submission_is_deferred\|fn native_port_keys_return_the_built_values_over_the_device" 834a3844 -- crates/contract/src/backend_metal.rs`）。

```text
834a3844:crates/contract/src/backend_metal.rs:16520:        fn native_objects_match_the_base_device_and_queue() {
834a3844:crates/contract/src/backend_metal.rs:16576:        fn a_non_metal_device_is_rejected() {
834a3844:crates/contract/src/backend_metal.rs:16611:        fn imported_texture_answers_the_descriptor_and_survives_destroy() {
834a3844:crates/contract/src/backend_metal.rs:16643:        fn mismatched_textures_are_rejected_without_skipping_ids() {
834a3844:crates/contract/src/backend_metal.rs:16679:        fn imported_buffer_round_trips() {
834a3844:crates/contract/src/backend_metal.rs:16693:        fn freeing_an_imported_buffer_keeps_its_contents_and_the_pool() {
834a3844:crates/contract/src/backend_metal.rs:16713:        fn mismatched_buffers_are_rejected() {
834a3844:crates/contract/src/backend_metal.rs:16734:        fn freeing_an_imported_buffer_used_by_a_submission_is_deferred() {
834a3844:crates/contract/src/backend_metal.rs:16770:        fn native_port_keys_return_the_built_values_over_the_device() {
```
