//! **A career that cannot work here** is left, not waited out. A mission
//! runner whose station has no agent for its ship is told so at every visit;
//! a player would do something else after the third time. This module counts
//! the refused errands of a career at the station the bot works from
//! ([`Tries`]) and turns them into a [`Block`] of that career at that place:
//! the next decision reads it as [`crate::career::Signals::blocked`], so the
//! career is worth nothing there and another is chosen.
//!
//! **No flapping**: a block lasts [`BLOCK_DAYS`] game days, twice as long
//! each time the same career is refused again at the same place
//! ([`LONGEST_DAYS`] at most), and it is kept with the mind's state file. The
//! block is about the place: from another station the career is open.
//!
//! **When the place is the trouble** the bot moves house ([`new_base`]): with
//! no career left open at its station, or with [`CLOSED_HERE`] of them closed
//! there. A trader whose second trade is refused at the same dock looks at
//! the map for another one; it does not work through every trade there is.
//! It goes to a station within a few gates that has refused it nothing, once
//! nothing holds it to the old one ([`holds`]): a stored hull, goods worth
//! something, an order on the market or a job in the workshops.
//!
//! The hours spent being refused are booked as they were, with nothing
//! earned ([`crate::earnings::Tracker`], at the session's end too), so what
//! the bot thinks the career pays falls to what it paid.

use crate::brain::ActKind;
use crate::career::Signals;
use crate::travel::Map;
use crate::verbs::ItemRow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Refused errands of one kind before the career is given up **[A]**.
/// Falsified by careers left at a station where they earn a moment later (too
/// few), or by a soak in which refused errands outnumber the ones that worked
/// (too many).
pub const REFUSALS: u32 = 4;
/// Game hours from the first refusal to the last before it counts **[A]**: a
/// site everyone else is in now is free again in a while. Falsified as
/// [`REFUSALS`] is.
pub const PATIENCE_H: f64 = 0.5;
/// Game days a first block lasts **[A]**: longer than the career cooldown
/// ([`crate::mind::COOLDOWN`]), or it would add nothing to it. Falsified by a
/// career whose errand has come within reach and that no bot tries again.
pub const BLOCK_DAYS: f64 = 3.0;
/// The longest a block lasts, game days **[A]**; falsified as [`BLOCK_DAYS`].
pub const LONGEST_DAYS: f64 = 24.0;
/// Careers closed at one station at a time before the bot moves **[A]**.
/// Falsified by bots that move away from stations where their next career
/// would have earned (too few), or that change trade over and over at one that
/// serves none of them (too many).
pub const CLOSED_HERE: usize = 2;
/// ISK of goods in the hangar a bot leaves behind when it moves **[A]**.
/// Falsified by bots that stay for scraps where nothing works (too low), or
/// that buy again at the new station what they left at the old (too high).
pub const LEFT_BEHIND_ISK: f64 = 1_000_000.0;
/// Characters of a refusal kept as the block's reason.
const WHY_CHARS: usize = 160;

/// The act a career's work is, for the careers that are one errand at a time:
/// the act that is refused when the place has nothing for them. The others
/// (a miner at its belts, a hunter) have no such act.
pub const ERRANDS: &[(&str, ActKind)] = &[
    ("site_runner", ActKind::Sites),
    ("mission_runner", ActKind::Mission),
    ("freighter_hauler", ActKind::Haul),
    ("ice_miner", ActKind::Ice),
    ("gas_huffer", ActKind::Huff),
    ("explorer", ActKind::Hack),
    ("wormhole_diver", ActKind::Dive),
    ("pi_farmer", ActKind::Pi),
    ("trader", ActKind::Trade),
    ("fw_plexer", ActKind::Plex),
];

/// A career closed at a station.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub career: String,
    /// The station the bot worked from.
    pub station: i64,
    /// When it ends, Unix seconds.
    pub until: u64,
    /// How many times it was closed here, this one included.
    pub times: u32,
    /// The last refusal.
    pub why: String,
}

/// The refusals in a row of one career at one station.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tries {
    at: Option<(String, i64)>,
    first: u64,
    refused: u32,
}

impl Tries {
    /// **An errand's end** (`refused`: with the reason, `None`: it worked)
    /// for `career` at `station`; true when the career is to be given up
    /// there. An act that is not the career's errand says nothing.
    pub fn note(
        &mut self,
        career: &str,
        station: i64,
        kind: ActKind,
        refused: bool,
        now: u64,
        day: u64,
    ) -> bool {
        if !ERRANDS.contains(&(career, kind)) {
            return false;
        }
        let here = Some((career.to_owned(), station));
        if !refused || self.at != here {
            *self = Tries {
                at: here,
                first: now,
                refused: 0,
            };
        }
        if !refused {
            return false;
        }
        self.refused += 1;
        let hours = crate::earnings::game_hours(now.saturating_sub(self.first), day);
        let up = self.refused >= REFUSALS && hours >= PATIENCE_H;
        if up {
            *self = Tries::default();
        }
        up
    }
}

