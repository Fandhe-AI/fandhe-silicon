//! device の context の結び付けと属性の読み取り、値を返せない所で起きた失敗の記録（TASK-2974）。
//!
//! context の作成と手放しは `cudarc` の `CudaContext` が持つ。この module はその番地を使って driver の関数を
//! 直に呼び、状態の値を整数で受ける。

use std::ffi::{CStr, c_char, c_int};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cudarc::driver::{CudaContext, DriverError};

use super::library_call;
use super::status::DriverFailure;

/// 2 つの記録の両方から取り出した失敗。[`DeviceContext::put_back`] は、取り出した側へ戻す。
#[cfg(any(feature = "hot-reload", test))]
#[derive(Clone, Copy, Default)]
pub(super) struct Taken {
    /// device の記録にあった失敗。
    pub(super) own: Option<DriverFailure>,
    /// `cudarc` の context の記録にあった失敗。`Imported` では渡した側のこともある。
    pub(super) given: Option<DriverError>,
}

#[cfg(any(feature = "hot-reload", test))]
impl Taken {
    /// どちらにも無ければ `true`。
    pub(super) fn is_empty(self) -> bool {
        self.own.is_none() && self.given.is_none()
    }
}

/// device の記録。1 件だけを持ち、新しい失敗が置き換える。
#[derive(Default)]
struct OwnRecord(Mutex<Option<DriverFailure>>);

impl OwnRecord {
    fn lock(&self) -> MutexGuard<'_, Option<DriverFailure>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep<T, E: Into<DriverFailure>>(&self, result: Result<T, E>) {
        if let Err(failure) = result {
            *self.lock() = Some(failure.into());
        }
    }

    /// 残っている失敗を 1 件だけ返す。device の記録にあればそれだけを取り出し、`given` の記録には触らないので、
    /// そちらの失敗は次の呼び出しが返す。device の記録が空のときだけ `given` を呼ぶ。
    fn take_first(
        &self,
        given: impl FnOnce() -> Result<(), DriverError>,
    ) -> Result<(), DriverFailure> {
        let own = self.lock().take();
        match own {
            Some(failure) => Err(failure),
            None => given().map_err(DriverFailure::from),
        }
    }

    /// device の記録と、`given` が取り出す記録を、両方とも取り出して控える。
    #[cfg(any(feature = "hot-reload", test))]
    fn take_all(&self, given: impl FnOnce() -> Result<(), DriverError>) -> Taken {
        let own = self.lock().take();
        Taken {
            own,
            given: given().err(),
        }
    }
}

/// device 1 つの context。
pub(super) struct DeviceContext {
    cudarc: Arc<CudaContext>,
    own: OwnRecord,
}

impl DeviceContext {
    pub(super) fn new(cudarc: Arc<CudaContext>) -> Self {
        Self {
            cudarc,
            own: OwnRecord::default(),
        }
    }

    /// `cudarc` の型を作る呼び出しに渡す context。
    pub(super) fn cudarc(&self) -> &Arc<CudaContext> {
        &self.cudarc
    }

    /// 値を返せない所の失敗を device の記録に残す。`cudarc` の context の記録には入れない。
    pub(super) fn leave_failure<T, E: Into<DriverFailure>>(&self, result: Result<T, E>) {
        self.own.keep(result);
    }

    /// 2 つの記録を両方とも取り出して控える。呼ぶ側は戻すか、device を落とすときのように捨てる。
    #[cfg(feature = "hot-reload")]
    pub(super) fn take_all(&self) -> Taken {
        self.own.take_all(|| self.cudarc.check_err())
    }

    /// 2 つの記録を両方とも取り出して捨てる。失敗を返す先の無い、device を落とす道で使う。
    pub(super) fn discard_all(&self) {
        self.own.lock().take();
        // `Imported` では渡した側の失敗のこともあるが、返す先が無い。
        let _ = self.cudarc.check_err();
    }

    /// `cudarc` の context の記録だけを取り出す。`cudarc` の関数が見るのはこの記録だけなので、終わりの確かめの前に
    /// 空にする。device の記録は残し、後の呼び出しが返す。
    pub(super) fn take_given(&self) -> Result<(), DriverError> {
        self.cudarc.check_err()
    }

    /// [`Self::take_given`] で取り出した失敗を戻す。
    pub(super) fn put_back_given(&self, given: Result<(), DriverError>) {
        self.cudarc.record_err(given);
    }

    /// [`Self::take_all`] で取り出した失敗を、取り出した側の記録へ戻す。
    #[cfg(feature = "hot-reload")]
    pub(super) fn put_back(&self, taken: Taken) {
        if let Some(error) = taken.given {
            self.put_back_given(Err(error));
        }
        if let Some(failure) = taken.own {
            self.leave_failure::<(), _>(Err(failure));
        }
    }

