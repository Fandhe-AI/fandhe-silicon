//! 失敗した起動の印の表（TASK-1576 のポインタ）。
//!
//! `LaunchFailureMarks` は、完了の値が実行時のエラーだった起動の束縛に印を付け、
//! 印のある束縛を持つ後の起動を `ContractError::PropagatedFailure` で止める。
//! 印は全範囲の書き直しと解放で消える。表は `Device` の経路に配線されない純粋な部品で、
//! 呼び出し側が渡した完了の値と束縛だけで動く。
//! この module は feature の条件なしで公開される。

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{CompletionStateEx, ContractError};
use crate::memory::BufferHandle;

/// バッファの鍵（device の識別子と id の組）。
type Key = (u64, u64);

fn key_of(buffer: &BufferHandle) -> Key {
    (buffer.__backend_device_id(), buffer.__backend_id())
}

/// 1 つのバッファの印。`root` は根の印、`roots` は伝わった印の根の集合。
#[derive(Debug, Default)]
struct Mark {
    root: bool,
    roots: BTreeSet<Key>,
}

/// 失敗した起動の印の表。
///
/// 行があるのは印を持つバッファだけで、`on_free` と全範囲の `on_upload` で除かれる。
/// 錠を持たないので、並行の扱いは呼び出し側が決める。
///
/// ```
/// use fandhe_silicon_core::error::{CompletionStateEx, ContractError};
/// use fandhe_silicon_core::launch_failure_mark::LaunchFailureMarks;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
///
/// let buf = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let mut marks = LaunchFailureMarks::new();
/// marks.observe(CompletionStateEx::RuntimeError, [&buf]);
/// assert_eq!(
///     marks.check_launch("dispatch", [&buf]),
///     Err(ContractError::PropagatedFailure { op: "dispatch" })
/// );
/// marks.on_upload(&buf, 0, 64, 64);
/// assert_eq!(marks.check_launch("dispatch", [&buf]), Ok(()));
/// ```
///
/// 完了の値が `Unknown` のときは印を付けない。
///
/// ```
/// use fandhe_silicon_core::error::CompletionStateEx;
/// use fandhe_silicon_core::launch_failure_mark::LaunchFailureMarks;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
///
/// let buf = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let mut marks = LaunchFailureMarks::new();
/// marks.observe(CompletionStateEx::Unknown, [&buf]);
/// assert_eq!(marks.check_launch("dispatch", [&buf]), Ok(()));
/// ```
#[derive(Debug, Default)]
pub struct LaunchFailureMarks {
    rows: BTreeMap<Key, Mark>,
}

impl LaunchFailureMarks {
    /// 空の表を作る。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 投入の完了の値を受ける。`RuntimeError` のときだけ、渡した束縛のすべてに根の印を付ける。
    pub fn observe<'a>(
        &mut self,
        state: CompletionStateEx,
        bound: impl IntoIterator<Item = &'a BufferHandle>,
    ) {
        match state {
            CompletionStateEx::RuntimeError => {
                for buffer in bound {
                    self.rows.entry(key_of(buffer)).or_default().root = true;
                }
            }
            CompletionStateEx::Pending
            | CompletionStateEx::Complete
            | CompletionStateEx::Lost
            | CompletionStateEx::Unknown => {}
        }
    }

    /// 記録の時点の照らし。
    ///
    /// 束縛のどれにも印が無ければ `Ok(())` で表を変えない。
    /// 印があれば、束縛のすべてに伝わった印を付けて `PropagatedFailure { op }` を返す。
    /// 根の印は消さない。
    pub fn check_launch<'a>(
        &mut self,
        op: &'static str,
        bound: impl IntoIterator<Item = &'a BufferHandle>,
    ) -> Result<(), ContractError> {
        self.check_keys(op, bound.into_iter().map(key_of).collect())
    }

    /// 投入の時点の照らし。起動ごとの束縛の列を受け、1 つでも印があれば全部の起動の束縛に伝える。
    pub fn check_submission(
        &mut self,
        op: &'static str,
        launches: &[&[&BufferHandle]],
    ) -> Result<(), ContractError> {
        let keys = launches
            .iter()
            .flat_map(|launch| launch.iter().copied())
            .map(key_of)
            .collect();
        self.check_keys(op, keys)
    }

    fn check_keys(&mut self, op: &'static str, keys: Vec<Key>) -> Result<(), ContractError> {
        let mut union: BTreeSet<Key> = BTreeSet::new();
        let mut marked = false;
        for key in &keys {
            if let Some(mark) = self.rows.get(key) {
                marked = true;
                if mark.root {
                    union.insert(*key);
                }
                union.extend(mark.roots.iter().copied());
            }
        }
        if !marked {
            return Ok(());
        }
        for key in keys {
            self.rows
                .entry(key)
                .or_default()
                .roots
                .extend(union.iter().copied());
        }
        Err(ContractError::PropagatedFailure { op })
    }

    /// 書き込みを受ける。全範囲（`dst_offset == 0` かつ `len` が `allocated_len` と等しい）のときだけ、
    /// そのバッファの印を消し、ほかのバッファの根の集合からも除く。部分の書き込みは何もしない。
    pub fn on_upload(
        &mut self,
        buffer: &BufferHandle,
        dst_offset: u64,
        len: usize,
        allocated_len: u64,
    ) {
        if dst_offset == 0 && u64::try_from(len) == Ok(allocated_len) {
            self.clear(key_of(buffer));
        }
    }

    /// 解放を受ける。そのバッファの印と行を除く。
    pub fn on_free(&mut self, buffer: &BufferHandle) {
        self.clear(key_of(buffer));
    }

    fn clear(&mut self, key: Key) {
        self.rows.remove(&key);
        for mark in self.rows.values_mut() {
            mark.roots.remove(&key);
        }
        self.rows
            .retain(|_, mark| mark.root || !mark.roots.is_empty());
    }
}