/// How long the `times`-th block of one career at one place lasts, in
/// seconds of a game day of `day`.
pub fn lasts(times: u32, day: u64) -> u64 {
    let days = BLOCK_DAYS * 2f64.powi(times.saturating_sub(1).min(16) as i32);
    (days.min(LONGEST_DAYS) * day as f64) as u64
}

/// **Close `career` at `station`** in `blocks`; the block as it now stands.
pub fn close(
    blocks: &mut Vec<Block>,
    career: &str,
    station: i64,
    why: &str,
    now: u64,
    day: u64,
) -> Block {
    // One that ended long ago is forgotten, and with it the count.
    let memory = 2 * lasts(u32::MAX, day);
    blocks.retain(|b| now.saturating_sub(b.until) < memory);
    let before = blocks
        .iter()
        .position(|b| b.career == career && b.station == station)
        .map(|i| blocks.swap_remove(i));
    let times = before.map_or(0, |b| b.times).saturating_add(1);
    let block = Block {
        career: career.to_owned(),
        station,
        until: now + lasts(times, day),
        times,
        why: why.chars().take(WHY_CHARS).collect(),
    };
    blocks.push(block.clone());
    block
}

/// **The careers closed at `station` now**, into the signals a decision reads.
pub fn apply(blocks: &[Block], station: Option<i64>, now: u64, signals: &mut Signals) {
    signals.blocked.extend(
        blocks
            .iter()
            .filter(|b| Some(b.station) == station && now < b.until)
            .map(|b| b.career.clone()),
    );
}

/// **Where to live instead** (pure): `None` while the station `from` has a
/// career `open` and fewer than [`CLOSED_HERE`] closed, or when nothing
/// closed there. Else a station by the map every pilot has, within
/// [`crate::relocate::JUMPS`] gates at the travel `floor`, where nothing is
/// closed to this bot; one of the nearest [`crate::relocate::CHOICES`] by
/// `seed`, so that the bots of one bad station spread.
pub fn new_base(
    blocks: &[Block],
    map: &Map,
    from: i64,
    open: bool,
    floor: f64,
    seed: u64,
    now: u64,
) -> Option<i64> {
    let closed = |station| {
        blocks
            .iter()
            .filter(|b| b.station == station && now < b.until)
            .count()
    };
    let here = closed(from);
    if here == 0 || (open && here < CLOSED_HERE) {
        return None;
    }
    let start = map.system_of(from)?;
    let mut seen = BTreeSet::from([start]);
    let mut queue = VecDeque::from([(start, 0u32)]);
    // Breadth first: the nearest come first.
    let mut found = Vec::new();
    while let Some((system, gates)) = queue.pop_front() {
        let mut stations = map.stations_in(system);
        stations.sort_unstable();
        found.extend(
            stations
                .into_iter()
                .filter(|&s| s != from && closed(s) == 0),
        );
        if found.len() >= crate::relocate::CHOICES || gates == crate::relocate::JUMPS {
            break;
        }
        for next in map.neighbours(system) {
            if map.allowed(next, floor) && seen.insert(next) {
                queue.push_back((next, gates + 1));
            }
        }
    }
    found.truncate(crate::relocate::CHOICES);
    let pick = seed.checked_rem(found.len() as u64)?;
    found.get(usize::try_from(pick).ok()?).copied()
}

/// **Does the hangar hold a bot to its station?** (pure) A hull other than
/// the one it flies (`flown`), a corvette or a capsule does, and so do goods
/// worth more than [`LEFT_BEHIND_ISK`] at `prices`. Goods without a price
/// count as worth it.
pub fn holds(hangar: &[ItemRow], flown: Option<i64>, prices: &BTreeMap<i64, f64>) -> bool {
    let mut worth = 0.0;
    for r in hangar.iter().filter(|r| Some(r.item_id) != flown) {
        if r.category_id == crate::acquire::CATEGORY_SHIP {
            if r.group_id != eve_server::starter_ship::GROUP_CORVETTE
                && r.type_id != crate::brain::CAPSULE
            {
                return true;
            }
            continue;
        }
        let Some(price) = prices.get(&r.type_id) else {
            return true;
        };
        worth += price * r.quantity.max(1) as f64;
    }
    worth > LEFT_BEHIND_ISK
}

