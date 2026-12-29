//! BLAS の圧縮の準備の状態（TASK-684）。

use crate::error::ContractError;

const ERR_STATE: &str = "BLAS compaction cannot be prepared in the current state";
const ERR_NO_BUILD: &str = "BLAS has no build to compact";
const ERR_NOT_ALLOWED: &str = "BLAS was not built to allow compaction";

/// BLAS 1 つの圧縮の準備の状態。
///
/// 状態を持つだけで、callback `C` は呼ばずに返す。呼ぶ側は、返った callback を錠を放してから
/// 呼ぶ。[`Self::cancel`] で返った callback には `ContractError::InvalidArgument` を渡す。
/// `cancel` は、構築を記録したときと BLAS を解放する前に呼ぶ。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::BlasCompaction;
/// let mut state = BlasCompaction::new();
/// assert!(state.begin(Some(1), true, "callback").is_ok());
/// assert_eq!(state.finish(1, Some(64)), Some(("callback", true)));
/// assert_eq!(state.compacted_size(1), Some(64));
/// ```
///
/// `clone` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::ray_tracing::BlasCompaction;
/// let state = BlasCompaction::<u32>::new();
/// let _ = state.clone();
/// ```
#[derive(Debug)]
pub struct BlasCompaction<C> {
    state: State<C>,
}

#[derive(Debug)]
enum State<C> {
    Unprepared,
    Preparing { build: u64, callback: C },
    Ready { build: u64, size: u64 },
    Compacted,
}

impl<C> BlasCompaction<C> {
    /// 準備していない状態で始める。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: State::Unprepared,
        }
    }

    /// 圧縮で作った BLAS の状態で始める。この値は準備を始められない。
    #[must_use]
    pub const fn from_compaction() -> Self {
        Self {
            state: State::Compacted,
        }
    }

    /// 構築 `build` に対する準備を始める。`allowed` は圧縮を許す構築かを表す。
    ///
    /// # Errors
    ///
    /// 準備していない状態で、`build` が `Some`、`allowed` が `true` のとき以外は、
    /// `ContractError::InvalidArgument` と `callback` を返し、状態を変えない。
    pub fn begin(
        &mut self,
        build: Option<u64>,
        allowed: bool,
        callback: C,
    ) -> Result<(), (ContractError, C)> {
        let refusal = match (&self.state, build) {
            (State::Unprepared, Some(build)) if allowed => {
                self.state = State::Preparing { build, callback };
                return Ok(());
            }
            (State::Unprepared, Some(_)) => ERR_NOT_ALLOWED,
            (State::Unprepared, None) => ERR_NO_BUILD,
            _ => ERR_STATE,
        };
        Err((
            ContractError::InvalidArgument(refusal.to_string()),
            callback,
        ))
    }

    /// 構築 `build` の準備を終え、callback と成否を返す。
    ///
    /// `size` が 0 でない `Some` なら `true`。ほかは `false` で、準備していない状態に戻る。
    /// 準備中でないときと `build` が違うときは `None` で、何も変えない。
    /// `false` のときに callback へ渡すエラーは呼ぶ側が決める。
    #[must_use]
    pub fn finish(&mut self, build: u64, size: Option<u64>) -> Option<(C, bool)> {
        match core::mem::replace(&mut self.state, State::Unprepared) {
            State::Preparing {
                build: begun,
                callback,
            } if begun == build => {
                let size = size.filter(|&size| size != 0);
                if let Some(size) = size {
                    self.state = State::Ready { build, size };
                }
                Some((callback, size.is_some()))
            }
            other => {
                self.state = other;
                None
            }
        }
    }

    /// 準備を取り消す。準備中なら callback を返す。
    ///
    /// 準備中と準備の完了した状態は、準備していない状態に戻る。圧縮で作った状態は変えない。
    #[must_use]
    pub fn cancel(&mut self) -> Option<C> {
        match core::mem::replace(&mut self.state, State::Unprepared) {
            State::Preparing { callback, .. } => Some(callback),
            State::Compacted => {
                self.state = State::Compacted;
                None
            }
            State::Unprepared | State::Ready { .. } => None,
        }
    }

    /// 準備が完了しているかを返す。
    #[must_use]
    pub fn is_ready(&self) -> bool {
        matches!(self.state, State::Ready { .. })
    }

    /// 構築 `build` の圧縮後の大きさ。準備が完了し、`build` が同じときだけ `Some`。
    #[must_use]
    pub fn compacted_size(&self, build: u64) -> Option<u64> {
        match self.state {
            State::Ready { build: read, size } if read == build => Some(size),
            _ => None,
        }
    }
}

impl<C> Default for BlasCompaction<C> {
    fn default() -> Self {
        Self::new()
    }
}
