//! 参加者ごとの投入を突き合わせる表（TASK-1802）。
//!
//! 突き合わせの表は錠を持たない。共有する側が錠で包む。錠の順は、その錠、使用の表、集合通信 1 回分の状態。

use std::collections::{HashMap, VecDeque};

use super::request::{self, Call, Checked, Extent, Shape, invalid};
use super::{
    __BackendCollectiveBuffer, __BackendCollectiveDependency, __BackendCollectiveOperation,
    __BackendCollectiveUses, CollectiveCompletion, CollectiveGroup, CollectiveParticipant,
    CollectiveRequest,
};
use crate::capability::BackendKind;
use crate::error::ContractError;
use crate::memory::BufferHandle;

/// 全部の参加者の投入がそろった集合通信。
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __BackendCollectiveMatch<T> {
    /// 仕事の終わりを報告する口。
    pub operation: __BackendCollectiveOperation,
    /// 投入のときに渡された値。rank の順。`Send`・`Receive` では送る側、受ける側の順。
    pub payloads: Vec<T>,
    /// 投入のときに渡された `after`。並びは `payloads` と同じ。
    pub after: Vec<Vec<__BackendCollectiveDependency>>,
}

/// そろうのを待つ集合通信。
struct Waiting<T> {
    shape: Shape,
    operation: __BackendCollectiveOperation,
    extents: Vec<Extent>,
    submitted: Vec<Option<Submitted<T>>>,
}

/// 相手を待つ `Send` か `Receive`。
struct Unpaired<T> {
    sends: bool,
    size: u64,
    operation: __BackendCollectiveOperation,
    extents: Vec<Extent>,
    submitted: Submitted<T>,
}

/// 1 つの参加者の投入から、そろうまで預かる値。
struct Submitted<T> {
    payload: T,
    after: Vec<__BackendCollectiveDependency>,
}

/// 1 つの group の、そろっていない投入の表。
///
/// 落とすと、そろっていない投入の完了の値は `BackendFailure` になり、その範囲は使用の表から外れる。
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __BackendCollectiveMatcher<T> {
    /// rank の順の device の種類と世代。
    devices: Vec<(BackendKind, u64)>,
    waiting: VecDeque<Waiting<T>>,
    /// rank ごとの、次の投入が当たる `waiting` の位置。
    next: Vec<usize>,
    /// 鍵は (送り元, 送り先)。
    unpaired: HashMap<(u32, u32), VecDeque<Unpaired<T>>>,
}

impl<T> __BackendCollectiveMatcher<T> {
    /// `group` の device の並びの、空の表を作る。`group` は借り続けない。
    #[doc(hidden)]
    pub fn __backend_new(group: &CollectiveGroup<'_>) -> Self {
        Self {
            devices: identities(group).collect(),
            waiting: VecDeque::new(),
            next: vec![0; group.devices.len()],
            unpaired: HashMap::new(),
        }
    }