/// The line for the bot's decision log.
pub fn line(b: &Block, kind: ActKind, now: u64, day: u64) -> String {
    format!(
        "blocked {} at {} for {:.1} game days (time {}): {} refused: {}",
        b.career,
        b.station,
        b.until.saturating_sub(now) as f64 / day.max(1) as f64,
        b.times,
        kind.name(),
        b.why
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::career::CAREERS;
    use crate::mind::{Decision, MIN_TENURE, Mind};

    const DAY: u64 = 86_400;
    const HERE: i64 = 60_000_001;
    const RUNNER: &str = "mission_runner";

    /// Seconds between two refusals, so that [`REFUSALS`] of them span
    /// [`PATIENCE_H`].
    fn step() -> u64 {
        (PATIENCE_H * 3600.0) as u64
    }

    #[test]
    fn every_errand_names_a_career_of_the_table() {
        for (career, _) in ERRANDS {
            assert!(CAREERS.iter().any(|c| c.name == *career), "{career}");
        }
    }

    #[test]
    fn a_career_is_given_up_after_a_few_refusals_in_a_row_at_one_place() {
        let refused = |n: u32| vec![(HERE, ActKind::Mission, true); n as usize];
        let with = |mut v: Vec<(i64, ActKind, bool)>, i: usize, x| {
            v.insert(i, x);
            v
        };
        for (what, tries, want) in [
            ("too few", refused(REFUSALS - 1), false),
            ("enough", refused(REFUSALS), true),
            (
                "one that worked between",
                with(refused(REFUSALS), 1, (HERE, ActKind::Mission, false)),
                false,
            ),
            (
                "another kind of act",
                with(refused(REFUSALS - 1), 0, (HERE, ActKind::Lock, true)),
                false,
            ),
            (
                "another place",
                with(refused(REFUSALS - 1), 0, (HERE + 1, ActKind::Mission, true)),
                false,
            ),
        ] {
            let mut t = Tries::default();
            let mut up = false;
            for (i, (at, kind, refused)) in tries.into_iter().enumerate() {
                up |= t.note(RUNNER, at, kind, refused, i as u64 * step(), DAY);
            }
            assert_eq!(up, want, "{what}");
        }
        // The same number at one moment is a busy moment.
        let mut t = Tries::default();
        assert!(!(0..REFUSALS).any(|_| t.note(RUNNER, HERE, ActKind::Mission, true, 5, DAY)));
    }

    #[test]
    fn a_block_ends_and_the_next_one_at_the_same_place_is_longer() {
        let mut blocks = Vec::new();
        let first = close(&mut blocks, RUNNER, HERE, "no agent", 0, DAY);
        assert_eq!(first.until, lasts(1, DAY));
        let blocked = |blocks: &[Block], at, now| {
            let mut s = Signals::default();
            apply(blocks, Some(at), now, &mut s);
            s.blocked.contains(RUNNER)
        };
        assert!(blocked(&blocks, HERE, first.until - 1));
        assert!(!blocked(&blocks, HERE, first.until));
        assert!(!blocked(&blocks, HERE + 1, 1), "open elsewhere");
        let second = close(&mut blocks, RUNNER, HERE, "no agent", first.until, DAY);
        assert_eq!((blocks.len(), second.times), (1, 2));
        assert!(second.until - first.until > first.until);
        assert_eq!(lasts(u32::MAX, DAY), (LONGEST_DAYS * DAY as f64) as u64);
        // Long after, it starts over.
        let late = second.until + 2 * lasts(u32::MAX, DAY);
        assert_eq!(close(&mut blocks, RUNNER, HERE, "", late, DAY).times, 1);
    }

    #[test]
    fn a_station_where_nothing_works_is_left_for_the_nearest_that_refused_nothing() {
        // Systems 1 (HERE and a second station) - 2 - 3 (low security) - 4,
        // one station each, and gates both ways.
        const NEXT_DOOR: i64 = HERE + 1;
        let station = |system: i64| HERE + 10 * system;
        let mut map = Map::new().with_station(HERE, 1).with_station(NEXT_DOOR, 1);
        for system in 1..=4 {
            map = map.with_security(system, if system == 3 { 0.2 } else { 0.9 });
            if system > 1 {
                let (a, b) = (system - 1, system);
                map = map
                    .with_station(station(system), system)
                    .with_gate(a, 100 * a + b, b, 100 * b + a)
                    .with_gate(b, 100 * b + a, a, 100 * a + b);
            }
        }
        let close_all = |at: &[(&str, i64)]| {
            let mut blocks = Vec::new();
            for (career, station) in at {
                close(&mut blocks, career, *station, "nothing here", 0, DAY);
            }
            blocks
        };
        let any = crate::travel::ANY_SECURITY;
        let goes = |blocks: &[Block], open, floor, now| -> BTreeSet<i64> {
            (0..12)
                .filter_map(|seed| new_base(blocks, &map, HERE, open, floor, seed, now))
                .collect()
        };
        let set = |v: &[i64]| v.iter().copied().collect::<BTreeSet<i64>>();
        let one = close_all(&[(RUNNER, HERE)]);
        assert_eq!(goes(&one, true, any, 1), set(&[]), "another trade first");
        assert_eq!(goes(&[], false, any, 1), set(&[]), "nothing was refused");
        // The nearest first, and no more than CHOICES of them.
        let nearest = |v: &[i64]| set(&v[..v.len().min(crate::relocate::CHOICES)]);
        let near = nearest(&[NEXT_DOOR, station(2), station(3), station(4)]);
        assert_eq!(goes(&one, false, any, 1), near, "no trade is left");
        let names = ["mission_runner", "trader", "ice_miner", "gas_huffer"];
        let many: Vec<_> = names[..CLOSED_HERE].iter().map(|c| (*c, HERE)).collect();
        let blocks = close_all(&many);
        assert_eq!(
            goes(&blocks, true, any, 1),
            near,
            "the place is the trouble"
        );
        assert_eq!(goes(&blocks, true, any, lasts(1, DAY)), set(&[]), "over");
        // A floor keeps it out of the low system and of all behind it, and a
        // station that refused it is no better.
        assert_eq!(
            goes(&blocks, true, 0.45, 1),
            nearest(&[NEXT_DOOR, station(2)])
        );
        let mut worse = many.clone();
        worse.push((RUNNER, NEXT_DOOR));
        let worse = close_all(&worse);
        assert_eq!(goes(&worse, true, 0.45, 1), nearest(&[station(2)]));
    }

    #[test]
    fn a_stored_hull_or_goods_of_value_hold_a_bot_to_its_station() {
        const FLOWN: i64 = 100_000_001;
        const ORE: i64 = 990_000_001;
        const ODD: i64 = 990_000_002;
        let ship = crate::acquire::CATEGORY_SHIP;
        let row = |item_id, type_id, group_id, category_id, quantity| ItemRow {
            item_id,
            type_id,
            owner_id: 90_000_001,
            location_id: HERE,
            flag_id: 4,
            quantity,
            group_id,
            category_id,
            singleton: category_id == ship,
        };
        let hull = |item, group| row(item, 990_000_003, group, ship, -1);
        let corvette = eve_server::starter_ship::GROUP_CORVETTE;
        let prices = BTreeMap::from([(ORE, LEFT_BEHIND_ISK / 10.0)]);
        for (what, rows, want) in [
            ("nothing", vec![], false),
            ("the ship it flies", vec![hull(FLOWN, 25)], false),
            ("a stored hull", vec![hull(FLOWN + 1, 25)], true),
            ("a corvette", vec![hull(FLOWN + 1, corvette)], false),
            (
                "a capsule",
                vec![row(FLOWN + 1, crate::brain::CAPSULE, 29, ship, -1)],
                false,
            ),
            ("a little ore", vec![row(1, ORE, 1, 25, 9)], false),
            ("much ore", vec![row(1, ORE, 1, 25, 11)], true),
            ("no known price", vec![row(1, ODD, 1, 25, 1)], true),
        ] {
            assert_eq!(holds(&rows, Some(FLOWN), &prices), want, "{what}");
        }
    }

    /// The decision after a block takes another career at once, whatever the
    /// tenure, and does not come back while the block stands.
    #[test]
    fn a_blocked_career_is_left_at_once_and_not_taken_up_again() {
        let open = Signals::default();
        let mut m = Mind::seeded("Invented Runner", 3, CAREERS, &open, 0);
        m.career = RUNNER.to_owned();
        let until = close(&mut m.blocks, RUNNER, HERE, "no agent", 1, DAY).until;
        let mut now = 1;
        let mut switched = 0;
        while now < until {
            let mut s = open.clone();
            apply(&m.blocks, Some(HERE), now, &mut s);
            let d = m.decide_in(CAREERS, &s, now, DAY).decision;
            switched += u32::from(matches!(d, Decision::Switch { .. }));
            assert_ne!(m.career, RUNNER, "at {now}");
            now += MIN_TENURE / 4;
        }
        assert_eq!(switched, 1, "one move, and then it stays");
    }
}
