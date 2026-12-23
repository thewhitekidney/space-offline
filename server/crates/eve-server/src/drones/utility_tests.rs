//! Maintenance bots, salvage drones, abandon and reconnect, through the
//! `entity` calls. Invented ids (990_582_xxx) and numbers.

use super::tests::{ALICE, ALICE_SHIP, BIG_BAY, STACK, SYSTEM, request, rows, undock, world_in};
use super::*;

pub(super) const BOB: i64 = 90_000_002;
pub(super) const BOB_SHIP: i64 = 100_000_002;

const ARMOR_BOT: i64 = 990_582_001;
const SHIELD_BOT: i64 = 990_582_002;
const HULL_BOT: i64 = 990_582_003;
const SALVAGER: i64 = 990_582_004;
const GUN_DRONE: i64 = super::tests::DRONE;
const SCRAP: i64 = 990_582_010;
/// A wreck type the store can create.
const WRECK: i64 = crate::item::WRECK_TYPES[0].type_id;
/// A player who is nobody's friend.
const STRANGER: i64 = 90_000_555;

pub(super) const CYCLE_MS: i64 = 5_000;
pub(super) const PERIOD: BlueTime = CYCLE_MS * BLUE_PER_MS;
pub(super) const OPTIMAL: f64 = 5_000.0;
const AMOUNT: f64 = 30.0;
/// A salvage drone this good never misses: the roll is clamped high.
const SURE: f64 = 1_000.0;
const HURT: f64 = 100.0;

pub(super) fn drone_row(id: i64, group: i64, effect: i64, attrs: &str, name: &str) -> String {
    format!(
        "type\t{id}\t{group}\t18\t1\t1\t4.0\t0.0\t2000.0\t10.0\t{effect}\t{effect}\t\
9=100.0;37=1000.0;54={OPTIMAL};70=50.0;73={CYCLE_MS}.0;263=40.0;265=60.0;416=500.0;479=100000.0;482=1.0;552=20.0;1272=5.0;{attrs}\t{name}\n"
    )
}

fn content() -> crate::content::Content {
    content_of("")
}

/// The test world's rows and `extra` ones. Bob's hull has a capacitor that
/// does not refill within a test.
pub(super) fn content_of(extra: &str) -> crate::content::Content {
    let drones = [
        drone_row(
            ARMOR_BOT,
            640,
            EFFECT_REPAIR_ARMOR,
            &format!("84={AMOUNT}"),
            "Fixture Armor Bot",
        ),
        drone_row(
            SHIELD_BOT,
            640,
            EFFECT_REPAIR_SHIELD,
            &format!("68={AMOUNT}"),
            "Fixture Shield Bot",
        ),
        drone_row(
            HULL_BOT,
            640,
            EFFECT_REPAIR_HULL,
            &format!("83={AMOUNT}"),
            "Fixture Hull Bot",
        ),
        drone_row(
            SALVAGER,
            1159,
            EFFECT_SALVAGE,
            &format!("902={SURE}"),
            "Fixture Salvage Drone",
        ),
    ]
    .concat();
    let text = format!(
        "{}{}{drones}{extra}type\t{SCRAP}\t754\t17\t1\t1\t0.01\t0.0\t0.0\t1.0\t0\t\t\tFixture Scrap\n",
        typedata::FIXTURE,
        rows().replace(
            "9=300.0\tFixture No Bay Hull",
            "9=300.0;55=1000000000000.0;482=1000.0\tFixture No Bay Hull"
        ),
    );
    let table = typedata::Table::parse(&text).expect("the test rows parse");
    let mut c = crate::content::Content::fixture();
    c.insert("typedata", typedata::Installed::build(table));
    c.insert(
        "salvage",
        crate::salvage::Table::parse(
            &[format!("{WRECK}\t1\t0")],
            &[format!("1\t0\t{SCRAP}\t2\t1\t1\t1.0")],
        )
        .expect("the salvage rows parse"),
    );
    c
}

/// Alice and Bob in space side by side, Alice with `drones` (type, count)
/// launched; their ids in that order.
fn world(drones: &[(i64, i64)]) -> (Registry, Vec<i64>) {
    world_of(content(), drones)
}

