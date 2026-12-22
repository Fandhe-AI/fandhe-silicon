//! 成果物キャッシュの照合の部品の置き場（TASK-483・ART-52 のポインタ）。
//!
//! 現状はエントリの型 [`CacheEntry`]・読み込み時の照合（[`RejectReason`]・[`LoadOutcome`]・[`verify_entry`]）・
//! エントリを複数持つ最小のメモリ上の入れ物 [`CacheStore`]・背後実装へ渡す直前のバイト列の SHA-256 を記録する台帳 [`Ledger`] を持つ。
//! 保存先は呼び出し側が trait [`CacheStorage`] で与え、区画は [`IsolationKey`] で表す（保存は [`store_entry`]、読み込みと照合は [`load_entry`]）。
//! `fandhe-silicon-exec` / `fandhe-silicon-contract` が成果物を保存・復元するときに、
//! キーとバイト列とそのバイト列の SHA-256 を組にして受け渡すための共通の型である。
//!
//! 読み込みのたびに、キーを比べ、次にバイト列から SHA-256 を計算し直して保持する値と比べる。
//! どちらかが合わなければ必ず拒否し、照合を飛ばして返す経路は持たない。
//!
//! SHA-256 は完全性の識別のためのもので、認証や改ざん耐性（秘密の比較・MAC）の用途は対象外。
//! 秘密を比べないので、ダイジェストの比較は定数時間でなくてよい。

use crate::error::ContractError;
use crate::execution::CacheKey;
use crate::hash::sha256_bytes;

/// 成果物キャッシュのエントリ（キー・成果物のバイト列・そのバイト列の SHA-256 の組）。
///
/// 保持する SHA-256 がバイト列と一致しないエントリも表せる（[`CacheEntry::from_parts`]）。
/// 一致の確認はこの型ではしない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    key: CacheKey,
    bytes: Vec<u8>,
    sha256: [u8; 32],
}

impl CacheEntry {
    /// バイト列の SHA-256 を計算してエントリを作る。計算量はバイト列の長さに比例する。
    #[must_use]
    pub fn new(key: CacheKey, bytes: Vec<u8>) -> Self {
        let sha256 = sha256_bytes(&bytes);
        Self { key, bytes, sha256 }
    }

    /// 保存済みの部品からそのまま組み立てる。SHA-256 の再計算も照合もしない。
    ///
    /// 渡した SHA-256 がバイト列と一致するかは確かめないので、照合済みのエントリとして扱ってはならない。
    #[must_use]
    pub fn from_parts(key: CacheKey, bytes: Vec<u8>, sha256: [u8; 32]) -> Self {
        Self { key, bytes, sha256 }
    }

    /// キー。
    #[must_use]
    pub fn key(&self) -> &CacheKey {
        &self.key
    }

    /// 成果物のバイト列。
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// 保持している SHA-256。バイト列から計算した値とは限らない（[`CacheEntry::from_parts`]）。
    #[must_use]
    pub fn sha256(&self) -> &[u8; 32] {
        &self.sha256
    }

    /// キー・バイト列・SHA-256 に分解する。
    #[must_use]
    pub fn into_parts(self) -> (CacheKey, Vec<u8>, [u8; 32]) {
        (self.key, self.bytes, self.sha256)
    }
}

/// 読み込みを拒否した理由。
///
/// 外の crate の `match` を壊さずに後から variant を足せるよう `#[non_exhaustive]` とする。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RejectReason {
    /// 求めたキーに合うエントリが無い。
    KeyMismatch,
    /// キーは合うが、バイト列から計算し直した SHA-256 が保持する値と違う。
    HashMismatch,
}

/// 読み込みの結果。
///
/// 外の crate の `match` を壊さずに後から variant を足せるよう `#[non_exhaustive]` とする。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadOutcome<'a> {
    /// 照合を通ったエントリ（借用。バイト列は複製しない）。
    Hit(&'a CacheEntry),
    /// 照合で拒否した。
    Rejected(RejectReason),
}

/// エントリを照合する。キー、次に SHA-256 の順に確かめる。
///
/// キーが違うときはハッシュを計算せず [`RejectReason::KeyMismatch`] を返す
/// （バイト列が壊れていてもキーの不一致が先に返る）。
/// キーが合えばバイト列から SHA-256 を計算し直して保持する値と比べ、違えば [`RejectReason::HashMismatch`]。
/// 計算量はバイト列の長さに比例する。
///
/// # Errors
///
/// 上記の拒否の理由を `Err` で返す。
#[must_use = "照合の結果を確かめずにエントリを使ってはならない"]
pub fn verify_entry(entry: &CacheEntry, requested: &CacheKey) -> Result<(), RejectReason> {
    if entry.key() != requested {
        return Err(RejectReason::KeyMismatch);
    }
    if sha256_bytes(entry.bytes()) != *entry.sha256() {
        return Err(RejectReason::HashMismatch);
    }
    Ok(())
}