/// ロスト、引数と能力の検査、印の照らしの順で起動の記録を通す。
///
/// 1. `lost` が `Some(generation)` なら `DeviceLost { generation }` を返す。`check_arguments` を呼ばず、表を変えない。
/// 2. `check_arguments` が `Err` ならそのまま返す。表を変えない。
/// 3. 最後に `check_launch` の値を返す。
///
/// 引数と能力の検査（`entry_gate::admit_entry` を含む）は `check_arguments` の中で行う。
/// ロストの後は、`check_arguments` の値にも印にも依らず `DeviceLost` が返る。
/// 書き込みと解放は印で止めないので、この関数を通さず `on_upload`・`on_free` を直に呼ぶ。
///
/// # Errors
///
/// `DeviceLost`、`check_arguments` の `Err`、束縛に印があるときの `PropagatedFailure { op }` を返す。
///
/// ```
/// use std::cell::Cell;
///
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::launch_failure_mark::{LaunchFailureMarks, admit_launch};
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
///
/// let buf = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let mut marks = LaunchFailureMarks::new();
/// let calls = Cell::new(0);
/// let result = admit_launch(
///     Some(3),
///     || {
///         calls.set(calls.get() + 1);
///         Ok(())
///     },
///     &mut marks,
///     "dispatch",
///     [&buf],
/// );
/// assert_eq!(result, Err(ContractError::DeviceLost { generation: 3 }));
/// assert_eq!(calls.get(), 0);
/// ```
///
/// 検査の失敗はそのまま返り、表は変わらない。
///
/// ```
/// use fandhe_silicon_core::error::{CompletionStateEx, ContractError};
/// use fandhe_silicon_core::launch_failure_mark::{LaunchFailureMarks, admit_launch};
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
///
/// let a = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let b = BufferHandle::__backend_new(0, 2, 7, 64, BufferUsage::STORAGE);
/// let mut marks = LaunchFailureMarks::new();
/// marks.observe(CompletionStateEx::RuntimeError, [&a]);
/// let result = admit_launch(
///     None,
///     || Err(ContractError::InvalidArgument("bad".into())),
///     &mut marks,
///     "dispatch",
///     [&a, &b],
/// );
/// assert_eq!(result, Err(ContractError::InvalidArgument("bad".into())));
/// assert_eq!(marks.check_launch("dispatch", [&b]), Ok(()));
/// ```
pub fn admit_launch<'a, F>(
    lost: Option<u64>,
    check_arguments: F,
    marks: &mut LaunchFailureMarks,
    op: &'static str,
    bound: impl IntoIterator<Item = &'a BufferHandle>,
) -> Result<(), ContractError>
where
    F: FnOnce() -> Result<(), ContractError>,
{
    if let Some(generation) = lost {
        return Err(ContractError::DeviceLost { generation });
    }
    check_arguments()?;
    marks.check_launch(op, bound)
}