pub(super) fn world_of(
    content: crate::content::Content,
    drones: &[(i64, i64)],
) -> (Registry, Vec<i64>) {
    let mut reg = world_in(content, BIG_BAY, 0, &[(SKILL_DRONES, 5)], GUN_DRONE);
    let mut ids = Vec::new();
    let mut stacks = Vec::new();
    for &(type_id, n) in drones {
        let changes = reg
            .apply_items(&[Edit::Create {
                type_id,
                quantity: n,
                to: Slot::new(ALICE, ALICE_SHIP, FLAG_DRONE_BAY),
            }])
            .expect("drones into the bay");
        let stack = changes
            .iter()
            .find_map(|c| match c {
                crate::item::Change::Created { item_id, .. } => Some(*item_id),
                _ => None,
            })
            .expect("a stack");
        stacks.push((stack, n));
    }
    undock(&mut reg, ALICE);
    undock(&mut reg, BOB);
    place(&mut reg, ALICE, [0.0; 3]);
    place(&mut reg, BOB, [1_000.0, 0.0, 0.0]);
    for (stack, n) in stacks {
        let PyValue::Dict(pairs) = launch(&mut reg, Some(ALICE), &[(stack, n)]) else {
            panic!("a dict")
        };
        for (entries, _) in pairs {
            let PyValue::List(entries) = entries else {
                panic!("a list")
            };
            for e in entries {
                let PyValue::Int(id) = e else {
                    panic!("launch refused: {e:?}")
                };
                ids.push(id);
            }
        }
    }
    let _ = reg.take_pending();
    (reg, ids)
}

pub(super) fn place(reg: &mut Registry, who: i64, at: [f64; 3]) {
    let p = reg.roster_mut().get_mut(who).expect("in space");
    p.motion = Motion::arrived(at, [0.0; 3]);
    p.since = crate::space_state::now_seconds();
}

pub(super) fn entity(reg: &mut Registry, method: &str, args: &[PyValue]) -> PyValue {
    dispatch(reg, &request("entity", method, args, Some(ALICE))).expect("answered")
}

pub(super) fn list(ids: &[i64]) -> PyValue {
    PyValue::List(ids.iter().map(|i| PyValue::Int(*i)).collect())
}

pub(super) fn command(reg: &mut Registry, method: &str, ids: &[i64], target: Option<i64>) -> usize {
    let args = [list(ids), target.map_or(PyValue::None, PyValue::Int)];
    let PyValue::Dict(refused) = entity(reg, method, &args) else {
        panic!("a dict")
    };
    refused.len()
}

pub(super) fn drone(reg: &Registry, id: i64) -> Drone {
    *reg.modules().drones().get(id).expect("a live drone")
}

fn far() -> std::time::Instant {
    std::time::Instant::now() + Duration::from_secs(600)
}

/// Hurt `ship`'s three layers by [`HURT`] each.
fn hurt(reg: &mut Registry, ship: i64, now: BlueTime) {
    let mut hull = *typedata::hull_in(reg.content(), BIG_BAY).expect("a hull");
    (hull.shield_capacity, hull.armor_hp, hull.hp) = (500.0, 500.0, 500.0);
    let profile = crate::damage::Profile::with_resonances(&hull, None);
    let record = crate::damage::ShipDamage::with_damage(profile, now, HURT, HURT);
    reg.combat_mut().seed_ship(ship, record);
}

fn damage(reg: &Registry, ship: i64, now: BlueTime) -> (f64, f64) {
    let r = reg.combat().ship(ship).expect("a record").rings(now);
    (r.armor_damage, r.damage)
}

/// Every drone item and unit Alice owns.
fn units(reg: &Registry) -> i64 {
    reg.store()
        .items()
        .iter()
        .filter(|i| i.owner_id == ALICE && i.category_id == CATEGORY_DRONE)
        .map(|i| i.quantity)
        .sum()
}

fn scrap(reg: &Registry) -> i64 {
    reg.store()
        .contents_of(ALICE_SHIP)
        .filter(|i| i.type_id == SCRAP)
        .map(|i| i.quantity)
        .sum()
}

