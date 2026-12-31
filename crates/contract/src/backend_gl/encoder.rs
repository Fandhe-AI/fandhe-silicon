//! 記録中の記録先と、そこに積んだ GL の命令の列を持つ子モジュール（TASK-2686 のポインタ）。
//!
//! GL は呼ばない。`Current` を受け取らないので、記録も破棄も GL に届かない。命令で GL を呼ぶのは、列を取り出した側の仕事。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no product code records binding, query, texture copy or barrier commands"
    )
)]

use super::device::TextureCopy;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::__BackendSharedEncoderCloser;

use super::bind_group::Bound;
use super::device::CheckedRange;
use super::transition::BufferUses;

/// 記録した GL の命令 1 つ。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Command {
    /// 種類ごとの slot に、束縛の組の資源を 1 つ束縛する。sampler の slot は、テクスチャの slot と別に数えたもの。
    Bind { slot: u8, bound: Bound },
    /// `set` の組の `index` 番の query で、遮蔽の問合せを始める。
    BeginQuery { set: u64, index: u32 },
    /// 始まっている遮蔽の問合せを終える。`set` は始めた命令の組で、GL に渡す target を引くために持つ。
    EndQuery { set: u64 },
    /// `set` の組の `index` 番の query に、時刻を書く。
    WriteTimestamp { set: u64, index: u32 },
    /// `src` の `src_offset` から `size` バイトを、`dst` の `dst_offset` へ写す。
    CopyBuffer {
        src: u64,
        src_offset: u64,
        dst: u64,
        dst_offset: u64,
        size: u64,
    },
    /// `buffer` の `offset` から `size` バイトを 0 で埋める。
    ClearBuffer { buffer: u64, offset: u64, size: u64 },
    /// `pipeline` を `ranges` の束縛で `groups` の数だけ走らせる。
    ///
    /// 使う物を持たないので、束縛するバッファごとの `Use` を前に、barrier を後ろに、一緒に足す。
    Dispatch {
        pipeline: u64,
        ranges: Vec<CheckedRange>,
        groups: [u32; 3],
    },
    /// `Dispatch` の、workgroup の数を `buffer` の `offset` バイト目から読む形。使う物の扱いは同じで、`buffer` の
    /// `Use` も一緒に足す。
    DispatchIndirect {
        pipeline: u64,
        ranges: Vec<CheckedRange>,
        buffer: u64,
        offset: u64,
    },
    /// `set` の組の `first` 番から `count` 個の結果を、`buffer` の `offset` から 8 バイトずつ書く。
    ResolveQuerySet {
        set: u64,
        first: u32,
        count: u32,
        buffer: u64,
        offset: u64,
    },
    /// バッファの中身をテクスチャへ写す。
    CopyBufferToTexture(TextureCopy),
    /// `buffer` を `to` の用途で使う前に、shader の書き込みを見えるようにする。
    BufferBarrier { buffer: u64, to: BufferUses },
    /// テクスチャを使う前に、shader の書き込みを見えるようにする。`bits` は `glMemoryBarrier` の旗。
    TextureBarrier { bits: u32 },
    /// 試験で列の順を見分ける命令。
    #[cfg(test)]
    Numbered(u32),
    /// 試験で、識別子のバッファを束縛する命令。
    #[cfg(test)]
    BindBuffer(u64),
    /// GL を呼ばずに、使ったことだけを残す命令。
    Use(Used),
}

/// 命令が使う物。GL の名前は持たず、投入のときに device の表から引く識別子で指す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Used {
    Buffer(u64),
    Texture(u64),
    Sampler(u64),
    QuerySet(u64),
}

/// 記録の中で、始まって終わっていない遮蔽の問合せの組。同時に始められるのは 1 つだけ。
pub(super) fn open_query(recorded: &[Command]) -> Option<u64> {
    let last = recorded.iter().rev().find_map(|command| match *command {
        Command::BeginQuery { set, .. } => Some(Some(set)),
        Command::EndQuery { .. } => Some(None),
        _ => None,
    });
    last.flatten()
}

