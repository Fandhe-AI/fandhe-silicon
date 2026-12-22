//! GPU も背後実装も使わずに、集合通信の参加者を模す値（TASK-1801）。
//!
//! 各 rank の投入は `arrive`、仕事の終わりは `finish`・`fail` を呼び出し側が呼んで進める。
//! バッファはホストのバイト列で持つ。feature `test-support` の裏。

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::collective::{
    __BackendCollectiveOperation, __BackendCollectiveUses, CollectiveCompletion, CollectiveGroup,
};
use crate::error::ContractError;
use crate::memory::{BufferHandle, BufferUsage};

type Work = Box<dyn FnOnce(&mut [Vec<u8>]) + Send>;

/// `work` を流す前の入力。
struct Pending {
    buffers: Vec<Vec<u8>>,
    work: Work,
}

struct Progress {
    arrived: Vec<bool>,
    ended: Vec<bool>,
    pending: Option<Pending>,
}

/// 模擬の集合通信 1 回分。全部の rank の報告の前に落とすと、先の失敗が無ければ `BackendFailure` になる。
pub struct StubCollective {
    operation: __BackendCollectiveOperation,
    uses: __BackendCollectiveUses,
    /// 添字は rank。使用の表の鍵にする。
    handles: Vec<BufferHandle>,
    progress: Mutex<Progress>,
    results: Arc<OnceLock<Vec<Vec<u8>>>>,
}

impl StubCollective {
    /// `buffers[r]` を rank `r` のバッファにする。`group` は借り続けない。
    ///
    /// `work` は最後の `finish` が 1 回だけ流し、全部の rank のバッファを書き換えられる。
    ///
    /// # Errors
    ///
    /// `buffers.len()` が `group.size()` と違えば `InvalidArgument`。
    pub fn new(
        group: &CollectiveGroup<'_>,
        buffers: Vec<Vec<u8>>,
        work: Work,
    ) -> Result<Self, ContractError> {
        if u32::try_from(buffers.len()) != Ok(group.size()) {
            return Err(invalid("buffer count does not match the group size"));
        }
        let handles = (0..group.size())
            .zip(&buffers)
            .map(|(rank, buffer)| {
                let generation = group.participant(rank)?.__backend_device().generation();
                let len = u64::try_from(buffer.len())
                    .map_err(|_| invalid("buffer length does not fit in u64"))?;
                Ok(BufferHandle::__backend_new(
                    generation,
                    u64::from(rank),
                    u64::from(rank),
                    len,
                    BufferUsage::STORAGE,
                ))
            })
            .collect::<Result<Vec<_>, ContractError>>()?;
        let size = handles.len();
        Ok(Self {
            operation: __BackendCollectiveOperation::__backend_new(group, "stub_collective"),
            uses: __BackendCollectiveUses::default(),
            handles,
            progress: Mutex::new(Progress {
                arrived: vec![false; size],
                ended: vec![false; size],
                pending: Some(Pending { buffers, work }),
            }),
            results: Arc::new(OnceLock::new()),
        })
    }

    /// `rank` の投入。その rank のバッファを使用の表に載せ、完了の値を返す。
    ///
    /// # Errors
    ///
    /// `rank >= size` と 2 回目の呼び出しは `InvalidArgument`。
    pub fn arrive(&self, rank: u32) -> Result<CollectiveCompletion, ContractError> {
        let (index, handle) = self.rank_handle(rank)?;
        self.uses.record(handle, &self.operation);
        match self.lock().arrived.get_mut(index) {
            Some(arrived) if !*arrived => *arrived = true,
            _ => return Err(invalid("rank has already arrived")),
        }
        Ok(self.operation.completion())
    }

    /// `rank` の仕事が成功で終わる。最後の呼び出しは `work` を流してから報告する。
    ///
    /// # Errors
    ///
    /// `rank >= size`、`arrive` していない rank が残る間の呼び出し、`finish`・`fail` を
    /// 呼んだ rank への呼び出しは `InvalidArgument`（状態は変わらない）。
    pub fn finish(&self, rank: u32) -> Result<(), ContractError> {
        let (index, _) = self.rank_handle(rank)?;
        let pending = {
            let mut progress = self.lock();
            if progress.arrived.contains(&false) {
                return Err(invalid("not every rank has arrived"));
            }
            end(&mut progress, index)?;
            if progress.ended.contains(&false) {
                None
            } else {
                progress.pending.take()
            }
        };
        if let Some(Pending { mut buffers, work }) = pending {
            work(&mut buffers);
            // `pending` を取り出せるのは 1 回だけなので、ここは必ず空。
            let _ = self.results.set(buffers);
        }
        self.operation.report_done(rank)
    }

    /// `rank` の仕事が `error` で失敗する。以後 `work` は流れない。
    ///
    /// # Errors
    ///
    /// `rank >= size` と、`finish`・`fail` を呼んだ rank への呼び出しは `InvalidArgument`。
    pub fn fail(&self, rank: u32, error: ContractError) -> Result<(), ContractError> {
        let (index, _) = self.rank_handle(rank)?;
        let pending = {
            let mut progress = self.lock();
            end(&mut progress, index)?;
            progress.pending.take()
        };
        // `work` の後始末は錠の外で行う。
        drop(pending);
        self.operation.report_failed(rank, error)
    }

    /// `rank` のバッファを読む投入。使用の表の照らしを通ったときだけ受ける。待たない。
    ///
    /// # Errors
    ///
    /// `rank >= size` は `InvalidArgument`。ほかは `__BackendCollectiveUses::check` の返し。
    pub fn read(
        &self,
        rank: u32,
        after: &[&CollectiveCompletion],
    ) -> Result<StubRead, ContractError> {
        let (index, handle) = self.rank_handle(rank)?;
        self.uses.check(handle, after)?;
        Ok(StubRead {
            completion: self.operation.completion(),
            results: Arc::clone(&self.results),
            index,
        })
    }

    fn rank_handle(&self, rank: u32) -> Result<(usize, &BufferHandle), ContractError> {
        usize::try_from(rank)
            .ok()
            .and_then(|index| self.handles.get(index).map(|handle| (index, handle)))
            .ok_or_else(|| invalid("rank is not less than the group size"))
    }

    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// [`StubCollective::read`] が受けた投入。
pub struct StubRead {
    completion: CollectiveCompletion,
    results: Arc<OnceLock<Vec<Vec<u8>>>>,
    index: usize,
}

impl StubRead {
    /// 待たずに、`work` を流した後のその rank のバッファの写しを返す。結果が無い間は `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 集合通信が失敗していれば、`CollectiveCompletion::poll` と同じ値。
    pub fn bytes(&self) -> Result<Option<Vec<u8>>, ContractError> {
        // 結果があるときは `poll` を呼ばない（`Complete` を返すと完了を見たことになる）。
        if let Some(bytes) = self.copy() {
            return Ok(Some(bytes));
        }
        self.completion.poll()?;
        Ok(self.copy())
    }

    fn copy(&self) -> Option<Vec<u8>> {
        self.results.get()?.get(self.index).cloned()
    }
}

/// `index` の rank の仕事を終わりにする。2 回目は拒む。
fn end(progress: &mut Progress, index: usize) -> Result<(), ContractError> {
    match progress.ended.get_mut(index) {
        Some(ended) if !*ended => {
            *ended = true;
            Ok(())
        }
        _ => Err(invalid("rank has already finished or failed")),
    }
}

fn invalid(reason: &str) -> ContractError {
    ContractError::InvalidArgument(format!("stub collective: {reason}"))
}