/// What one small wreck of the fixture table yields: one unit a draw.
fn one_wreck() -> std::ops::RangeInclusive<i64> {
    let (lo, hi) = crate::salvage::DRAWS[0];
    lo as i64..=hi as i64
}

fn wreck(reg: &mut Registry, owner: i64, position: [f64; 3]) -> i64 {
    let changes = reg
        .apply_items(&[Edit::Create {
            type_id: WRECK,
            quantity: 1,
            to: Slot::new(owner, SYSTEM, FLAG_IN_SPACE),
        }])
        .expect("the wreck item");
    let wreck_id = changes
        .iter()
        .find_map(|c| match c {
            crate::item::Change::Created { item_id, .. } => Some(*item_id),
            _ => None,
        })
        .expect("created");
    crate::combat::insert_wreck(
        reg,
        crate::combat::Wreck {
            wreck_id,
            type_id: WRECK,
            solar_system_id: SYSTEM,
            position,
            ship_id: 0,
            owner_id: owner,
            corp_id: owner,
            fleet_id: None,
            abandoned: false,
            expires_at: BlueTime::MAX,
        },
    );
    wreck_id
}

/// Run `cycles` whole cycles after one tick that starts them.
fn cycles(reg: &mut Registry, from: BlueTime, cycles: i64) -> BlueTime {
    let mut t = from;
    tick(reg, t);
    for _ in 0..cycles {
        t += PERIOD;
        tick(reg, t);
    }
    t
}

#[test]
fn each_effect_gives_a_role_its_cycle_and_its_amount() {
    let c = content();
    for (id, role, power) in [
        (ARMOR_BOT, Role::Repair(Layer::Armour), AMOUNT),
        (SHIELD_BOT, Role::Repair(Layer::Shield), AMOUNT),
        (HULL_BOT, Role::Repair(Layer::Hull), AMOUNT),
        (SALVAGER, Role::Salvage, SURE),
    ] {
        let k = find_in(&c, id).expect("a drone this server flies");
        assert_eq!((k.role, k.power), (role, power), "{id}");
        assert_eq!(k.weapon_period_ms, CYCLE_MS, "{id}");
        assert_eq!(k.optimal, OPTIMAL, "{id}");
        assert_eq!(k.cruise_fraction, CRUISE_FRACTION_DEFAULT, "{id}");
    }
}

#[test]
fn a_repair_drone_heals_a_friend_at_the_end_of_each_cycle_and_starts_no_timer() {
    let (mut reg, ids) = world(&[(ARMOR_BOT, 1)]);
    let now = crate::pyutil::filetime_now();
    hurt(&mut reg, BOB_SHIP, now);
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(BOB_SHIP)), 0);
    assert_eq!(drone(&reg, ids[0]).order, Order::Repair(BOB_SHIP));
    tick(&mut reg, now);
    let _ = reg.take_due(far());
    tick(&mut reg, now + PERIOD);
    assert_eq!(damage(&reg, BOB_SHIP, now), (HURT - AMOUNT, HURT));
    assert!(!crate::crimewatch::has_weapons_timer(&reg, ALICE, now));
    // Both pilots get the combat line of a remote repair.
    let lines: Vec<(Option<Vec<i64>>, PyValue)> = reg
        .take_due(far())
        .into_iter()
        .filter_map(|p| {
            let (name, args) = p.to_push();
            (name == "OnCombatMessage").then(|| (p.audience(), args[0].clone()))
        })
        .collect();
    for (to, name) in [
        (BOB, "OnRemoteArmorRepairTarget"),
        (ALICE, "OnRemoteArmorRepairSource"),
    ] {
        assert!(
            lines.contains(&(Some(vec![to]), crate::pyutil::bstr(name))),
            "{name}: {lines:?}"
        );
    }
    // Never past whole, and a whole target keeps the drone at it.
    let t = cycles(&mut reg, now + PERIOD, 6);
    assert_eq!(damage(&reg, BOB_SHIP, t).0, 0.0);
    assert_eq!(drone(&reg, ids[0]).order, Order::Repair(BOB_SHIP));
    assert_eq!(units(&reg), 21);
}