/// 保存先の区画を表すキー（意味を解釈しないバイト列）。
///
/// [`CacheKey`] には含めず、[`CacheStorage`] の呼び出しに別の引数で渡す。`Debug` は長さだけを出す。
///
/// ```
/// use fandhe_silicon_core::artifact_cache::IsolationKey;
///
/// assert!(IsolationKey::new(b"").is_err());
/// let max = vec![7u8; IsolationKey::MAX_BYTES];
/// assert_eq!(IsolationKey::new(&max).unwrap().as_bytes(), max.as_slice());
/// assert!(IsolationKey::new(&vec![7u8; IsolationKey::MAX_BYTES + 1]).is_err());
/// ```
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct IsolationKey {
    bytes: Vec<u8>,
}

impl IsolationKey {
    /// 受け付けるバイト列の長さの上限。
    pub const MAX_BYTES: usize = 256;

    /// バイト列を写して区画のキーを作る。
    ///
    /// # Errors
    ///
    /// 空、または [`IsolationKey::MAX_BYTES`] を超える長さは [`ContractError::InvalidArgument`]。
    pub fn new(bytes: &[u8]) -> Result<Self, ContractError> {
        if bytes.is_empty() || bytes.len() > Self::MAX_BYTES {
            return Err(ContractError::InvalidArgument(format!(
                "isolation key must be 1 to {} bytes, got {}",
                Self::MAX_BYTES,
                bytes.len()
            )));
        }
        Ok(Self {
            bytes: bytes.to_vec(),
        })
    }

    /// 区画のキーのバイト列。
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::fmt::Debug for IsolationKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IsolationKey")
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// 呼び出し側が実装する、エントリの保存先。
///
/// 区画とキーに合うエントリを返すのは実装する側の責務である。
pub trait CacheStorage {
    /// 区画とキーに対応するバイト列と SHA-256 を返す。無ければ `None`。
    fn load(&self, scope: &IsolationKey, key: &CacheKey) -> Option<(Vec<u8>, [u8; 32])>;

    /// バイト列と SHA-256 を区画とキーに対応づけて保存する。
    ///
    /// 渡された SHA-256 はそのまま保存し、[`CacheStorage::load`] で返す。
    ///
    /// # Errors
    ///
    /// 保存できなかったときは実装が選んだ [`ContractError`] を返す。
    fn store(
        &self,
        scope: &IsolationKey,
        key: &CacheKey,
        bytes: &[u8],
        sha256: &[u8; 32],
    ) -> Result<(), ContractError>;
}

/// バイト列の SHA-256 を計算し、[`CacheStorage::store`] を 1 回呼ぶ。
///
/// ```
/// use std::cell::RefCell;
/// use std::collections::HashMap;
///
/// use fandhe_silicon_core::artifact_cache::{
///     CacheStorage, IsolationKey, RejectReason, load_entry, store_entry,
/// };
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::CacheKey;
///
/// #[derive(Default)]
/// struct Memory(RefCell<HashMap<(Vec<u8>, CacheKey), (Vec<u8>, [u8; 32])>>);
///
/// impl CacheStorage for Memory {
///     fn load(&self, scope: &IsolationKey, key: &CacheKey) -> Option<(Vec<u8>, [u8; 32])> {
///         self.0.borrow().get(&(scope.as_bytes().to_vec(), *key)).cloned()
///     }
///
///     fn store(
///         &self,
///         scope: &IsolationKey,
///         key: &CacheKey,
///         bytes: &[u8],
///         sha256: &[u8; 32],
///     ) -> Result<(), ContractError> {
///         self.0
///             .borrow_mut()
///             .insert((scope.as_bytes().to_vec(), *key), (bytes.to_vec(), *sha256));
///         Ok(())
///     }
/// }
///
/// let storage = Memory::default();
/// let scope = IsolationKey::new(b"area-1")?;
/// let key = CacheKey {
///     source_hash: 1,
///     compiler_id: "c",
///     compiler_version: 1,
///     target: "t",
///     options_hash: 0,
///     bounds_checked: true,
///     specialization_hash: 0,
///     driver_version: None,
/// };
/// assert_eq!(load_entry(&storage, &scope, &key), Err(RejectReason::KeyMismatch));
/// store_entry(&storage, &scope, &key, b"artifact")?;
/// let entry = load_entry(&storage, &scope, &key).unwrap();
/// assert_eq!(entry.bytes(), b"artifact");
/// # Ok::<(), ContractError>(())
/// ```
///
/// # Errors
///
/// [`CacheStorage::store`] の `Err` をそのまま返す。
pub fn store_entry(
    storage: &dyn CacheStorage,
    scope: &IsolationKey,
    key: &CacheKey,
    bytes: &[u8],
) -> Result<(), ContractError> {
    storage.store(scope, key, bytes, &sha256_bytes(bytes))
}

/// [`CacheStorage::load`] を 1 回呼び、返った内容を [`verify_entry`] で照合する。
///
/// 確かめるのはバイト列と返った SHA-256 の一致だけである。
/// 別のキー・別の区画の内容をその SHA-256 と一緒に返されると通る。
/// SHA-256 は完全性の識別で、改ざんへの耐性ではない。
///
/// # Errors
///
/// 保存先が `None` を返せば [`RejectReason::KeyMismatch`]、
/// SHA-256 が一致しなければ [`RejectReason::HashMismatch`]。
pub fn load_entry(
    storage: &dyn CacheStorage,
    scope: &IsolationKey,
    key: &CacheKey,
) -> Result<CacheEntry, RejectReason> {
    let (bytes, sha256) = storage.load(scope, key).ok_or(RejectReason::KeyMismatch)?;
    let entry = CacheEntry::from_parts(*key, bytes, sha256);
    verify_entry(&entry, key)?;
    Ok(entry)
}

/// エントリを複数持つ最小のメモリ上の入れ物。
///
/// `Vec` を線形に探す（探索の計算量はエントリ数に比例）。上限や追い出しは持たない。
/// 台帳は別の型 [`Ledger`] で、この入れ物は持たない。拒否の数え上げも持たない。
#[derive(Debug, Clone, Default)]
pub struct CacheStore {
    entries: Vec<CacheEntry>,
}

impl CacheStore {
    /// 空の入れ物を作る。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// エントリを入れる。照合はしない（読み込みのときに照合する）。
    ///
    /// 同じキーのエントリがあれば置き換えて前のものを返し、無ければ末尾に足して `None` を返す。
    pub fn insert(&mut self, entry: CacheEntry) -> Option<CacheEntry> {
        match self.entries.iter_mut().find(|e| e.key() == entry.key()) {
            Some(slot) => Some(std::mem::replace(slot, entry)),
            None => {
                self.entries.push(entry);
                None
            }
        }
    }

