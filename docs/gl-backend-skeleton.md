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
| `make gl-windows-clippy` | `scripts/gl-windows-clippy.sh` | `x86_64-pc-windows-msvc` で、契約の crate の `backend-gl` だけの組が、試験を含めて clippy の警告なしで通る | `make gl-windows-clippy` | 手元だけ（CI では流さない） |

- `make gl-target-check` は型検査だけでリンクしない。target が未導入のときは終了コード 2 で止まる
- `make gl-target-check` の回帰テストは `make test-gl-target-check`（`scripts/test-gl-target-check.sh`）
- `make gl-windows-clippy` の回帰テストは `make test-gl-windows-clippy`（`scripts/test-gl-windows-clippy.sh`）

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

## 完了の条件の確かめ（6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `5f7d6f13a73deebe16a10a80fe12b844c8b15b97`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/6〜5/6 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `aa36e20b`（#22779）・`683fe762`（#22794）・`cade26af`（#22841）・`cb3259ed`（#22854）・`d77c2c5d`（#22860）。どれも終了コード 0 |
| 2 | 2 つの target の型検査（手元） | `make gl-target-check` | 終了コード 0。10 行がすべて `result=ok` |
| 3 | 型検査の回帰テスト（手元） | `make test-gl-target-check` | 終了コード 0。67 passed、0 failed |
| 4 | wasm32 の検査（手元） | `make wasm-backend-check` | 終了コード 0。4 構成がすべて一致 |
| 5 | モジュールの可視性と `unsafe` の個数（手元） | `cargo test -p fandhe-silicon-contract --features backend-gl --test backend_cfg_gate --test backend_gl_unsafe_count` | 終了コード 0。`backend_gl_module_is_visible` と `backend_gl_unsafe_count_matches_expected` が ok |
| 6 | 依存の増減 0 | 5 つの squash ごとに `git show --name-only --format= <squash> -- '*.lock' deps-approved.toml Cargo.toml .github` と `crates/contract/Cargo.toml` の差 | 前者の出力は空。後者の差は 1/6 の feature の行とコメントだけ |
| 7 | main の push の CI | `gh run view 51085731230` と `git merge-base --is-ancestor d77c2c5d e3bde0d7` | run `51085731230`（headSha `e3bde0d7ab4ce794c7182788822a5c1ba8e2f57d`）は completed / success。祖先の確かめは終了コード 0 |

`make gl-target-check` と `make test-gl-target-check` は CI では流れない。

`make gl-target-check` と `make wasm-backend-check` の `record:` の行。

```text
record: probe=linux_module target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl expect=pass code=- result=ok
record: probe=linux_egl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::egl expect=fail code=E0603 result=ok
record: probe=linux_gl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::gl expect=fail code=E0603 result=ok
record: probe=linux_wgl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::wgl expect=fail code=E0432 result=ok
record: probe=linux_off target=x86_64-unknown-linux-gnu features=contract-core path=backend_gl expect=fail code=E0432 result=ok
record: probe=windows_module target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl expect=pass code=- result=ok
record: probe=windows_wgl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::wgl expect=fail code=E0603 result=ok
record: probe=windows_gl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::gl expect=fail code=E0603 result=ok
record: probe=windows_egl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::egl expect=fail code=E0432 result=ok
record: probe=windows_off target=x86_64-pc-windows-msvc features=contract-core path=backend_gl expect=fail code=E0432 result=ok
record: commit=5f7d6f13a73d configs=4 check=4/4 module=4/4 sdk_wasm32_total=0 sdk_native_total=3
```