#[test]
fn a_hull_bot_heals_its_own_ship_and_nothing_past_its_range() {
    let (mut reg, ids) = world(&[(HULL_BOT, 1)]);
    let now = crate::pyutil::filetime_now();
    hurt(&mut reg, ALICE_SHIP, now);
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(ALICE_SHIP)), 0);
    cycles(&mut reg, now, 1);
    assert_eq!(damage(&reg, ALICE_SHIP, now), (HURT, HURT - AMOUNT));

    hurt(&mut reg, BOB_SHIP, now);
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(BOB_SHIP)), 0);
    tick(&mut reg, now + 2 * PERIOD);
    place(&mut reg, BOB, [2.0 * OPTIMAL, 0.0, 0.0]);
    tick(&mut reg, now + 4 * PERIOD);
    assert_eq!(damage(&reg, BOB_SHIP, now).1, HURT);
    assert_eq!(drone(&reg, ids[0]).firing, None);
}

#[test]
fn a_recalled_or_abandoned_repair_drone_heals_no_more() {
    for method in ["CmdReturnHome", "CmdReturnBay", "CmdAbandonDrone"] {
        let (mut reg, ids) = world(&[(ARMOR_BOT, 1)]);
        let now = crate::pyutil::filetime_now();
        hurt(&mut reg, BOB_SHIP, now);
        assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(BOB_SHIP)), 0);
        tick(&mut reg, now);
        let answer = entity(&mut reg, method, &[list(&ids)]);
        assert_eq!(answer, PyValue::Dict(vec![]), "{method}");
        cycles(&mut reg, now + PERIOD, 2);
        assert_eq!(damage(&reg, BOB_SHIP, now).0, HURT, "{method}");
    }
}

#[test]
fn repairing_a_flagged_pilot_passes_the_timer_on() {
    let (mut reg, ids) = world(&[(SHIELD_BOT, 1), (ARMOR_BOT, 1)]);
    let now = crate::pyutil::filetime_now();
    hurt(&mut reg, BOB_SHIP, now);
    reg.combat_mut()
        .crimewatch_mut()
        .start(BOB, crate::crimewatch::Timer::Weapons, now, false);
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(BOB_SHIP)), 0);
    tick(&mut reg, now);
    assert!(!crate::crimewatch::has_weapons_timer(&reg, ALICE, now));
    tick(&mut reg, now + PERIOD);
    assert!(crate::crimewatch::has_weapons_timer(
        &reg,
        ALICE,
        now + PERIOD
    ));
}

#[test]
fn a_mixed_engage_judges_each_drone_by_what_it_does() {
    let (mut reg, ids) = world(&[(GUN_DRONE, 1), (ARMOR_BOT, 1), (SALVAGER, 1)]);
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(ALICE_SHIP)), 2);
    assert_eq!(drone(&reg, ids[0]).order, Order::Idle);
    assert_eq!(drone(&reg, ids[1]).order, Order::Repair(ALICE_SHIP));
    assert_eq!(drone(&reg, ids[2]).order, Order::Idle);
    // A repair drone cannot repair itself, nor a ball that is no ship.
    assert_eq!(command(&mut reg, "CmdEngage", &ids[1..2], Some(ids[1])), 1);
    assert_eq!(command(&mut reg, "CmdEngage", &ids[1..2], Some(777)), 1);
}

#[test]
fn a_salvage_drone_empties_the_named_wreck_into_the_hold_and_stops() {
    let (mut reg, ids) = world(&[(SALVAGER, 1)]);
    let w = wreck(&mut reg, ALICE, [500.0, 0.0, 0.0]);
    assert_eq!(command(&mut reg, "CmdSalvage", &ids, Some(w)), 0);
    let now = crate::pyutil::filetime_now();
    tick(&mut reg, now);
    assert_eq!(drone(&reg, ids[0]).activity, ENTITY_SALVAGING);
    // A clock far behind salvages the one wreck once.
    tick(&mut reg, now + 5 * PERIOD);
    assert!(reg.combat().wreck(w).is_none());
    assert!(reg.store().get(w).is_none());
    let got = scrap(&reg);
    assert!(one_wreck().contains(&got), "{got}");
    let d = drone(&reg, ids[0]);
    assert_eq!((d.order, d.firing), (Order::Idle, None));
    assert_eq!(units(&reg), 21);
}

