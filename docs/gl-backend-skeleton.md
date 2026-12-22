# GL の背後実装の骨格の所在

契約の crate（`crates/contract`）にある GL（GLES）の背後実装の feature・モジュール・target ごとの子と、それを確かめる型検査・試験の所在を置く。
対応は TASK-2583（private spec 側の記録に従う。ポインタのみ）。

## feature とモジュール

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| feature | `backend-gl = ["contract-core"]`。`default` に入っていない | `grep -n '^backend-gl\|^default' crates/contract/Cargo.toml` |
| モジュール | `lib.rs` の `pub mod backend_gl`。feature `backend-gl` を有効にし、かつ wasm32 でないときだけ在る。宣言に `#[allow(unsafe_code)]` が付く | `grep -n -B 3 'pub mod backend_gl' crates/contract/src/lib.rs` |
| 子 | `egl`・`wgl`・`gl` の 3 つ。どれも private で、公開の項目も関数も持たない | `cat crates/contract/src/backend_gl.rs crates/contract/src/backend_gl/*.rs` |
| 外部の依存 | `backend-gl` が有効にする外部の依存は無い | `grep -n '^backend-gl' crates/contract/Cargo.toml` |

## target ごとの子

`crates/contract/src/backend_gl.rs` の `cfg` で決まる。

| 子 | 条件 | Windows | Windows 以外 | wasm32 |
| -- | ---- | ------- | ------------ | ------ |
| `egl` | `not(target_os = "windows")` | 無い | 在る | 無い（親のモジュールが無い） |
| `wgl` | `target_os = "windows"` | 在る | 無い | 無い（同上） |
| `gl` | なし | 在る | 在る | 無い（同上） |

## 型検査の所在

| 検査 | 置き場 | 確かめること | コマンド | 走る場所 |
| ---- | ------ | ------------ | -------- | -------- |
| `backend_gl_module_is_visible` | `crates/contract/tests/backend_cfg_gate.rs` | モジュールのパスが解決できる | `cargo test -p fandhe-silicon-contract --features backend-gl --test backend_cfg_gate` | 手元と CI（`make verify`・`make build-profiles` でも流れる） |
| `make wasm-backend-check` | `scripts/wasm-backend-check.sh` | wasm32 に `backend_gl` が無い（[wasm32-backend-check](wasm32-backend-check.md)） | `make wasm-backend-check` | 手元と CI |
| `make gl-target-check` | `scripts/gl-target-check.sh` | `x86_64-unknown-linux-gnu` と `x86_64-pc-windows-msvc` の 2 つの target で、在る子は private のエラー（`E0603`）、無い子は解決できないエラー（`E0432`）になることを行ごとに照らす | `make gl-target-check` | 手元だけ（CI では流さない） |

- `make gl-target-check` は型検査だけでリンクしない。target が未導入のときは終了コード 2 で止まる
- `make gl-target-check` の回帰テストは `make test-gl-target-check`（`scripts/test-gl-target-check.sh`）

## `unsafe` の個数の試験

| 置き場 | 試験 | コマンド |
| ------ | ---- | -------- |
| `crates/contract/tests/backend_gl_unsafe_count.rs` | `backend_gl_unsafe_count_matches_expected` | `cargo test -p fandhe-silicon-contract --features backend-gl --test backend_gl_unsafe_count` |

個数が変わるときの扱いは [unsafe-policy](unsafe-policy.md)。

## 関連

- [unsafe-policy](unsafe-policy.md)
- [contract-backend-set](contract-backend-set.md)
- [wasm32-backend-check](wasm32-backend-check.md)
- [contract-feature-check](contract-feature-check.md)
