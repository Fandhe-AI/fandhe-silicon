//! 経路と列の組ごとにセルの状態を持つ一覧表と、その 1 行の JSON。
//!
//! 呼び手は [`MeansTable::new`] で表を作り、[`MeansTable::set`] で組ごとの状態を入れ、
//! [`MeansTable::render_json`] で 1 行の JSON を得る。この module は件数を数えず、ラベルを付けない。
//! [`Ledger`] は一覧表を追記だけで並べ、[`Ledger::applied_columns`] で経路ごとに当てた列を返す。
//! [`check_expectations`] は組ごとの種類と理由の期待と表を照らし、食い違いを返す。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1084（ポインタのみ）。

use crate::classify::Means;
use std::fmt;

/// 一覧表の経路（行）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TableRoute {
    /// 経路 `metal`。
    Metal,
    /// 経路 `vulkan`。
    Vulkan,
    /// 経路 `cuda`。
    Cuda,
    /// 経路 `interop`。
    Interop,
}

impl TableRoute {
    /// 全 4 値（表の行の順）。
    pub const ALL: [Self; 4] = [Self::Metal, Self::Vulkan, Self::Cuda, Self::Interop];

    /// JSON に出す名前。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Metal => "metal",
            Self::Vulkan => "vulkan",
            Self::Cuda => "cuda",
            Self::Interop => "interop",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Metal => 0,
            Self::Vulkan => 1,
            Self::Cuda => 2,
            Self::Interop => 3,
        }
    }
}

/// 一覧表の列（`d1`〜`d9` と `reach`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Column {
    /// 列 `d1`〜`d9`。
    Means(Means),
    /// 列 `reach`。
    Reach,
}

impl Column {
    /// 全 10 値（`Means::ALL` の順に 9 つ、最後に `Reach`）。
    pub const ALL: [Self; 10] = [
        Self::Means(Means::D1),
        Self::Means(Means::D2),
        Self::Means(Means::D3),
        Self::Means(Means::D4),
        Self::Means(Means::D5),
        Self::Means(Means::D6),
        Self::Means(Means::D7),
        Self::Means(Means::D8),
        Self::Means(Means::D9),
        Self::Reach,
    ];

    /// JSON に出す名前。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Means(Means::D1) => "d1",
            Self::Means(Means::D2) => "d2",
            Self::Means(Means::D3) => "d3",
            Self::Means(Means::D4) => "d4",
            Self::Means(Means::D5) => "d5",
            Self::Means(Means::D6) => "d6",
            Self::Means(Means::D7) => "d7",
            Self::Means(Means::D8) => "d8",
            Self::Means(Means::D9) => "d9",
            Self::Reach => "reach",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Means(Means::D1) => 0,
            Self::Means(Means::D2) => 1,
            Self::Means(Means::D3) => 2,
            Self::Means(Means::D4) => 3,
            Self::Means(Means::D5) => 4,
            Self::Means(Means::D6) => 5,
            Self::Means(Means::D7) => 6,
            Self::Means(Means::D8) => 7,
            Self::Means(Means::D9) => 8,
            Self::Reach => 9,
        }
    }
}

/// セルの状態の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StateKind {
    /// 当てた。
    Applied,
    /// 当てる手段が無い。
    NotApplicable,
    /// 流していない。
    NotRun,
    /// 当てていない。
    NotApplied,
}

impl StateKind {
    /// JSON に出す名前。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::NotApplicable => "not-applicable",
            Self::NotRun => "not-run",
            Self::NotApplied => "not-applied",
        }
    }
}

/// 経路と列の組 1 つのセルの状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellState {
    /// 当てた（変異体の件数つき）。
    Applied {
        /// 当てた変異体の件数（1 以上）。
        mutants: u64,
    },
    /// 当てる手段が無い。
    NotApplicable,
    /// 流していない（理由と変異体の件数つき）。
    NotRun {
        /// 理由の識別子（`[a-z0-9-]` の 1〜40 字）。
        reason: String,
        /// 流していない変異体の件数（1 以上）。
        mutants: u64,
    },
    /// 当てていない（手段はあるが、その測定では当てていない）。
    NotApplied,
}

