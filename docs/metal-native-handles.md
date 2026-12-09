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

鍵と値の型・共通の検査は [capability-native-ports](capability-native-ports.md)。

## feature

- `native-handles` は既定で無効で、ほかの feature を含意しない（依存も足さない）。`default` と本番の組の含意に入らないことを `feature_default_scope.rs` が確かめる。
- `backend-metal` が無いビルドでは働きが無い。

## 問合せの値

5 つの鍵は鍵の一覧・機能の表・形式の表・表示先の表・probe・台帳のどれにも無く、捕捉の値と probe の結果によらない。`query` と `query_ex` は同じ関数を通る。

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

- 照らす順: Metal の device か（`InvalidCombination`）、ロスト済みか（`DeviceLost`）、null か（`InvalidArgument`）、`create_texture` と同じ記述子の計画・BC・サンプル数・形式の写しの検査、物の性質と計画の照合（`check_native_texture`）、表への登録（識別子が尽きたら `AllocationFailed`）。
- 照合する性質は、device・種類・幅・高さ・奥行き・配列の長さ・mip の段数・サンプル数・形式・用途の旗 4 つ・メモリレス。device の違いは `DeviceMismatch`、ほかは性質の名前を載せた `InvalidArgument`。用途は計画が求める旗を物が全部持てばよく、メモリレスは計画と等しいこと。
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