impl Command {
    /// 使う物（多くて 2 つ）。ここで返した物だけが、投入の完了まで GL から消されずに残る。
    pub(super) fn used(&self) -> [Option<Used>; 2] {
        let one = match *self {
            Self::Bind { ref bound, .. } => Some(match *bound {
                Bound::Buffer { id, .. } => Used::Buffer(id),
                Bound::Sampler { id } => Used::Sampler(id),
                Bound::Texture { id, .. } | Bound::Image { id, .. } => Used::Texture(id),
            }),
            Self::BeginQuery { set, .. }
            | Self::EndQuery { set }
            | Self::WriteTimestamp { set, .. } => Some(Used::QuerySet(set)),
            Self::ClearBuffer { buffer, .. } | Self::BufferBarrier { buffer, .. } => {
                Some(Used::Buffer(buffer))
            }
            Self::TextureBarrier { .. } | Self::Dispatch { .. } | Self::DispatchIndirect { .. } => {
                None
            }
            Self::CopyBuffer { src, dst, .. } => {
                return [Some(Used::Buffer(src)), Some(Used::Buffer(dst))];
            }
            Self::CopyBufferToTexture(copy) => {
                return [Some(Used::Buffer(copy.src)), Some(Used::Texture(copy.dst))];
            }
            Self::ResolveQuerySet { set, buffer, .. } => {
                return [Some(Used::QuerySet(set)), Some(Used::Buffer(buffer))];
            }
            #[cfg(test)]
            Self::Numbered(_) => None,
            #[cfg(test)]
            Self::BindBuffer(id) => Some(Used::Buffer(id)),
            Self::Use(used) => Some(used),
        };
        [one, None]
    }
}

/// device の記録中の表。記録先の識別子ごとに、命令の列と、GL へ送る名前を持つ。
///
/// `CommandEncoder` が落ちると、共通の crate が `close` を呼んで、その記録を消す。
#[derive(Default)]
pub(super) struct OpenEncoders(
    Mutex<BTreeMap<u64, Vec<Command>>>,
    /// 名前を持つ記録先だけが載る。錠は、命令の列、名前の順に取る。
    Mutex<BTreeMap<u64, CString>>,
);

impl OpenEncoders {
    /// 表の錠を取る。panic したスレッドが持っていても、中身はどの操作の間でも整っているので使う。
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, Vec<Command>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 名前の表の錠を取る。扱いは `lock` と同じ。
    fn lock_labels(&self) -> MutexGuard<'_, BTreeMap<u64, CString>> {
        self.1.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `id` の記録先の名前を `label` に置き換える。`None` は名前なし。`label` は、記録先を照らした後にだけ呼ぶ。
    ///
    /// 識別子はプロセス全体で重ならないので、0 でなくこの表に無い記録先は別の device のもの（`DeviceMismatch`）。
    /// 0 は `InvalidArgument`。`label` の失敗はそのまま返し、前の名前を変えない。
    pub(super) fn set_label(
        &self,
        id: u64,
        label: impl FnOnce() -> Result<Option<CString>, ContractError>,
    ) -> Result<(), ContractError> {
        let open = self.lock();
        if id == 0 {
            return Err(not_open());
        }
        if !open.contains_key(&id) {
            return Err(ContractError::DeviceMismatch);
        }
        match label()? {
            Some(label) => self.lock_labels().insert(id, label),
            None => self.lock_labels().remove(&id),
        };
        Ok(())
    }

    /// `ids` の記録先の名前を、渡した順に外して返す。
    pub(super) fn take_labels(&self, ids: &[u64]) -> Vec<Option<CString>> {
        let mut labels = self.lock_labels();
        ids.iter().map(|id| labels.remove(id)).collect()
    }

    /// `id` の記録を空の列で始める。`id` は `__backend_next_encoder_id` が払い出した値。
    pub(super) fn begin(&self, id: u64) {
        self.lock().insert(id, Vec::new());
    }

    /// `id` が記録中かを照らす。記録中でなければ `InvalidArgument`。
    pub(super) fn check_open(&self, id: u64) -> Result<(), ContractError> {
        self.lock()
            .contains_key(&id)
            .then_some(())
            .ok_or_else(not_open)
    }

    /// `id` の列の末尾に命令を足す。記録中でなければ `InvalidArgument`。
    pub(super) fn record(&self, id: u64, command: Command) -> Result<(), ContractError> {
        self.record_all(id, [command])
    }

    /// `id` の列を `command` に渡し、返した命令を末尾に足す。記録中でなければ `command` を呼ばずに `InvalidArgument`。
    ///
    /// `command` がエラーを返せば、何も足さない。表の錠を持って呼ぶので、`command` の中でこの表を使わないこと。
    pub(super) fn record_with(
        &self,
        id: u64,
        command: impl FnOnce(&[Command]) -> Result<Command, ContractError>,
    ) -> Result<(), ContractError> {
        let mut open = self.lock();
        let recorded = open.get_mut(&id).ok_or_else(not_open)?;
        let command = command(recorded)?;
        recorded.push(command);
        Ok(())
    }