impl CellState {
    /// 状態の種類を返す。
    pub fn kind(&self) -> StateKind {
        match self {
            Self::Applied { .. } => StateKind::Applied,
            Self::NotApplicable => StateKind::NotApplicable,
            Self::NotRun { .. } => StateKind::NotRun,
            Self::NotApplied => StateKind::NotApplied,
        }
    }
}

/// 一覧表の組み立ての失敗。入力の値は埋め込まない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TableError {
    /// 測定の ID が `[A-Za-z0-9_-]` の 1〜32 字でない。
    InvalidId,
    /// 理由が `[a-z0-9-]` の 1〜40 字でない。
    InvalidReason,
    /// 件数が 0。
    ZeroCount,
    /// 台帳に同じ ID の表が既にある。
    DuplicateMeasurement,
    /// 流していない以外の種類の期待に理由を付けた。
    ReasonNotAllowed,
    /// 同じ組の期待が 2 つ以上ある。
    DuplicateExpectation,
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::InvalidId => "measurement id is invalid",
            Self::InvalidReason => "reason is invalid",
            Self::ZeroCount => "mutant count is zero",
            Self::DuplicateMeasurement => "measurement id already exists in the ledger",
            Self::ReasonNotAllowed => "reason is only allowed for not-run",
            Self::DuplicateExpectation => "expectation for the same pair appears more than once",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for TableError {}

const ID_MAX: usize = 32;
const REASON_MAX: usize = 40;

fn valid_id(s: &str) -> bool {
    (1..=ID_MAX).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid_reason(s: &str) -> bool {
    (1..=REASON_MAX).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// 測定 1 回ぶんの一覧表（経路 4 × 列 10 のセルの状態）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeansTable {
    id: String,
    cells: [[CellState; 10]; 4],
}

impl MeansTable {
    /// 全セルが `NotApplied` の表を作る。ID は `[A-Za-z0-9_-]` の 1〜32 字。
    pub fn new(id: &str) -> Result<Self, TableError> {
        if !valid_id(id) {
            return Err(TableError::InvalidId);
        }
        Ok(Self {
            id: id.to_owned(),
            cells: std::array::from_fn(|_| std::array::from_fn(|_| CellState::NotApplied)),
        })
    }

    /// 測定の ID。
    pub fn id(&self) -> &str {
        &self.id
    }

    /// 組のセルの状態。
    pub fn get(&self, route: TableRoute, column: Column) -> &CellState {
        &self.cells[route.index()][column.index()]
    }

    /// 組のセルを置き換える。検査に落ちたときは表を変えない。
    ///
    /// 検査は、`NotRun` の理由の形、`Applied`・`NotRun` の件数の順。組ごとに拒む規則は持たない。
    pub fn set(
        &mut self,
        route: TableRoute,
        column: Column,
        state: CellState,
    ) -> Result<(), TableError> {
        match &state {
            CellState::Applied { mutants } => {
                if *mutants == 0 {
                    return Err(TableError::ZeroCount);
                }
            }
            CellState::NotRun { reason, mutants } => {
                if !valid_reason(reason) {
                    return Err(TableError::InvalidReason);
                }
                if *mutants == 0 {
                    return Err(TableError::ZeroCount);
                }
            }
            CellState::NotApplicable | CellState::NotApplied => {}
        }
        self.cells[route.index()][column.index()] = state;
        Ok(())
    }

    /// 1 行の JSON（末尾の改行なし）。セルは経路、列の順に 40 個。
    pub fn render_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\"id\":\"");
        out.push_str(&self.id);
        out.push_str("\",\"cells\":[");
        let mut first = true;
        for route in TableRoute::ALL {
            for column in Column::ALL {
                if !first {
                    out.push(',');
                }
                first = false;
                let state = self.get(route, column);
                let (mutants, reason) = match state {
                    CellState::Applied { mutants } => (mutants.to_string(), "null".to_owned()),
                    CellState::NotRun { reason, mutants } => {
                        (mutants.to_string(), format!("\"{reason}\""))
                    }
                    CellState::NotApplicable | CellState::NotApplied => {
                        ("null".to_owned(), "null".to_owned())
                    }
                };
                out.push_str(&format!(
                    "{{\"route\":\"{}\",\"column\":\"{}\",\"state\":\"{}\",\"mutants\":{},\"reason\":{}}}",
                    route.as_str(),
                    column.as_str(),
                    state.kind().as_str(),
                    mutants,
                    reason
                ));
            }
        }
        out.push_str("]}");
        out
    }
}