    /// キーに合うエントリを探し、[`verify_entry`] で照合して返す。
    ///
    /// 入れ物の中身は変えない（拒否したエントリも残す。作り直したものは呼び出し側が [`CacheStore::insert`] で置き換える）。
    #[must_use]
    pub fn load(&self, requested: &CacheKey) -> LoadOutcome<'_> {
        match self.entries.iter().find(|e| e.key() == requested) {
            None => LoadOutcome::Rejected(RejectReason::KeyMismatch),
            Some(entry) => match verify_entry(entry, requested) {
                Ok(()) => LoadOutcome::Hit(entry),
                Err(reason) => LoadOutcome::Rejected(reason),
            },
        }
    }
}

/// 背後実装へ渡す直前のバイト列の SHA-256 を記録する台帳。
///
/// 呼び出し側（`fandhe-silicon-exec` / `fandhe-silicon-contract` の受け渡し口）が、渡すバイト列を [`Ledger::record`] に通して使う。
/// 記録は渡されたバイト列から計算し直した値で、[`CacheEntry::sha256`] の保持値は写さない。
/// 保持値がバイト列と一致しないエントリを渡しても、実際に渡したバイト列の SHA-256 が残る。
/// 記録はハッシュだけでバイト列は持たない。上限・削除・保存先は持たない（記録するたびに増える）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ledger {
    records: Vec<[u8; 32]>,
}

impl Ledger {
    /// 空の台帳を作る。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// バイト列の SHA-256 を計算して末尾に記録し、その値を返す。
    ///
    /// 重複は除かない（同じバイト列を 2 回記録すれば 2 件残る）。計算量はバイト列の長さに比例。
    pub fn record(&mut self, bytes: &[u8]) -> [u8; 32] {
        let sha = sha256_bytes(bytes);
        self.records.push(sha);
        sha
    }

    /// 記録の件数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// 記録が 0 件か。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// 記録を古い順に返す。
    #[must_use]
    pub fn records(&self) -> &[[u8; 32]] {
        &self.records
    }

    /// 指定の SHA-256 が記録にあるか（線形探索）。
    #[must_use]
    pub fn contains(&self, sha256: &[u8; 32]) -> bool {
        self.records.contains(sha256)
    }
}