#[test]
fn an_unordered_salvage_drone_takes_its_owners_wrecks_one_after_another() {
    let (mut reg, ids) = world(&[(SALVAGER, 1)]);
    let first = wreck(&mut reg, ALICE, [300.0, 0.0, 0.0]);
    let second = wreck(&mut reg, ALICE, [600.0, 0.0, 0.0]);
    wreck(&mut reg, STRANGER, [100.0, 0.0, 0.0]);
    let full = wreck(&mut reg, ALICE, [200.0, 0.0, 0.0]);
    reg.apply_items(&[Edit::Create {
        type_id: SCRAP,
        quantity: 1,
        to: Slot::new(ALICE, full, crate::fitting::FLAG_CARGO),
    }])
    .expect("loot in a wreck");
    // Naming the one with loot is refused.
    assert_eq!(command(&mut reg, "CmdSalvage", &ids, Some(full)), 1);
    assert_eq!(command(&mut reg, "CmdSalvage", &ids, None), 0);
    let now = crate::pyutil::filetime_now();
    cycles(&mut reg, now, 8);
    assert!(reg.combat().wreck(first).is_none());
    assert!(reg.combat().wreck(second).is_none());
    assert!(reg.combat().wreck(full).is_some());
    let got = scrap(&reg);
    assert!(got >= 2, "{got}");
    assert_eq!(drone(&reg, ids[0]).order, Order::Idle);
}

#[test]
fn two_drones_on_one_wreck_yield_it_once() {
    let (mut reg, ids) = world(&[(SALVAGER, 2)]);
    let w = wreck(&mut reg, ALICE, [500.0, 0.0, 0.0]);
    assert_eq!(command(&mut reg, "CmdSalvage", &ids, Some(w)), 0);
    cycles(&mut reg, crate::pyutil::filetime_now(), 3);
    assert!(one_wreck().contains(&scrap(&reg)));
    assert!(ids.iter().all(|id| drone(&reg, *id).firing.is_none()));
}

#[test]
fn a_full_hold_stops_the_drone_and_keeps_the_wreck() {
    let (mut reg, ids) = world(&[(SALVAGER, 1)]);
    let w = wreck(&mut reg, ALICE, [500.0, 0.0, 0.0]);
    let room = crate::item::find_in(reg.content(), BIG_BAY)
        .expect("the hull")
        .capacity;
    let unit = crate::item::find_in(reg.content(), SCRAP)
        .expect("the scrap")
        .volume;
    reg.apply_items(&[Edit::Create {
        type_id: SCRAP,
        quantity: (room / unit).ceil() as i64,
        to: Slot::new(ALICE, ALICE_SHIP, crate::fitting::FLAG_CARGO),
    }])
    .expect("a full hold");
    assert_eq!(command(&mut reg, "CmdSalvage", &ids, None), 0);
    cycles(&mut reg, crate::pyutil::filetime_now(), 2);
    assert!(reg.combat().wreck(w).is_some());
    assert_eq!(drone(&reg, ids[0]).order, Order::Idle);
}

#[test]
fn an_abandoned_drone_leaves_the_list_and_reconnecting_brings_it_back() {
    let (mut reg, ids) = world(&[(ARMOR_BOT, 2)]);
    assert_eq!(rows_in(&reg, SYSTEM).len(), 2);
    let answer = entity(&mut reg, "CmdAbandonDrone", &[list(&ids)]);
    assert_eq!(answer, PyValue::Dict(vec![]));
    assert!(rows_in(&reg, SYSTEM).is_empty());
    assert!(ids.iter().all(|id| reg.roster().get(*id).is_some()));
    assert_eq!(reg.modules().drones().controlled_by(ALICE_SHIP).count(), 0);
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(BOB_SHIP)), 2);
    let now = crate::pyutil::filetime_now();
    tick(&mut reg, now);
    let answer = entity(&mut reg, "CmdReconnectToDrones", &[list(&ids)]);
    assert_eq!(answer, PyValue::Dict(vec![]));
    assert_eq!(rows_in(&reg, SYSTEM).len(), 2);
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(BOB_SHIP)), 0);
    assert_eq!(drone(&reg, ids[0]).lost_since, None);
    assert_eq!(units(&reg), 22);
}