impl MeansTable {
    /// 経路の列のうち、状態の種類が `kind` のものを `Column::ALL` の順に返す。
    pub fn columns_in(&self, route: TableRoute, kind: StateKind) -> Vec<Column> {
        Column::ALL
            .into_iter()
            .filter(|c| self.get(route, *c).kind() == kind)
            .collect()
    }

    /// 経路の列のうち、`Applied` のものを `Column::ALL` の順に返す。
    pub fn applied_columns(&self, route: TableRoute) -> Vec<Column> {
        self.columns_in(route, StateKind::Applied)
    }
}

/// 測定ごとの一覧表を追記だけで並べる台帳。
///
/// 差し替え・削除・並べ替えの口は無い。同じ ID の表は 2 つ入らない。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ledger {
    tables: Vec<MeansTable>,
}

impl Ledger {
    /// 空の台帳を作る。
    pub fn new() -> Self {
        Self::default()
    }

    /// 表を末尾に足す。同じ ID の表が既にあるときは `DuplicateMeasurement` を返し、台帳を変えない。
    pub fn push(&mut self, table: MeansTable) -> Result<(), TableError> {
        if self.tables.iter().any(|t| t.id() == table.id()) {
            return Err(TableError::DuplicateMeasurement);
        }
        self.tables.push(table);
        Ok(())
    }

    /// 追記の順の表。
    pub fn tables(&self) -> &[MeansTable] {
        &self.tables
    }

    /// 表の数。
    pub fn len(&self) -> usize {
        self.tables.len()
    }

    /// 表が 1 つも無いか。
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    /// 経路で、どれかの表が `Applied` にしている列を `Column::ALL` の順に重複なしで返す。
    pub fn applied_columns(&self, route: TableRoute) -> Vec<Column> {
        Column::ALL
            .into_iter()
            .filter(|c| {
                self.tables
                    .iter()
                    .any(|t| t.get(route, *c).kind() == StateKind::Applied)
            })
            .collect()
    }

    /// 1 行の JSON（末尾の改行なし）。形は `{"measurements":[<表の JSON>,…]}`。
    pub fn render_json(&self) -> String {
        let parts: Vec<String> = self.tables.iter().map(MeansTable::render_json).collect();
        format!("{{\"measurements\":[{}]}}", parts.join(","))
    }
}

/// 組ごとの期待（状態の種類と、流していないときの理由）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expectation {
    route: TableRoute,
    column: Column,
    kind: StateKind,
    reason: Option<String>,
}

impl Expectation {
    /// 期待を作る。理由は `NotRun` のときだけ付けられ、`[a-z0-9-]` の 1〜40 字でなければならない。
    pub fn new(
        route: TableRoute,
        column: Column,
        kind: StateKind,
        reason: Option<&str>,
    ) -> Result<Self, TableError> {
        if let Some(r) = reason {
            if kind != StateKind::NotRun {
                return Err(TableError::ReasonNotAllowed);
            }
            if !valid_reason(r) {
                return Err(TableError::InvalidReason);
            }
        }
        Ok(Self {
            route,
            column,
            kind,
            reason: reason.map(str::to_owned),
        })
    }
}