/// ロスト、引数と能力の検査、印の照らしの順で投入を通す。
///
/// 順は `admit_launch` と同じで、最後に `check_submission` の値を返す。
/// 引数と能力の検査は `check_arguments` の中で行う。ロストの後は、
/// `check_arguments` の値にも印にも依らず `DeviceLost` が返る。
/// 書き込みと解放は印で止めないので、この関数を通さず `on_upload`・`on_free` を直に呼ぶ。
///
/// # Errors
///
/// `DeviceLost`、`check_arguments` の `Err`、いずれかの起動の束縛に印があるときの
/// `PropagatedFailure { op }` を返す。
///
/// ```
/// use fandhe_silicon_core::error::{CompletionStateEx, ContractError};
/// use fandhe_silicon_core::launch_failure_mark::{LaunchFailureMarks, admit_submission};
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
///
/// let a = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let b = BufferHandle::__backend_new(0, 2, 7, 64, BufferUsage::STORAGE);
/// let c = BufferHandle::__backend_new(0, 3, 7, 64, BufferUsage::STORAGE);
/// let mut marks = LaunchFailureMarks::new();
/// marks.observe(CompletionStateEx::RuntimeError, [&b]);
/// let launches: [&[&BufferHandle]; 3] = [&[&a], &[&b], &[&c]];
/// let result = admit_submission(None, || Ok(()), &mut marks, "submit", &launches);
/// assert_eq!(result, Err(ContractError::PropagatedFailure { op: "submit" }));
/// ```
pub fn admit_submission<F>(
    lost: Option<u64>,
    check_arguments: F,
    marks: &mut LaunchFailureMarks,
    op: &'static str,
    launches: &[&[&BufferHandle]],
) -> Result<(), ContractError>
where
    F: FnOnce() -> Result<(), ContractError>,
{
    if let Some(generation) = lost {
        return Err(ContractError::DeviceLost { generation });
    }
    check_arguments()?;
    marks.check_submission(op, launches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::BufferUsage;

    fn buf(id: u64) -> BufferHandle {
        BufferHandle::__backend_new(0, id, 7, 64, BufferUsage::STORAGE)
    }

    #[test]
    fn propagated_roots_vanish_when_root_is_rewritten() {
        let (a, b) = (buf(1), buf(2));
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a]);
        assert!(marks.check_launch("op", [&a, &b]).is_err());
        assert!(
            marks
                .rows
                .get(&key_of(&b))
                .is_some_and(|m| !m.roots.is_empty())
        );
        marks.on_upload(&a, 0, 64, 64);
        assert!(marks.rows.is_empty());
    }

    #[test]
    fn free_removes_rows() {
        let (a, b) = (buf(1), buf(2));
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a, &b]);
        marks.on_free(&a);
        marks.on_free(&b);
        assert_eq!(marks.rows.len(), 0);
    }

    fn buf_on(device: u64, id: u64) -> BufferHandle {
        BufferHandle::__backend_new(0, id, device, 64, BufferUsage::STORAGE)
    }

    #[test]
    fn check_submission_propagates_to_all_launches() {
        let (a, b, c) = (buf(1), buf(2), buf(3));
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a]);
        let launches: [&[&BufferHandle]; 2] = [&[&a], &[&b, &c]];
        assert_eq!(
            marks.check_submission("submit", &launches),
            Err(ContractError::PropagatedFailure { op: "submit" })
        );
        for x in [&b, &c] {
            assert!(
                marks
                    .rows
                    .get(&key_of(x))
                    .is_some_and(|m| m.roots.contains(&key_of(&a)))
            );
        }
        let clean = buf(9);
        let none: [&[&BufferHandle]; 1] = [&[&clean]];
        assert_eq!(marks.check_submission("submit", &none), Ok(()));
    }

    #[test]
    fn partial_upload_keeps_marks() {
        let a = buf(1);
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a]);
        marks.on_upload(&a, 0, 32, 64);
        marks.on_upload(&a, 8, 56, 64);
        assert!(marks.check_launch("op", [&a]).is_err());
    }

    #[test]
    fn rewriting_one_of_multiple_roots_keeps_the_other() {
        let (a, b, c) = (buf(1), buf(2), buf(3));
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a, &b]);
        assert!(marks.check_launch("op", [&a, &b, &c]).is_err());
        marks.on_upload(&a, 0, 64, 64);
        assert!(marks.check_launch("op", [&c]).is_err());
        assert!(
            marks
                .rows
                .get(&key_of(&c))
                .is_some_and(|m| m.roots.len() == 1 && m.roots.contains(&key_of(&b)))
        );
        marks.on_upload(&b, 0, 64, 64);
        assert!(marks.rows.is_empty());
        assert_eq!(marks.check_launch("op", [&c]), Ok(()));
    }

    #[test]
    fn same_id_on_different_devices_is_independent() {
        let (a0, a1) = (buf_on(0, 1), buf_on(1, 1));
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a0]);
        assert_eq!(marks.check_launch("op", [&a1]), Ok(()));
        marks.observe(CompletionStateEx::RuntimeError, [&a1]);
        marks.on_free(&a0);
        assert!(marks.check_launch("op", [&a1]).is_err());
    }

    #[test]
    fn extreme_lengths_do_not_panic() {
        let a = buf(1);
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a]);
        marks.on_upload(&a, 1, usize::MAX, u64::MAX);
        marks.on_upload(&a, u64::MAX, 0, 0);
        assert!(marks.rows.contains_key(&key_of(&a)));
        // 全範囲になるかは usize の幅で変わるので、panic しないことだけを確かめる。
        marks.on_upload(&a, 0, usize::MAX, u64::MAX);
    }

    fn row_snapshot(marks: &LaunchFailureMarks) -> Vec<(Key, bool, Vec<Key>)> {
        marks
            .rows
            .iter()
            .map(|(k, m)| (*k, m.root, m.roots.iter().copied().collect()))
            .collect()
    }

    #[test]
    fn admit_lost_wins_without_running_check_or_touching_marks() {
        use std::cell::Cell;
        let (a, b) = (buf(1), buf(2));
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a]);
        let before = row_snapshot(&marks);
        let calls = Cell::new(0);
        let check = || {
            calls.set(calls.get() + 1);
            Err(ContractError::InvalidArgument("bad".into()))
        };
        assert_eq!(
            admit_launch(Some(5), check, &mut marks, "op", [&a, &b]),
            Err(ContractError::DeviceLost { generation: 5 })
        );
        let launches: [&[&BufferHandle]; 2] = [&[&a], &[&b]];
        assert_eq!(
            admit_submission(Some(6), check, &mut marks, "op", &launches),
            Err(ContractError::DeviceLost { generation: 6 })
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(row_snapshot(&marks), before);
    }

    #[test]
    fn admit_check_failure_is_returned_and_marks_unchanged() {
        let (a, b) = (buf(1), buf(2));
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a]);
        let before = row_snapshot(&marks);
        let err = || Err(ContractError::InvalidArgument("bad".into()));
        assert_eq!(
            admit_launch(None, err, &mut marks, "op", [&a, &b]),
            Err(ContractError::InvalidArgument("bad".into()))
        );
        let launches: [&[&BufferHandle]; 2] = [&[&a], &[&b]];
        assert_eq!(
            admit_submission(None, err, &mut marks, "op", &launches),
            Err(ContractError::InvalidArgument("bad".into()))
        );
        assert_eq!(row_snapshot(&marks), before);
    }

    #[test]
    fn admit_passes_when_unmarked() {
        let (a, b) = (buf(1), buf(2));
        let mut marks = LaunchFailureMarks::new();
        assert_eq!(
            admit_launch(None, || Ok(()), &mut marks, "op", [&a, &b]),
            Ok(())
        );
        let launches: [&[&BufferHandle]; 2] = [&[&a], &[&b]];
        assert_eq!(
            admit_submission(None, || Ok(()), &mut marks, "op", &launches),
            Ok(())
        );
        assert!(marks.rows.is_empty());
    }

    #[test]
    fn admit_propagates_when_marked() {
        let (a, b) = (buf(1), buf(2));
        let mut marks = LaunchFailureMarks::new();
        marks.observe(CompletionStateEx::RuntimeError, [&a]);
        assert_eq!(
            admit_launch(None, || Ok(()), &mut marks, "dispatch", [&a, &b]),
            Err(ContractError::PropagatedFailure { op: "dispatch" })
        );
        assert!(
            marks
                .rows
                .get(&key_of(&b))
                .is_some_and(|m| m.roots.contains(&key_of(&a)))
        );
        let (c, d) = (buf(3), buf(4));
        marks.observe(CompletionStateEx::RuntimeError, [&c]);
        let launches: [&[&BufferHandle]; 2] = [&[&c], &[&d]];
        assert_eq!(
            admit_submission(None, || Ok(()), &mut marks, "submit", &launches),
            Err(ContractError::PropagatedFailure { op: "submit" })
        );
        assert!(
            marks
                .rows
                .get(&key_of(&d))
                .is_some_and(|m| m.roots.contains(&key_of(&c)))
        );
    }
}