    /// `participant` の投入を受ける。そろったときだけ、2 つ目の値に積む仕事が入る。
    ///
    /// `Send`・`Receive` とほかの要求は別に数えるので、そろう順は投入の順と違うことがある。
    /// その間の順は `after` で示され、そろったときに `__BackendCollectiveMatch::after` で返る。
    ///
    /// # 呼び手が守ること
    ///
    /// - 1 つの rank の仕事は、`__BackendCollectiveMatch::after` のその rank の列が全部 `Complete` になってから始める。
    ///   どれかが `Err` なら始めず、その rank の失敗を報告する。
    /// - そのバッファを使う、先に積んだ upload・download・copy・dispatch があれば、その後に始める。
    /// - そろった仕事は、`payloads` の全部の rank について、成功か失敗を必ず報告する。
    /// - `uses` には、参加者の device の使用の表を渡す。
    /// - その device の upload・download・copy・dispatch も、同じ表の `check` を通す。
    /// - `free` は、同じ表の `in_use` が真の間は、解放を遅らせるか拒む。
    /// - upload・download・copy・dispatch は `check` から列に積むまでを、`free` は `in_use` から解放までを、
    ///   この呼び出しと排他にする。
    /// - `resolve` は参加者の device の記録で答える。ハンドルの申告の大きさ（`BufferHandle::size`）を使わない。
    /// - 2 つ以上のハンドルが指す実体のバッファは `resolve` で拒む。使用の表はハンドルごとに引くので、
    ///   ほかのハンドルからの使用を見つけない。同じ device の中の 2 つのハンドルも同じ。
    ///
    /// # Errors
    ///
    /// 拒むときは表も `uses` も変えない。
    ///
    /// - `resolve` の `Err` はそのまま返る。
    /// - ほかは `InvalidArgument`: 要求の値の誤り、先に来た投入との食い違い、
    ///   範囲の重なり、使用の表の拒否、`participant` の group の device の並びがこの表と違うこと。
    #[doc(hidden)]
    pub fn submit(
        &mut self,
        participant: &CollectiveParticipant<'_, '_>,
        request: &CollectiveRequest<'_>,
        resolve: &dyn Fn(&BufferHandle) -> Result<__BackendCollectiveBuffer, ContractError>,
        uses: &__BackendCollectiveUses,
        after: &[&CollectiveCompletion],
        payload: T,
    ) -> Result<(CollectiveCompletion, Option<__BackendCollectiveMatch<T>>), ContractError> {
        if !identities(participant.group).eq(self.devices.iter().copied()) {
            return Err(invalid("participant belongs to a group of other devices"));
        }
        let checked = request::check(participant, request, resolve)?;
        let call = checked.call;
        match call {
            Call::Group(shape) => {
                self.submit_group(participant, shape, checked, uses, after, payload)
            }
            Call::Pair { peer, size, sends } => {
                let rank = participant.rank();
                let pair = if sends { (rank, peer) } else { (peer, rank) };
                let incoming = Incoming { pair, size, sends };
                self.submit_pair(participant, incoming, checked, uses, after, payload)
            }
        }
    }

    fn submit_group(
        &mut self,
        participant: &CollectiveParticipant<'_, '_>,
        shape: Shape,
        checked: Checked<'_>,
        uses: &__BackendCollectiveUses,
        after: &[&CollectiveCompletion],
        payload: T,
    ) -> Result<(CollectiveCompletion, Option<__BackendCollectiveMatch<T>>), ContractError> {
        let rank = index(participant.rank())?;
        let position = *self.next.get(rank).ok_or_else(|| invalid("unknown rank"))?;
        if let Some(waiting) = self.waiting.get(position) {
            if waiting.shape != shape {
                return Err(invalid(format_args!(
                    "does not match the first submission ({:?}, got {shape:?})",
                    waiting.shape
                )));
            }
            reject_overlap(&waiting.extents, &checked.extents)?;
            uses.check_and_record(&checked.buffers, after, &waiting.operation)?;
        } else {
            let operation =
                __BackendCollectiveOperation::__backend_new(participant.group, shape.op_name());
            uses.check_and_record(&checked.buffers, after, &operation)?;
            self.waiting.push_back(Waiting {
                shape,
                operation,
                extents: Vec::new(),
                submitted: self.next.iter().map(|_| None).collect(),
            });
        }

        // ここから先は失敗しない。
        let waiting = &mut self.waiting[position];
        waiting.extents.extend(checked.extents);
        waiting.submitted[rank] = Some(Submitted::new(payload, after));
        let completion = waiting.operation.completion();
        self.next[rank] += 1;
        if waiting.submitted.iter().any(Option::is_none) {
            return Ok((completion, None));
        }
        // 全部の rank が位置 `position` を投入したなら、それより前も全部そろって抜けている。
        for next in &mut self.next {
            *next -= 1;
        }
        let matched = self
            .waiting
            .remove(position)
            .map(|waiting| matched(waiting.operation, waiting.submitted.into_iter().flatten()));
        Ok((completion, matched))
    }