/// 期待と表の食い違い 1 組。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mismatch {
    /// 経路。
    pub route: TableRoute,
    /// 列。
    pub column: Column,
    /// 期待した種類。
    pub expected: StateKind,
    /// 表の種類。
    pub actual: StateKind,
    /// 種類は同じ `NotRun` で、理由だけが違うとき真。
    pub reason_differs: bool,
}

/// 表を期待と照らし、食い違いを期待の入力の順に返す。
///
/// 期待に無い組は見ない。期待の理由が `None` なら理由は見ない。
/// 同じ組の期待が 2 つ以上あれば `DuplicateExpectation` を返す。
pub fn check_expectations(
    table: &MeansTable,
    expected: &[Expectation],
) -> Result<Vec<Mismatch>, TableError> {
    for (i, e) in expected.iter().enumerate() {
        if expected[..i]
            .iter()
            .any(|p| p.route == e.route && p.column == e.column)
        {
            return Err(TableError::DuplicateExpectation);
        }
    }
    let mut out = Vec::new();
    for e in expected {
        let state = table.get(e.route, e.column);
        let actual = state.kind();
        let reason_differs = match (state, &e.reason) {
            (CellState::NotRun { reason, .. }, Some(want)) if e.kind == StateKind::NotRun => {
                reason != want
            }
            _ => false,
        };
        if actual != e.kind || reason_differs {
            out.push(Mismatch {
                route: e.route,
                column: e.column,
                expected: e.kind,
                actual,
                reason_differs,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const ROUTES: [&str; 4] = ["metal", "vulkan", "cuda", "interop"];
    const COLUMNS: [&str; 10] = [
        "d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9", "reach",
    ];

    fn cell(route: &str, column: &str, state: &str, mutants: &str, reason: &str) -> String {
        format!(
            "{{\"route\":\"{route}\",\"column\":\"{column}\",\"state\":\"{state}\",\"mutants\":{mutants},\"reason\":{reason}}}"
        )
    }

    fn expected(overrides: &[(&str, &str, String)]) -> String {
        let mut cells = Vec::new();
        for r in ROUTES {
            for c in COLUMNS {
                let found = overrides.iter().find(|(or, oc, _)| *or == r && *oc == c);
                cells.push(match found {
                    Some((_, _, s)) => s.clone(),
                    None => cell(r, c, "not-applied", "null", "null"),
                });
            }
        }
        format!("{{\"id\":\"m-a\",\"cells\":[{}]}}", cells.join(","))
    }

    fn table() -> MeansTable {
        MeansTable::new("m-a").unwrap()
    }

    #[test]
    fn route_all_order_and_names() {
        let names: Vec<&str> = TableRoute::ALL.iter().map(|r| r.as_str()).collect();
        assert_eq!(names, ROUTES);
        let set: BTreeSet<_> = TableRoute::ALL.iter().collect();
        assert_eq!(set.len(), 4);
    }

    #[test]
    fn column_all_order_and_names() {
        let names: Vec<&str> = Column::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(names, COLUMNS);
        let set: BTreeSet<_> = Column::ALL.iter().collect();
        assert_eq!(set.len(), 10);
    }

    #[test]
    fn column_all_starts_with_means_all() {
        for (i, m) in Means::ALL.iter().enumerate() {
            assert_eq!(Column::ALL[i], Column::Means(*m));
        }
        assert_eq!(Column::ALL[9], Column::Reach);
    }

    #[test]
    fn state_kind_names() {
        assert_eq!(StateKind::Applied.as_str(), "applied");
        assert_eq!(StateKind::NotApplicable.as_str(), "not-applicable");
        assert_eq!(StateKind::NotRun.as_str(), "not-run");
        assert_eq!(StateKind::NotApplied.as_str(), "not-applied");
    }

    #[test]
    fn kind_of_each_state() {
        assert_eq!(CellState::Applied { mutants: 2 }.kind(), StateKind::Applied);
        assert_eq!(CellState::NotApplicable.kind(), StateKind::NotApplicable);
        let nr = CellState::NotRun {
            reason: "r-x".to_owned(),
            mutants: 3,
        };
        assert_eq!(nr.kind(), StateKind::NotRun);
        assert_eq!(CellState::NotApplied.kind(), StateKind::NotApplied);
    }

    #[test]
    fn new_id_boundaries() {
        assert_eq!(MeansTable::new("").unwrap_err(), TableError::InvalidId);
        assert!(MeansTable::new(&"a".repeat(32)).is_ok());
        assert_eq!(
            MeansTable::new(&"a".repeat(33)).unwrap_err(),
            TableError::InvalidId
        );
        for bad in ["a b", "a.b", "あ"] {
            assert_eq!(MeansTable::new(bad).unwrap_err(), TableError::InvalidId);
        }
        assert_eq!(MeansTable::new("A_z-9").unwrap().id(), "A_z-9");
    }

    #[test]
    fn initial_cells_are_not_applied() {
        let t = table();
        for r in TableRoute::ALL {
            for c in Column::ALL {
                assert_eq!(t.get(r, c), &CellState::NotApplied);
            }
        }
    }

    #[test]
    fn set_rejects_zero_count() {
        let mut t = table();
        let before = t.clone();
        let (r, c) = (TableRoute::Metal, Column::Reach);
        assert_eq!(
            t.set(r, c, CellState::Applied { mutants: 0 }),
            Err(TableError::ZeroCount)
        );
        let nr = CellState::NotRun {
            reason: "r-x".to_owned(),
            mutants: 0,
        };
        assert_eq!(t.set(r, c, nr), Err(TableError::ZeroCount));
        assert_eq!(t, before);
    }

    #[test]
    fn set_rejects_invalid_reason() {
        let mut t = table();
        let before = t.clone();
        for bad in ["", &"a".repeat(41), "R-x", "r x"] {
            let st = CellState::NotRun {
                reason: bad.to_owned(),
                mutants: 1,
            };
            assert_eq!(
                t.set(TableRoute::Cuda, Column::Means(Means::D6), st),
                Err(TableError::InvalidReason)
            );
        }
        assert_eq!(t, before);
        let ok = CellState::NotRun {
            reason: "a".repeat(40),
            mutants: 1,
        };
        assert!(
            t.set(TableRoute::Cuda, Column::Means(Means::D6), ok)
                .is_ok()
        );
    }

    #[test]
    fn set_checks_reason_before_count() {
        let mut t = table();
        let before = t.clone();
        let st = CellState::NotRun {
            reason: "R-x".to_owned(),
            mutants: 0,
        };
        assert_eq!(
            t.set(TableRoute::Metal, Column::Reach, st),
            Err(TableError::InvalidReason)
        );
        assert_eq!(t, before);
    }

    #[test]
    fn set_replaces_same_pair() {
        let mut t = table();
        let (r, c) = (TableRoute::Vulkan, Column::Means(Means::D2));
        t.set(r, c, CellState::Applied { mutants: 2 }).unwrap();
        t.set(r, c, CellState::NotApplicable).unwrap();
        assert_eq!(t.get(r, c), &CellState::NotApplicable);
        assert_eq!(
            t.get(TableRoute::Metal, Column::Means(Means::D2)),
            &CellState::NotApplied
        );
    }

    #[test]
    fn render_json_initial() {
        let json = table().render_json();
        assert_eq!(json, expected(&[]));
        assert!(json.starts_with(
            "{\"id\":\"m-a\",\"cells\":[{\"route\":\"metal\",\"column\":\"d1\",\"state\":\"not-applied\""
        ));
        assert!(json.ends_with(
            "{\"route\":\"interop\",\"column\":\"reach\",\"state\":\"not-applied\",\"mutants\":null,\"reason\":null}]}"
        ));
        assert!(!json.contains('\n'));
    }

    #[test]
    fn render_json_four_states() {
        let mut t = table();
        t.set(
            TableRoute::Metal,
            Column::Means(Means::D1),
            CellState::Applied { mutants: 2 },
        )
        .unwrap();
        t.set(
            TableRoute::Vulkan,
            Column::Means(Means::D2),
            CellState::NotApplicable,
        )
        .unwrap();
        t.set(
            TableRoute::Cuda,
            Column::Means(Means::D6),
            CellState::NotRun {
                reason: "r-x".to_owned(),
                mutants: 3,
            },
        )
        .unwrap();
        t.set(
            TableRoute::Interop,
            Column::Means(Means::D1),
            CellState::NotApplied,
        )
        .unwrap();
        let json = t.render_json();
        let want = expected(&[
            ("metal", "d1", cell("metal", "d1", "applied", "2", "null")),
            (
                "vulkan",
                "d2",
                cell("vulkan", "d2", "not-applicable", "null", "null"),
            ),
            ("cuda", "d6", cell("cuda", "d6", "not-run", "3", "\"r-x\"")),
        ]);
        assert_eq!(json, want);
        assert!(!json.contains('\n'));
    }

    #[test]
    fn error_display_is_fixed() {
        assert_eq!(
            TableError::InvalidId.to_string(),
            "measurement id is invalid"
        );
        assert_eq!(TableError::InvalidReason.to_string(), "reason is invalid");
        assert_eq!(TableError::ZeroCount.to_string(), "mutant count is zero");
    }

    fn d(n: usize) -> Column {
        Column::ALL[n]
    }

    fn applied(n: u64) -> CellState {
        CellState::Applied { mutants: n }
    }

    #[test]
    fn columns_in_splits_kinds_in_column_order() {
        let mut t = table();
        t.set(TableRoute::Metal, d(0), applied(2)).unwrap();
        t.set(TableRoute::Metal, d(5), applied(3)).unwrap();
        t.set(TableRoute::Metal, d(1), CellState::NotApplicable)
            .unwrap();
        t.set(
            TableRoute::Metal,
            Column::Reach,
            CellState::NotRun {
                reason: "r-x".to_owned(),
                mutants: 1,
            },
        )
        .unwrap();
        assert_eq!(t.applied_columns(TableRoute::Metal), vec![d(0), d(5)]);
        assert_eq!(
            t.applied_columns(TableRoute::Metal),
            t.columns_in(TableRoute::Metal, StateKind::Applied)
        );
        assert_eq!(
            t.columns_in(TableRoute::Metal, StateKind::NotApplicable),
            vec![d(1)]
        );
        assert_eq!(
            t.columns_in(TableRoute::Metal, StateKind::NotRun),
            vec![Column::Reach]
        );
        assert_eq!(
            t.columns_in(TableRoute::Metal, StateKind::NotApplied),
            vec![d(2), d(3), d(4), d(6), d(7), d(8)]
        );
    }

    #[test]
    fn columns_in_ignores_other_routes() {
        let mut t = table();
        t.set(TableRoute::Vulkan, d(0), applied(1)).unwrap();
        assert!(t.applied_columns(TableRoute::Metal).is_empty());
        assert_eq!(t.applied_columns(TableRoute::Vulkan), vec![d(0)]);
    }

    #[test]
    fn ledger_new_is_empty() {
        let l = Ledger::new();
        assert_eq!(l, Ledger::default());
        assert_eq!(l.len(), 0);
        assert!(l.is_empty());
        assert!(l.tables().is_empty());
    }

    #[test]
    fn ledger_push_keeps_order() {
        let mut l = Ledger::new();
        l.push(MeansTable::new("m-a").unwrap()).unwrap();
        l.push(MeansTable::new("m-b").unwrap()).unwrap();
        let ids: Vec<&str> = l.tables().iter().map(MeansTable::id).collect();
        assert_eq!(ids, vec!["m-a", "m-b"]);
        assert_eq!(l.len(), 2);
        assert!(!l.is_empty());
    }

    #[test]
    fn ledger_rejects_duplicate_id_and_keeps_state() {
        let mut l = Ledger::new();
        l.push(MeansTable::new("m-a").unwrap()).unwrap();
        let before = l.clone();
        let mut other = MeansTable::new("m-a").unwrap();
        other.set(TableRoute::Cuda, d(0), applied(1)).unwrap();
        assert_eq!(l.push(other), Err(TableError::DuplicateMeasurement));
        assert_eq!(l, before);
        assert_eq!(
            l.push(MeansTable::new("m-a").unwrap()),
            Err(TableError::DuplicateMeasurement)
        );
        assert_eq!(l, before);
    }

    #[test]
    fn ledger_applied_columns_is_union() {
        let mut a = MeansTable::new("m-a").unwrap();
        a.set(TableRoute::Cuda, d(0), applied(1)).unwrap();
        a.set(TableRoute::Cuda, d(1), CellState::NotApplicable)
            .unwrap();
        a.set(TableRoute::Cuda, d(5), applied(2)).unwrap();
        let mut b = MeansTable::new("m-b").unwrap();
        b.set(TableRoute::Cuda, d(5), applied(4)).unwrap();
        b.set(
            TableRoute::Cuda,
            d(1),
            CellState::NotRun {
                reason: "r-x".to_owned(),
                mutants: 1,
            },
        )
        .unwrap();
        b.set(TableRoute::Cuda, d(0), CellState::NotApplied)
            .unwrap();
        let mut l = Ledger::new();
        l.push(a).unwrap();
        l.push(b).unwrap();
        assert_eq!(l.applied_columns(TableRoute::Cuda), vec![d(0), d(5)]);
        assert!(l.applied_columns(TableRoute::Metal).is_empty());
    }

    #[test]
    fn ledger_render_json_empty() {
        assert_eq!(Ledger::new().render_json(), "{\"measurements\":[]}");
    }

    #[test]
    fn ledger_render_json_two_tables() {
        let a = MeansTable::new("m-a").unwrap();
        let mut b = MeansTable::new("m-b").unwrap();
        b.set(TableRoute::Vulkan, d(1), applied(3)).unwrap();
        let mut l = Ledger::new();
        l.push(a.clone()).unwrap();
        l.push(b.clone()).unwrap();
        let json = l.render_json();
        assert_eq!(
            json,
            format!(
                "{{\"measurements\":[{},{}]}}",
                a.render_json(),
                b.render_json()
            )
        );
        assert!(!json.contains('\n'));
        assert!(json.find("\"m-a\"") < json.find("\"m-b\""));
    }

    #[test]
    fn duplicate_measurement_display_is_fixed() {
        assert_eq!(
            TableError::DuplicateMeasurement.to_string(),
            "measurement id already exists in the ledger"
        );
    }

    fn exp(r: TableRoute, c: usize, k: StateKind, reason: Option<&str>) -> Expectation {
        Expectation::new(r, d(c), k, reason).unwrap()
    }

    fn not_run(reason: &str, n: u64) -> CellState {
        CellState::NotRun {
            reason: reason.to_owned(),
            mutants: n,
        }
    }

    #[test]
    fn check_matches_all_four_kinds() {
        let mut t = table();
        t.set(TableRoute::Metal, d(0), applied(2)).unwrap();
        t.set(TableRoute::Vulkan, d(1), CellState::NotApplicable)
            .unwrap();
        t.set(TableRoute::Cuda, d(5), not_run("r-x", 3)).unwrap();
        let e = [
            exp(TableRoute::Metal, 0, StateKind::Applied, None),
            exp(TableRoute::Vulkan, 1, StateKind::NotApplicable, None),
            exp(TableRoute::Cuda, 5, StateKind::NotRun, Some("r-x")),
            exp(TableRoute::Interop, 0, StateKind::NotApplied, None),
        ];
        assert_eq!(check_expectations(&t, &e), Ok(vec![]));
    }

    #[test]
    fn check_reports_kind_mismatch() {
        let mut t = table();
        t.set(TableRoute::Metal, d(0), applied(2)).unwrap();
        let e = [exp(TableRoute::Metal, 0, StateKind::NotRun, None)];
        let got = check_expectations(&t, &e).unwrap();
        assert_eq!(
            got,
            vec![Mismatch {
                route: TableRoute::Metal,
                column: d(0),
                expected: StateKind::NotRun,
                actual: StateKind::Applied,
                reason_differs: false,
            }]
        );
    }

    #[test]
    fn check_not_run_reason_cases() {
        let mut t = table();
        t.set(TableRoute::Cuda, d(0), not_run("r-x", 1)).unwrap();
        let same = [exp(TableRoute::Cuda, 0, StateKind::NotRun, Some("r-x"))];
        assert_eq!(check_expectations(&t, &same), Ok(vec![]));
        let none = [exp(TableRoute::Cuda, 0, StateKind::NotRun, None)];
        assert_eq!(check_expectations(&t, &none), Ok(vec![]));
        let diff = [exp(TableRoute::Cuda, 0, StateKind::NotRun, Some("r-y"))];
        let got = check_expectations(&t, &diff).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].expected, StateKind::NotRun);
        assert_eq!(got[0].actual, StateKind::NotRun);
        assert!(got[0].reason_differs);
    }

    #[test]
    fn expectation_new_rejects_bad_reason() {
        let (r, c) = (TableRoute::Metal, d(0));
        for k in [
            StateKind::Applied,
            StateKind::NotApplicable,
            StateKind::NotApplied,
        ] {
            assert_eq!(
                Expectation::new(r, c, k, Some("r-x")),
                Err(TableError::ReasonNotAllowed)
            );
        }
        for bad in ["", &"a".repeat(41), "R-x", "r x"] {
            assert_eq!(
                Expectation::new(r, c, StateKind::NotRun, Some(bad)),
                Err(TableError::InvalidReason)
            );
        }
        assert!(Expectation::new(r, c, StateKind::NotRun, Some(&"a".repeat(40))).is_ok());
    }

    #[test]
    fn check_rejects_duplicate_expectation() {
        let t = table();
        let e = [
            exp(TableRoute::Metal, 0, StateKind::NotApplied, None),
            exp(TableRoute::Metal, 0, StateKind::NotApplied, None),
        ];
        assert_eq!(
            check_expectations(&t, &e),
            Err(TableError::DuplicateExpectation)
        );
    }

    #[test]
    fn check_empty_unlisted_and_order() {
        let mut t = table();
        t.set(TableRoute::Cuda, d(1), applied(1)).unwrap();
        assert_eq!(check_expectations(&t, &[]), Ok(vec![]));
        let e = [
            exp(TableRoute::Interop, 1, StateKind::Applied, None),
            exp(TableRoute::Metal, 0, StateKind::Applied, None),
        ];
        let got = check_expectations(&t, &e).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].route, TableRoute::Interop);
        assert_eq!(got[1].route, TableRoute::Metal);
    }

    #[test]
    fn new_error_display_is_fixed() {
        assert_eq!(
            TableError::ReasonNotAllowed.to_string(),
            "reason is only allowed for not-run"
        );
        assert_eq!(
            TableError::DuplicateExpectation.to_string(),
            "expectation for the same pair appears more than once"
        );
    }
}