/// 列挙型の網羅の試験（TASK-483 のポインタ）。
///
/// 同じ crate の中では `#[non_exhaustive]` が効かないので `_` の腕を持たない `match` が書ける。
/// variant を足すとこのコンパイルが落ち、試験の更新が要る。
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_reason_has_two_variants() {
        for r in [RejectReason::KeyMismatch, RejectReason::HashMismatch] {
            match r {
                RejectReason::KeyMismatch | RejectReason::HashMismatch => {}
            }
        }
    }

    #[test]
    fn isolation_key_accepts_one_to_max_bytes() {
        assert!(matches!(
            IsolationKey::new(&[]),
            Err(ContractError::InvalidArgument(_))
        ));
        for len in [1, IsolationKey::MAX_BYTES] {
            let bytes = vec![0x7a; len];
            assert_eq!(IsolationKey::new(&bytes).unwrap().as_bytes(), bytes);
        }
        assert!(matches!(
            IsolationKey::new(&vec![0x7a; IsolationKey::MAX_BYTES + 1]),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn isolation_key_bytes_do_not_appear_in_messages() {
        let hidden = |s: &str| !s.contains("zq") && !s.contains("122, 113");
        let key = IsolationKey::new(b"zqzqzq").unwrap();
        assert!(hidden(&format!("{key:?}")));
        let over = b"zq".repeat(IsolationKey::MAX_BYTES);
        let err = IsolationKey::new(&over).unwrap_err();
        assert!(hidden(&err.to_string()));
        assert!(hidden(&format!("{err:?}")));
    }

    /// [`FixedStorage`] が記録する 1 回分の `store` の引数。
    type StoredCall = (IsolationKey, CacheKey, Vec<u8>, [u8; 32]);

    /// `load` は決めた内容を返し、`store` は受けた値を記録して決めた失敗を返す保存先。
    #[derive(Default)]
    struct FixedStorage {
        content: Option<(Vec<u8>, [u8; 32])>,
        store_error: Option<ContractError>,
        stored: std::cell::RefCell<Vec<StoredCall>>,
    }

    impl CacheStorage for FixedStorage {
        fn load(&self, _scope: &IsolationKey, _key: &CacheKey) -> Option<(Vec<u8>, [u8; 32])> {
            self.content.clone()
        }

        fn store(
            &self,
            scope: &IsolationKey,
            key: &CacheKey,
            bytes: &[u8],
            sha256: &[u8; 32],
        ) -> Result<(), ContractError> {
            self.stored
                .borrow_mut()
                .push((scope.clone(), *key, bytes.to_vec(), *sha256));
            match &self.store_error {
                Some(e) => Err(e.clone()),
                None => Ok(()),
            }
        }
    }

    fn storage_key() -> CacheKey {
        CacheKey {
            source_hash: 1,
            compiler_id: "c",
            compiler_version: 2,
            target: "t",
            options_hash: 3,
            bounds_checked: true,
            specialization_hash: 4,
            driver_version: None,
        }
    }

    #[test]
    fn load_entry_rejects_content_that_does_not_match_the_sha256() {
        let scope = IsolationKey::new(b"area").unwrap();
        for content in [
            (b"artifacT".to_vec(), sha256_bytes(b"artifact")),
            (b"artifact".to_vec(), [7u8; 32]),
        ] {
            let storage = FixedStorage {
                content: Some(content),
                ..FixedStorage::default()
            };
            assert_eq!(
                load_entry(&storage, &scope, &storage_key()),
                Err(RejectReason::HashMismatch)
            );
        }
    }

    #[test]
    fn store_entry_passes_values_once_and_returns_the_error_unchanged() {
        let scope = IsolationKey::new(b"area").unwrap();
        let error = ContractError::AllocationFailed {
            requested_bytes: 4321,
        };
        let storage = FixedStorage {
            store_error: Some(error.clone()),
            ..FixedStorage::default()
        };
        assert_eq!(
            store_entry(&storage, &scope, &storage_key(), b"artifact"),
            Err(error)
        );
        assert_eq!(
            *storage.stored.borrow(),
            [(
                scope,
                storage_key(),
                b"artifact".to_vec(),
                sha256_bytes(b"artifact")
            )]
        );
    }

    #[test]
    fn load_outcome_variants_are_covered() {
        let e = CacheEntry::new(
            CacheKey {
                source_hash: 0,
                compiler_id: "c",
                compiler_version: 0,
                target: "t",
                options_hash: 0,
                bounds_checked: false,
                specialization_hash: 0,
                driver_version: None,
            },
            vec![],
        );
        for o in [
            LoadOutcome::Hit(&e),
            LoadOutcome::Rejected(RejectReason::HashMismatch),
        ] {
            match o {
                LoadOutcome::Hit(_) | LoadOutcome::Rejected(_) => {}
            }
        }
    }
}
