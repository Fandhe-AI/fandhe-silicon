# GL の背後実装が受けるパイプラインの入力の種類（TASK-2656）

`backend-gl` の、作る操作に渡る入力の種類を照らすところ。仕様の要点と理由は private spec 側の記録に従う（ポインタのみ）。

## 所在と動き

`crates/contract/src/backend_gl/pipeline_input.rs` にある（TASK-2656 のポインタ）。`#![forbid(unsafe_code)]` で、GL を呼ばず、物を作らない。GL の device の作る操作は、まだこの子を呼ばない。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| `Wgsl` は、ソースと入口の名前を借りたまま返す | `wgsl_is_accepted_as_borrowed_text` |
| MSL の 4 種類・`SpirV`・`Dxil`・CUDA C の 2 種類・`Ptx` は、種類の名前を載せた `ArtifactRejected`（`kind` は `unsupported-input`） | `artifacts_of_other_kinds_are_rejected_by_name` |
| `WgslWithOptions` は、呼んだ操作の名前を載せた `Unsupported`。知らない種類も同じ扱いで、こちらは試験が無い | `wgsl_with_runtime_check_options_is_unsupported_under_the_calling_operation` |

## 完了の条件の確かめ（TASK-2656 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `d46de9fba6e6439ddf485e9e46709d109a60e424`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/4 | #23432 | `bef41842` |

1/4・3/4 の PR は無い。3/4 の試験は 2/4 に入れた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードは 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験 | 「所在と動き」の表の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 3 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | unsafe | squash の親との差の `unsafe` を含む行（出力 (4)） | 足した行も消した行も 0 |
| (6) | 呼ぶ所と、利用者のビルドから届かないこと | 出力 (5) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | 子の外で呼ぶ所は無い（`git grep` の終了コード 1）。試験は ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

出力 (1):

```text
$ for c in bef41842; do git merge-base --is-ancestor $c d46de9fb; echo "$c exit=$?"; done
bef41842 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 589 tests
test result: ok. 589 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 687 tests
test result: ok. 687 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 591 tests
test result: ok. 591 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in bef41842; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== bef41842
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in bef41842; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
bef41842 +0 -0
```

出力 (5):

```text
$ git grep -n 'accept_pipeline_input(' d46de9fb -- crates ':!crates/contract/src/backend_gl/pipeline_input.rs'; echo "exit=$?"
exit=1
```

出力 (6):

```text
$ gh run view 52453952473 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
d46de9fba6e6439ddf485e9e46709d109a60e424
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
```

MetalLib と HLSL に当たる種類は `PipelineInput` に無いので、試験も無い。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