#[test]
fn reconnecting_stops_at_the_drone_count_and_the_control_range() {
    let (mut reg, ids) = world(&[(ARMOR_BOT, 5)]);
    entity(&mut reg, "CmdAbandonDrone", &[list(&ids)]);
    // Three more from the hangar's stack take three of the five places.
    reg.apply_items(&[Edit::Move {
        item_id: STACK + 10,
        to: Slot::new(ALICE, ALICE_SHIP, FLAG_DRONE_BAY),
    }])
    .expect("the hangar stack into the bay");
    launch(&mut reg, Some(ALICE), &[(STACK + 10, 3)]);
    entity(&mut reg, "CmdReconnectToDrones", &[list(&ids)]);
    assert_eq!(reg.modules().drones().controlled_by(ALICE_SHIP).count(), 5);
    let left: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| drone(&reg, *id).abandoned)
        .collect();
    assert_eq!(left.len(), 3);

    let (mut reg, ids) = world(&[(ARMOR_BOT, 1)]);
    entity(&mut reg, "CmdAbandonDrone", &[list(&ids)]);
    place(&mut reg, ALICE, [10.0 * CONTROL_RANGE, 0.0, 0.0]);
    entity(&mut reg, "CmdReconnectToDrones", &[list(&ids)]);
    assert!(drone(&reg, ids[0]).abandoned);
}

#[test]
fn a_pilot_in_another_ship_reconnects_the_drones_of_the_lost_one() {
    let (mut reg, ids) = world(&[(ARMOR_BOT, 1)]);
    // As if Alice's drone had been launched from a ship she has since lost.
    reg.modules_mut()
        .drones_mut()
        .get_mut(ids[0])
        .expect("out")
        .controller_id = ALICE_SHIP + 500;
    assert!(rows_in(&reg, SYSTEM).is_empty());
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(BOB_SHIP)), 1);
    entity(&mut reg, "CmdReconnectToDrones", &[list(&ids)]);
    assert_eq!(drone(&reg, ids[0]).controller_id, ALICE_SHIP);
    assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(BOB_SHIP)), 0);
}

#[test]
fn a_hurt_drone_that_times_out_comes_home_hurt() {
    let (mut reg, ids) = world(&[(ARMOR_BOT, 1)]);
    let now = crate::pyutil::filetime_now();
    hurt(&mut reg, ids[0], now);
    entity(&mut reg, "CmdAbandonDrone", &[list(&ids)]);
    tick(&mut reg, now);
    tick(&mut reg, now + ABANDON_AFTER);
    let kept = crate::repair::hurt(&reg, ids[0]).expect("the damage is kept");
    assert_eq!((kept.armor, kept.structure), (HURT, HURT));
}

#[test]
fn an_abandoned_drone_left_too_long_goes_to_the_hangar_whatever_happened_to_the_ship() {
    let (mut reg, ids) = world(&[(ARMOR_BOT, 1)]);
    entity(&mut reg, "CmdAbandonDrone", &[list(&ids)]);
    reg.modules_mut()
        .drones_mut()
        .get_mut(ids[0])
        .expect("out")
        .controller_id = ALICE_SHIP + 500;
    let now = crate::pyutil::filetime_now();
    tick(&mut reg, now);
    tick(&mut reg, now + ABANDON_AFTER);
    assert!(reg.modules().drones().get(ids[0]).is_none());
    assert_eq!(
        reg.store().get(ids[0]).map(|i| i.flag_id),
        Some(crate::model::FLAG_HANGAR)
    );
    assert_eq!(units(&reg), 21);
}