    /// 残っている失敗を 1 件返す。device の記録、`cudarc` の context の記録の順で、返さなかった方は残る。
    pub(super) fn check_err(&self) -> Result<(), DriverFailure> {
        self.own.take_first(|| self.cudarc.check_err())
    }

    /// 残っている失敗があれば `call` を呼ばずに返し、無ければ `call` を呼ぶ。`cudarc` が context の記録を先に見る呼び出しの前に使う。
    pub(super) fn after_record<T, E: Into<DriverFailure>>(
        &self,
        call: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, DriverFailure> {
        self.check_err()?;
        call().map_err(Into::into)
    }

    /// 残っている失敗を返し、無ければ context を今のスレッドに結ぶ。
    pub(super) fn bind_current_thread(&self) -> Result<(), DriverFailure> {
        self.check_err()?;
        self.set_current()
    }

    /// 解放の道で context を今のスレッドに結ぶ。device の記録は取り出さず、後の呼び出しが返す。
    pub(super) fn bind_for_release(&self) -> Result<(), DriverFailure> {
        self.take_given()?;
        self.set_current()
    }

    /// 記録を取り出さずに context を今のスレッドに結ぶ。値を返せない所の破棄が使う。
    pub(super) fn bind_without_taking(&self) -> Result<(), DriverFailure> {
        self.set_current()
    }

    fn set_current(&self) -> Result<(), DriverFailure> {
        let wanted = self.cudarc.cu_ctx();
        let mut current = std::ptr::null_mut();
        // SAFETY: 出力のポインタはこの関数の局所の値を指し、呼び出しの間だけ生きる。driver は書くだけで
        // 保持しない。関数が見つからないときは、呼ばずに `None` が返る。
        let status = unsafe { library_call::cuCtxGetCurrent(&raw mut current) };
        DriverFailure::check("cuCtxGetCurrent", status)?;
        if current != wanted {
            // SAFETY: `wanted` は `self` が `Arc<CudaContext>` で生かす context の番地で、`cudarc` はその `Arc` が
            // 残る間は手放さない。`Imported` で渡された番地も同じ `Arc` が持つ。関数が見つからないときは、
            // 呼ばずに `None` が返る。
            let status = unsafe { library_call::cuCtxSetCurrent(wanted) };
            DriverFailure::check("cuCtxSetCurrent", status)?;
        }
        Ok(())
    }

    /// context の device の番号（`cudarc` が保持する値で、driver を呼ばない）。
    pub(super) fn ordinal(&self) -> usize {
        self.cudarc.ordinal()
    }

    /// device の属性 1 つ。
    pub(super) fn read_attribute(
        &self,
        attribute: cudarc::driver::sys::CUdevice_attribute,
    ) -> Result<i32, DriverFailure> {
        self.check_err()?;
        let mut value: c_int = 0;
        // SAFETY: 出力のポインタはこの関数の局所の値で、driver は保持しない。属性は束縛の定数で、device の番号は
        // `self` の context が持つ有効な値。
        // 関数が見つからないときは、呼ばずに `None` が返る。
        let status = unsafe {
            library_call::cuDeviceGetAttribute(&raw mut value, attribute, self.cudarc.cu_device())
        };
        DriverFailure::check("cuDeviceGetAttribute", status)?;
        Ok(value)
    }

    /// compute capability の (major, minor)。
    pub(super) fn device_compute_capability(&self) -> Result<(i32, i32), DriverFailure> {
        let read = |attribute| self.read_attribute(attribute);
        Ok((
            read(cudarc::driver::sys::CUdevice_attribute::CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MAJOR)?,
            read(cudarc::driver::sys::CUdevice_attribute::CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MINOR)?,
        ))
    }

    /// device の名前。
    pub(super) fn device_name(&self) -> Result<String, DriverFailure> {
        self.check_err()?;
        let mut name_bytes = [0_u8; 128];
        // 表せない長さは 0 にして、配列より長い値を渡さない（128 では起きない）。
        let length = c_int::try_from(name_bytes.len()).unwrap_or(0);
        // SAFETY: 出力のポインタは局所の配列の先頭で、`length` はその長さを超えない。driver はその中にだけ書き、保持しない。
        // device の番号は `self` の context が持つ有効な値。関数が見つからないときは、呼ばずに `None` が返る。
        let status = unsafe {
            library_call::cuDeviceGetName(
                name_bytes.as_mut_ptr().cast::<c_char>(),
                length,
                self.cudarc.cu_device(),
            )
        };
        DriverFailure::check("cuDeviceGetName", status)?;
        name_of(&name_bytes)
    }

    /// device のメモリの大きさ（バイト）。
    pub(super) fn device_total_mem(&self) -> Result<usize, DriverFailure> {
        self.check_err()?;
        let mut bytes = 0_usize;
        // SAFETY: 出力のポインタはこの関数の局所の値で、driver は保持しない。device の番号は `self` の context が持つ
        // 有効な値。関数が見つからないときは、呼ばずに `None` が返る。
        let status =
            unsafe { library_call::cuDeviceTotalMem_v2(&raw mut bytes, self.cudarc.cu_device()) };
        DriverFailure::check("cuDeviceTotalMem_v2", status)?;
        Ok(bytes)
    }

    /// device の UUID のバイト列。
    #[cfg(feature = "ext-interop")]
    pub(super) fn device_uuid(&self) -> Result<[c_char; 16], DriverFailure> {
        self.check_err()?;
        let mut uuid = cudarc::driver::sys::CUuuid { bytes: [0; 16] };
        // SAFETY: 出力のポインタはこの関数の局所の値で、driver は 16 バイトを書くだけで保持しない。device の番号は
        // `self` の context が持つ有効な値。関数が見つからないときは、呼ばずに `None` が返る。
        let status =
            unsafe { library_call::cuDeviceGetUuid(&raw mut uuid, self.cudarc.cu_device()) };
        DriverFailure::check("cuDeviceGetUuid", status)?;
        Ok(uuid.bytes)
    }
}

/// driver が書いた NUL 終端の名前。NUL が無ければ失敗にする。
fn name_of(buffer: &[u8]) -> Result<String, DriverFailure> {
    CStr::from_bytes_until_nul(buffer)
        .map(|name| String::from_utf8_lossy(name.to_bytes()).into_owned())
        .map_err(|_| DriverFailure::from(cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use cudarc::driver::sys::CUresult;

    use super::*;

    const FIRST: CUresult = CUresult::CUDA_ERROR_INVALID_VALUE;
    const SECOND: CUresult = CUresult::CUDA_ERROR_INVALID_HANDLE;

    /// 渡された側の記録の代わり。`cudarc` の記録と同じで、取り出すと空になる。
    fn given(slot: &Cell<Option<CUresult>>) -> impl FnOnce() -> Result<(), DriverError> {
        || match slot.take() {
            None => Ok(()),
            Some(code) => Err(DriverError(code)),
        }
    }

    // TASK-2974
    #[test]
    fn a_failure_in_a_drop_is_returned_by_the_next_call() {
        let own = OwnRecord::default();
        let slot = Cell::new(None);
        own.keep::<(), _>(Err(DriverFailure::from(FIRST)));
        assert!(own.take_first(given(&slot)) == Err(DriverFailure::from(FIRST)));
        assert!(own.take_first(given(&slot)) == Ok(()), "only once");
    }

    // TASK-2974
    #[test]
    fn two_failures_are_returned_one_by_one_the_own_first() {
        let own = OwnRecord::default();
        let slot = Cell::new(Some(SECOND));
        own.keep::<(), _>(Err(DriverFailure::from(FIRST)));
        assert!(own.take_first(given(&slot)) == Err(DriverFailure::from(FIRST)));
        assert!(slot.get().is_some(), "the given one stays");
        assert!(own.take_first(given(&slot)) == Err(DriverFailure::from(SECOND)));
        assert!(own.take_first(given(&slot)) == Ok(()));
    }

    // TASK-2974
    #[test]
    fn taking_all_holds_both_records() {
        let own = OwnRecord::default();
        let slot = Cell::new(Some(SECOND));
        own.keep::<(), _>(Err(DriverFailure::from(FIRST)));
        let taken = own.take_all(given(&slot));
        assert!(taken.own == Some(DriverFailure::from(FIRST)));
        assert!(taken.given == Some(DriverError(SECOND)));
        assert!(slot.get().is_none());
        assert!(own.take_all(given(&slot)).is_empty());
    }

    // TASK-2974
    #[test]
    fn a_newer_failure_replaces_the_recorded_one_and_success_keeps_it() {
        let own = OwnRecord::default();
        own.keep::<(), _>(Err(DriverFailure::from(FIRST)));
        own.keep::<(), _>(Err(DriverFailure::from(SECOND)));
        own.keep::<(), DriverFailure>(Ok(()));
        let slot = Cell::new(None);
        assert!(own.take_first(given(&slot)) == Err(DriverFailure::from(SECOND)));
    }

    // TASK-2974
    #[test]
    fn a_name_is_read_up_to_the_first_nul() {
        assert_eq!(name_of(b"gpu\0rest"), Ok("gpu".to_string()));
        assert!(name_of(b"full").is_err());
    }
}
