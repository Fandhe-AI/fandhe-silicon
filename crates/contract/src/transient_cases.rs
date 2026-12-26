//! 一時資源の場所が使用中に渡らないことの検査（TASK-326 のポインタ）。
//!
//! 場所の一覧の試験と、背後実装の device の要る試験が、同じ [`check_handed`] を呼ぶ。
//! わざと誤った表を同じ筋書きに掛け、検査が落ちることも確かめる。

/// 渡った場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    region: u64,
    offset: u64,
    size: u64,
}

impl Place {
    pub(crate) fn new(region: u64, offset: u64, size: u64) -> Self {
        Self {
            region,
            offset,
            size,
        }
    }

    fn overlaps(self, other: Self) -> bool {
        self.region == other.region
            && self.offset < other.offset + other.size
            && other.offset < self.offset + self.size
    }
}

/// 空きでない場所の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    Live,
    Released,
    Zeroing,
}

/// 渡った場所が、渡る前に空きでなかった場所のどれとも重ならないことを照らす。重なれば、その場所の状態を返す。
pub(crate) fn check_handed(handed: Place, held_before: &[(Place, Held)]) -> Result<(), Held> {
    match held_before.iter().find(|(p, _)| p.overlaps(handed)) {
        Some((_, held)) => Err(*held),
        None => Ok(()),
    }
}

/// 筋書きに掛ける表。場所は渡した順の番号で指す。
pub(crate) trait Table {
    /// 1 つ渡す。
    fn allocate(&mut self, size: u64) -> Option<Place>;
    /// 生きている → 解放待ち → ゼロ化中 → 空き の順に 1 つ進める。
    fn advance(&mut self, index: usize);
    /// 空きでない場所の全部。
    fn held(&self) -> Vec<(Place, Held)>;
}

/// 最初の場所を 1 段ずつ進め、段ごとに 1 つ取って検査に掛ける。空きに戻った後は、同じ場所が渡ることも見る。
///
/// 表には `size` の 4 倍が入ること。
pub(crate) fn check_reuse_order(table: &mut dyn Table, size: u64) -> Result<(), Held> {
    let first = table.allocate(size).expect("empty table");
    for _ in 0..3 {
        let before = table.held();
        let handed = table.allocate(size).expect("room for four");
        check_handed(handed, &before)?;
        table.advance(0);
    }
    let before = table.held();
    let again = table.allocate(size).expect("the first place is free");
    check_handed(again, &before)?;
    assert_eq!(again, first, "the freed place is reused");
    Ok(())
}

/// `ignores` の状態の場所を空きと取り違える、わざと誤った表。`None` なら正しい。
struct Faulty {
    ignores: Option<Held>,
    places: Vec<(Place, Option<Held>)>,
}

impl Table for Faulty {
    fn allocate(&mut self, size: u64) -> Option<Place> {
        let blocked = |place: Place| {
            self.places
                .iter()
                .any(|(p, held)| held.is_some() && *held != self.ignores && p.overlaps(place))
        };
        let place = (0..4)
            .map(|n| Place::new(0, n * size, size))
            .find(|place| !blocked(*place))?;
        self.places.push((place, Some(Held::Live)));
        Some(place)
    }
    fn advance(&mut self, index: usize) {
        let held = &mut self.places[index].1;
        *held = match held {
            Some(Held::Live) => Some(Held::Released),
            Some(Held::Released) => Some(Held::Zeroing),
            Some(Held::Zeroing) | None => None,
        };
    }
    fn held(&self) -> Vec<(Place, Held)> {
        let places = self.places.iter();
        places.filter_map(|(p, h)| h.map(|h| (*p, h))).collect()
    }
}

#[test]
fn the_check_fails_for_every_faulty_table() {
    let run = |ignores| {
        let places = Vec::new();
        check_reuse_order(&mut Faulty { ignores, places }, 64)
    };
    assert_eq!(run(None), Ok(()));
    for held in [Held::Live, Held::Released, Held::Zeroing] {
        assert_eq!(run(Some(held)), Err(held));
    }
}

#[test]
fn touching_places_and_other_regions_do_not_overlap() {
    let held = [(Place::new(1, 64, 64), Held::Live)];
    for free in [
        Place::new(1, 0, 64),
        Place::new(1, 128, 64),
        Place::new(2, 64, 64),
    ] {
        assert_eq!(check_handed(free, &held), Ok(()));
    }
    for used in [
        Place::new(1, 63, 2),
        Place::new(1, 127, 1),
        Place::new(1, 0, 256),
    ] {
        assert_eq!(check_handed(used, &held), Err(Held::Live));
    }
}