    fn submit_pair(
        &mut self,
        participant: &CollectiveParticipant<'_, '_>,
        incoming: Incoming,
        checked: Checked<'_>,
        uses: &__BackendCollectiveUses,
        after: &[&CollectiveCompletion],
        payload: T,
    ) -> Result<(CollectiveCompletion, Option<__BackendCollectiveMatch<T>>), ContractError> {
        let Incoming { pair, size, sends } = incoming;
        let counterpart = self
            .unpaired
            .get(&pair)
            .and_then(VecDeque::front)
            .filter(|waiting| waiting.sends != sends);
        if let Some(waiting) = counterpart {
            if waiting.size != size {
                return Err(invalid(format_args!(
                    "peer submitted {} bytes, got {size}",
                    waiting.size
                )));
            }
            reject_overlap(&waiting.extents, &checked.extents)?;
            uses.check_and_record(&checked.buffers, after, &waiting.operation)?;
        }
        if counterpart.is_some()
            && let Some(queue) = self.unpaired.get_mut(&pair)
            && let Some(waiting) = queue.pop_front()
        {
            if queue.is_empty() {
                self.unpaired.remove(&pair);
            }
            let incoming = Submitted::new(payload, after);
            let submitted = if sends {
                [incoming, waiting.submitted]
            } else {
                [waiting.submitted, incoming]
            };
            let matched = matched(waiting.operation, submitted);
            return Ok((matched.operation.completion(), Some(matched)));
        }
        let operation = __BackendCollectiveOperation::__backend_new_pair(
            participant.group,
            "send_receive",
            pair,
        );
        uses.check_and_record(&checked.buffers, after, &operation)?;
        let completion = operation.completion();
        self.unpaired.entry(pair).or_default().push_back(Unpaired {
            sends,
            size,
            operation,
            extents: checked.extents,
            submitted: Submitted::new(payload, after),
        });
        Ok((completion, None))
    }
}

/// 仕事を積んでいない投入を取り下げる。
impl<T> Drop for __BackendCollectiveMatcher<T> {
    fn drop(&mut self) {
        for waiting in self.waiting.drain(..) {
            waiting.operation.withdraw();
        }
        for unpaired in self.unpaired.drain().flat_map(|(_, queue)| queue) {
            unpaired.operation.withdraw();
        }
    }
}

impl<T> Submitted<T> {
    fn new(payload: T, after: &[&CollectiveCompletion]) -> Self {
        Self {
            payload,
            after: after
                .iter()
                .map(|completion| __BackendCollectiveDependency::new(completion))
                .collect(),
        }
    }
}

fn matched<T>(
    operation: __BackendCollectiveOperation,
    submitted: impl IntoIterator<Item = Submitted<T>>,
) -> __BackendCollectiveMatch<T> {
    let (payloads, after) = submitted
        .into_iter()
        .map(|submitted| (submitted.payload, submitted.after))
        .unzip();
    __BackendCollectiveMatch {
        operation,
        payloads,
        after,
    }
}

fn identities(group: &CollectiveGroup<'_>) -> impl Iterator<Item = (BackendKind, u64)> {
    group
        .devices
        .iter()
        .map(|device| (device.backend(), device.generation()))
}

/// `Send`・`Receive` の投入の、突き合わせに使う値。
struct Incoming {
    pair: (u32, u32),
    size: u64,
    sends: bool,
}

fn index(rank: u32) -> Result<usize, ContractError> {
    usize::try_from(rank).map_err(|_| invalid("unknown rank"))
}

fn reject_overlap(first: &[Extent], second: &[Extent]) -> Result<(), ContractError> {
    if first.iter().any(|a| second.iter().any(|b| a.overlaps(b))) {
        return Err(invalid("range overlaps a range of another rank"));
    }
    Ok(())
}