    /// `id` の列の末尾に、命令を順に足す。間にほかの命令は入らない。記録中でなければ `InvalidArgument` で、1 つも足さない。
    pub(super) fn record_all(
        &self,
        id: u64,
        commands: impl IntoIterator<Item = Command>,
    ) -> Result<(), ContractError> {
        let mut open = self.lock();
        open.get_mut(&id).ok_or_else(not_open)?.extend(commands);
        Ok(())
    }

    /// 記録を終え、`ids` の順に命令の列を取り出す。
    ///
    /// 1 つでも記録中でないか、同じ識別子が 2 回あれば `InvalidArgument` で、どの記録も終えない。
    pub(super) fn finish(&self, ids: &[u64]) -> Result<Vec<Vec<Command>>, ContractError> {
        let mut open = self.lock();
        let mut finished = BTreeMap::new();
        for id in ids {
            let Some(commands) = open.remove(id) else {
                open.append(&mut finished);
                return Err(not_open());
            };
            finished.insert(*id, commands);
        }
        // 上で全部の識別子が 1 回ずつ入っている。
        Ok(ids.iter().filter_map(|id| finished.remove(id)).collect())
    }

    /// 記録中の記録先の数。
    pub(super) fn count(&self) -> usize {
        self.lock().len()
    }
}

impl __BackendSharedEncoderCloser for OpenEncoders {
    /// `id` の記録と名前を消す。記録中でなければ何もしない。
    fn close(&self, id: u64) {
        let mut open = self.lock();
        open.remove(&id);
        self.lock_labels().remove(&id);
    }
}

/// 記録中でない記録先を渡されたときのエラー。
fn not_open() -> ContractError {
    ContractError::InvalidArgument("encoder is not open on this device".to_owned())
}

#[cfg(test)]
mod tests {
    use super::Command::Numbered;
    use super::*;

    /// 識別子 1・2・3 の記録を始め、1 に 2 つ、2 に 1 つの命令を積んだ表。
    fn recorded() -> OpenEncoders {
        let open = OpenEncoders::default();
        for id in 1..=3 {
            open.begin(id);
        }
        for (id, number) in [(1, 10), (2, 20), (1, 11)] {
            open.record(id, Numbered(number)).unwrap();
        }
        open
    }

    // GL-280
    #[test]
    fn a_finished_recording_returns_its_commands_in_order() {
        let open = recorded();
        assert_eq!(open.count(), 3);
        // 渡した識別子の順で返す。
        assert_eq!(
            open.finish(&[2, 1]),
            Ok(vec![vec![Numbered(20)], vec![Numbered(10), Numbered(11)]])
        );
        assert_eq!(open.count(), 1);
        // 何も積まなければ、空の列。
        assert_eq!(open.finish(&[3]), Ok(vec![vec![]]));
        assert_eq!(open.finish(&[]), Ok(vec![]));
        assert_eq!(open.count(), 0);
    }

    // GL-280
    #[test]
    fn a_closed_recording_is_gone_and_the_others_stay() {
        let open = recorded();
        open.close(1);
        assert_eq!(open.count(), 2);
        assert_eq!(open.record(1, Numbered(12)), Err(not_open()));
        assert_eq!(open.finish(&[1]), Err(not_open()));
        // 2 回目の `close` と、始めていない識別子では何も起きない。
        open.close(1);
        open.close(0);
        assert_eq!(open.finish(&[2, 3]), Ok(vec![vec![Numbered(20)], vec![]]));
    }

    #[test]
    fn a_rejected_finish_ends_no_recording() {
        for ids in [&[1, 2, 4][..], &[4, 1], &[1, 2, 1], &[0]] {
            let open = recorded();
            assert_eq!(open.finish(ids), Err(not_open()), "{ids:?}");
            assert_eq!(open.count(), 3, "{ids:?}");
            // 中身も残り、続きを記録できる。
            open.record(1, Numbered(12)).unwrap();
            assert_eq!(
                open.finish(&[1, 2]),
                Ok(vec![
                    vec![Numbered(10), Numbered(11), Numbered(12)],
                    vec![Numbered(20)]
                ]),
                "{ids:?}"
            );
        }
    }

    #[test]
    fn a_finished_recording_takes_no_more_commands() {
        let open = recorded();
        assert!(open.finish(&[1]).is_ok());
        assert_eq!(open.record(1, Numbered(12)), Err(not_open()));
        assert_eq!(open.finish(&[1]), Err(not_open()));
    }
}
