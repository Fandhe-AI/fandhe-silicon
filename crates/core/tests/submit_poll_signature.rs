//! `CommandQueue` の `poll`・`poll_ex`・`on_complete` の戻り値の型を、関数ポインタの型に束ねて固定する公開テスト（TASK-2937 のポインタのみ）。
//!
//! device に触らない型の固定で、コンパイルが通ること自体が確かめになる。対比として、feature `native-blocking-wait` の裏の
//! `wait_blocking` が `Result<(), ContractError>` を返すことも束ねる。feature の分岐は関数の本体の中にあり、試験の本数は feature で変わらない。
//! 別 device の印を渡したときの振る舞いは `crates/contract/tests/backend_*_foreign_token.rs` が持つ（TASK-353 のポインタのみ）。

use fandhe_silicon_core::error::{CompletionState, CompletionStateEx};
use fandhe_silicon_core::execution::{CommandQueue, SubmitToken};

/// `poll`・`poll_ex` を関数ポインタの型に束ねる。戻り値が `Result` ならコンパイルが通らない。
fn poll_shapes<Q: CommandQueue + ?Sized>() {
    let _: fn(&Q, SubmitToken) -> CompletionState = Q::poll;
    let _: fn(&Q, SubmitToken) -> CompletionStateEx = Q::poll_ex;
}

/// `on_complete` を関数ポインタの型に束ねる。native は callback が `Send`、wasm32 は `Send` なし。
fn on_complete_shape<Q: CommandQueue + ?Sized>() {
    #[cfg(not(target_arch = "wasm32"))]
    type Callback = Box<dyn FnOnce(CompletionState) + Send>;
    #[cfg(target_arch = "wasm32")]
    type Callback = Box<dyn FnOnce(CompletionState)>;
    let _: fn(&Q, SubmitToken, Callback) = Q::on_complete;
}

/// `wait_blocking` を関数ポインタの型に束ねる。feature が無いビルドでは本体が空。
fn wait_blocking_shape<Q: CommandQueue + ?Sized>() {
    #[cfg(feature = "native-blocking-wait")]
    {
        let _: fn(
            &Q,
            SubmitToken,
            Option<std::time::Duration>,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> = Q::wait_blocking;
    }
}

// CMD-26
#[test]
fn poll_and_poll_ex_return_completion_states_not_results() {
    poll_shapes::<dyn CommandQueue>();
}

// CMD-26
#[test]
fn on_complete_returns_nothing_and_takes_a_completion_state_callback() {
    on_complete_shape::<dyn CommandQueue>();
}

// CMD-26
#[test]
fn wait_blocking_returns_a_result_for_contrast() {
    wait_blocking_shape::<dyn CommandQueue>();
}
