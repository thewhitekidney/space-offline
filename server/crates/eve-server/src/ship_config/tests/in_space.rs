//! The maintenance bay in space ([`crate::ship_config::space`]): a hull out
//! of the bay and back. The world is the parent module's: Alice flies the
//! carrier, Bob is in her fleet, Carol in her corporation, Dave is nobody.

use super::*;
use crate::grid::GridRole;
use crate::pilotless;

/// The hull the tests put in a bay or in space, and what is in its hold.
const HULL: i64 = 100_660_201;
const CARGO_IN_HULL: i64 = 100_660_202;
const OTHER: i64 = 100_660_203;

fn call(w: &mut World, who: i64, method: &str, args: &[i64]) -> Result<(), ServiceError> {
    let args: Vec<PyValue> = args.iter().map(|a| PyValue::Int(*a)).collect();
    let bind = PyValue::Tuple(vec![PyValue::Int(SYSTEM), PyValue::Int(5)]);
    w.reg
        .dispatch(&Request {
            service: "ship",
            method,
            args: &args,
            kwargs: &[],
            bind_params: Some(&bind),
            actor: Some(who),
        })
        .map(|v| assert_eq!(v, PyValue::None, "{method}: the client drops the answer"))
}

fn launch(w: &mut World, who: i64, carrier: i64, hull: i64) -> Result<(), ServiceError> {
    call(w, who, "LaunchFromContainer", &[carrier, hull])
}

fn scoop(w: &mut World, who: i64, hull: i64) -> Result<(), ServiceError> {
    call(w, who, "ScoopToSMA", &[hull])
}

/// Add items to the world's store.
fn add(w: &mut World, more: Vec<Item>) {
    let mut items = w.reg.store().items().to_vec();
    items.extend(more);
    w.reg.apply_snapshot(crate::store::Snapshot {
        items,
        next_item_id: 100_661_000,
        ..crate::store::Snapshot::default()
    });
}

/// A hull of `ty` owned by `owner` in the carrier's bay, with cargo in it.
fn in_bay(w: &mut World, id: i64, ty: i64, owner: i64) {
    let hull = make(&w.content, id, ty, owner, ship(ALICE), FLAG_SMB, 1, true);
    add(w, vec![hull]);
}

/// A hull of `ty` abandoned in space where the pilots are.
fn adrift(w: &mut World, id: i64, ty: i64, owner: i64) {
    let hull = make(
        &w.content,
        id,
        ty,
        owner,
        SYSTEM,
        crate::combat::FLAG_IN_SPACE,
        1,
        true,
    );
    add(w, vec![hull]);
    let at = w.reg.roster().get(ALICE).expect("Alice").motion.position;
    let c = w.who(owner);
    pilotless::abandon(
        &mut w.reg,
        pilotless::Abandoned {
            ship_id: id,
            type_id: ty,
            owner_id: owner,
            corp_id: c.corporation_id,
            alliance_id: None,
            system: SYSTEM,
            abandoned_at: 1,
        },
        Motion::arrived(at, [0.0; 3]),
    );
}

fn sorted_items(w: &World) -> Vec<Item> {
    let mut v = w.reg.store().items().to_vec();
    v.sort_by_key(|i| i.item_id);
    v
}

fn move_ball(w: &mut World, key: i64, by: f64) {
    w.reg
        .roster_mut()
        .get_mut(key)
        .expect("in space")
        .motion
        .position[0] += by;
}

/// Every ball the pushes add to or take from `viewer`'s park.
fn park_changes(w: &mut World, viewer: i64) -> (Vec<i64>, Vec<i64>) {
    let (mut added, mut gone) = (Vec::new(), Vec::new());
    for (_, p) in w.reg.take_pending() {
        if !p.audience().unwrap_or_default().contains(&viewer) {
            continue;
        }
        match p.grid() {
            GridRole::Adds(a) => added.extend(a.iter().map(|(id, _)| *id)),
            GridRole::Removes(r) => gone.extend(r),
            _ => {}
        }
    }
    (added, gone)
}

/// A refusal: the client's key, and nothing moved, launched or told.
#[track_caller]
fn refused(w: &mut World, key: &str, call: impl FnOnce(&mut World) -> Result<(), ServiceError>) {
    let _ = w.reg.take_pending();
    let items = sorted_items(w);
    let rows = w.reg.deltas().of(pilotless::KIND).len();
    let balls = w.reg.roster().in_system(SYSTEM).len();
    let e = call(w).expect_err("refused");
    assert_eq!(key_of(&e), key, "{e:?}");
    assert_eq!(sorted_items(w), items, "the store");
    assert_eq!(w.reg.deltas().of(pilotless::KIND).len(), rows, "the rows");
    assert_eq!(w.reg.roster().in_system(SYSTEM).len(), balls, "the roster");
    assert!(w.reg.take_pending().is_empty(), "no pushes");
}

/// Out and back: the hull is abandoned in space with its cargo, then sits in
/// the same slot again, and no item is made or lost. A second pilot's park
/// gains one ball and then loses it.
#[test]
fn launch_then_scoop_puts_the_hull_back_where_it_was() {
    let mut w = space();
    in_bay(&mut w, HULL, HULL_S, ALICE);
    let cargo = make(
        &w.content,
        CARGO_IN_HULL,
        STUFF,
        ALICE,
        HULL,
        FLAG_CARGO,
        7,
        false,
    );
    add(&mut w, vec![cargo]);
    let before = sorted_items(&w);
    let _ = w.reg.take_pending();

    launch(&mut w, ALICE, ship(ALICE), HULL).expect("launched");
    let out = w.item(HULL);
    assert_eq!(
        (out.location_id, out.flag_id, out.owner_id),
        (SYSTEM, crate::combat::FLAG_IN_SPACE, ALICE)
    );
    assert_eq!(w.units(HULL, FLAG_CARGO), 7);
    assert!(pilotless::is_pilotless(&w.reg, HULL));
    let at = |w: &World, key| w.reg.roster().get(key).expect("a ball").motion.position;
    let gap = crate::space_state::distance(at(&w, ALICE), at(&w, HULL));
    let radius = |t| f64::from(crate::destiny::hull::of_in(&w.content, t).radius);
    assert!(
        gap > radius(CARRIER) + radius(HULL_S),
        "clear of the carrier: {gap}"
    );
    assert_eq!(park_changes(&mut w, BOB), (vec![HULL], vec![]));

    scoop(&mut w, ALICE, HULL).expect("scooped");
    assert_eq!(
        sorted_items(&w),
        before,
        "the same slot, nothing else moved"
    );
    assert!(!pilotless::is_pilotless(&w.reg, HULL));
    assert!(w.reg.roster().get(HULL).is_none());
    assert!(w.reg.deltas().of(pilotless::KIND).is_empty());
    assert_eq!(park_changes(&mut w, BOB), (vec![], vec![HULL]));
}

#[test]
fn the_owner_boards_a_launched_hull() {
    let mut w = space();
    in_bay(&mut w, HULL, HULL_S, ALICE);
    let pod = make(
        &w.content,
        A_CAPSULE,
        CAPSULE_T,
        ALICE,
        ship(ALICE),
        crate::fitting::FLAG_CAPSULE,
        1,
        true,
    );
    add(&mut w, vec![pod]);
    launch(&mut w, ALICE, ship(ALICE), HULL).expect("launched");
    let bind = PyValue::Tuple(vec![PyValue::Int(SYSTEM), PyValue::Int(5)]);
    let args = [PyValue::Int(HULL), PyValue::Int(ship(ALICE))];
    w.reg
        .dispatch(&Request {
            service: "ship",
            method: "Board",
            args: &args,
            kwargs: &[],
            bind_params: Some(&bind),
            actor: Some(ALICE),
        })
        .expect("boarded");
    assert_eq!(w.who(ALICE).ship_id, HULL);
    assert!(!pilotless::is_pilotless(&w.reg, HULL));
    assert!(pilotless::is_pilotless(&w.reg, ship(ALICE)), "the carrier");
}

/// The second scoop of one hull finds nothing: it is in one bay, once.
#[test]
fn a_hull_is_scooped_once() {
    let mut w = space();
    adrift(&mut w, HULL, HULL_S, ALICE);
    scoop(&mut w, ALICE, HULL).expect("her own hull");
    let h = w.item(HULL);
    assert_eq!(
        (h.location_id, h.flag_id, h.owner_id),
        (ship(ALICE), FLAG_SMB, ALICE)
    );
    refused(&mut w, "ShipNotHere", |w| scoop(w, ALICE, HULL));
}

#[test]
fn a_strangers_hull_is_not_scooped() {
    let mut w = space();
    adrift(&mut w, HULL, HULL_S, DAVE);
    refused(&mut w, "CustomNotify", |w| scoop(w, ALICE, HULL));
}

#[test]
fn scoop_refusals_change_nothing() {
    let mut w = space();
    adrift(&mut w, HULL, HULL_S, ALICE);
    // A carrier's volume does not fit a carrier's bay.
    adrift(&mut w, OTHER, CARRIER, ALICE);
    refused(&mut w, "NotEnoughCargoSpace", |w| scoop(w, ALICE, OTHER));
    refused(&mut w, "ShipAlreadyHasPilot", |w| {
        scoop(w, ALICE, ship(BOB))
    });
    // Bob's ship has no bay.
    adrift(&mut w, CARGO_IN_HULL, HULL_S, BOB);
    refused(&mut w, "CustomNotify", |w| scoop(w, BOB, CARGO_IN_HULL));
    // A capsule adrift.
    adrift(&mut w, A_CAPSULE, CAPSULE_T, ALICE);
    refused(&mut w, "CannotAddShipTypeToMaintainanceBay", |w| {
        scoop(w, ALICE, A_CAPSULE)
    });
    move_ball(&mut w, HULL, 1.0e6);
    refused(&mut w, "NotCloseEnoughToLoot", |w| scoop(w, ALICE, HULL));
    move_ball(&mut w, HULL, -1.0e6);
}

/// A hull another player has locked stays; the scooper's own lock does not
/// count.
#[test]
fn a_hull_a_player_has_locked_is_not_scooped() {
    let mut w = space();
    adrift(&mut w, HULL, HULL_S, ALICE);
    w.reg.locks_mut().add(ship(DAVE), HULL);
    refused(&mut w, "CannotScoopTargetedShip", |w| scoop(w, ALICE, HULL));
    w.reg.locks_mut().remove(ship(DAVE), HULL);
    w.reg.locks_mut().add(ship(ALICE), HULL);
    scoop(&mut w, ALICE, HULL).expect("only her own lock");
}

#[test]
fn launch_refusals_change_nothing() {
    let mut w = space();
    in_bay(&mut w, HULL, HULL_S, ALICE);
    refused(&mut w, "ShipNotHere", |w| {
        launch(w, ALICE, ship(ALICE), A_STUFF)
    });
    refused(&mut w, "CannotAccessShipHangar", |w| {
        launch(w, ALICE, ship(BOB), HULL)
    });
}

/// A guest takes their own hull out of a bay the owner's switches let them
/// use, within reach. Nobody else takes it out, the bay's owner included.
#[test]
fn launch_from_another_pilots_bay_follows_the_ship_config() {
    let mut w = space();
    in_bay(&mut w, HULL, HULL_S, BOB);
    in_bay(&mut w, OTHER, HULL_S, ALICE);
    refused(&mut w, "CannotAccessShipHangar", |w| {
        launch(w, BOB, ship(ALICE), HULL)
    });
    w.set(ALICE, &[(KEY_SMB_FLEET, true)]);
    refused(&mut w, "CannotAccessShipHangar", |w| {
        launch(w, BOB, ship(ALICE), OTHER)
    });
    move_ball(&mut w, BOB, 1.0e6);
    refused(&mut w, "CustomNotify", |w| {
        launch(w, BOB, ship(ALICE), HULL)
    });
    move_ball(&mut w, BOB, -1.0e6);
    launch(&mut w, BOB, ship(ALICE), HULL).expect("his own hull");
    assert_eq!(w.item(HULL).owner_id, BOB);

    in_bay(&mut w, CARGO_IN_HULL, HULL_S, CAROL);
    refused(&mut w, "CannotAccessShipHangar", |w| {
        launch(w, ALICE, ship(ALICE), CARGO_IN_HULL)
    });
}

/// The row and the store are all a launched hull needs to come back.
#[test]
fn a_launched_hull_survives_a_restart() {
    let mut w = space();
    in_bay(&mut w, HULL, HULL_S, ALICE);
    launch(&mut w, ALICE, ship(ALICE), HULL).expect("launched");
    let left = w.reg.roster().get(HULL).expect("a ball").motion.position;
    let rows = w.reg.deltas().of(pilotless::KIND).clone();
    let items = w.reg.store().items().to_vec();

    let mut again = space();
    again.reg.apply_snapshot(crate::store::Snapshot {
        items,
        next_item_id: 100_661_000,
        ..crate::store::Snapshot::default()
    });
    for (k, v) in rows {
        again.reg.deltas_mut().put(pilotless::KIND, k, v);
    }
    pilotless::restore(&mut again.reg);
    assert!(pilotless::is_pilotless(&again.reg, HULL));
    assert_eq!(
        again.reg.roster().get(HULL).map(|p| p.motion.position),
        Some(left)
    );
    scoop(&mut again, ALICE, HULL).expect("scooped after the restart");
}

/// Armour and structure damage of the invented hull: most of it gone.
const ARMOUR_HURT: f64 = 20.0;
const STRUCTURE_HURT: f64 = 950.0;

/// `(armour, structure)` damage on the hull's health record.
fn damage_of(w: &World, hull: i64) -> (f64, f64) {
    let now = crate::pyutil::filetime_now();
    let r = w.reg.combat().ship(hull).expect("a record").rings(now);
    (r.armor_damage, r.damage)
}

/// Put damage on a hull as a dock leaves it: a row and no record.
fn docked_damaged(w: &mut World, hull: i64) {
    let h = crate::repair::Hurt {
        armor: ARMOUR_HURT,
        structure: STRUCTURE_HURT,
    };
    crate::repair::put(&mut w.reg, hull, h);
}

#[test]
fn damage_goes_into_the_bay_and_comes_out_again() {
    let mut w = space();
    adrift(&mut w, HULL, HULL_S, ALICE);
    docked_damaged(&mut w, HULL);
    crate::repair::seed(&mut w.reg, HULL, HULL_S);
    let before = damage_of(&w, HULL);
    assert!(before.1 > 0.0, "damaged: {before:?}");

    scoop(&mut w, ALICE, HULL).expect("scooped");
    crate::combat::tick(&mut w.reg, crate::pyutil::filetime_now());
    assert!(w.reg.combat().ship(HULL).is_none(), "no record in a bay");
    launch(&mut w, ALICE, ship(ALICE), HULL).expect("launched");
    crate::combat::tick(&mut w.reg, crate::pyutil::filetime_now());
    assert_eq!(damage_of(&w, HULL), before);
    assert!(crate::repair::hurt(&w.reg, HULL).is_none(), "no stale row");
}

#[test]
fn a_hull_docked_damaged_is_launched_damaged() {
    let mut w = space();
    in_bay(&mut w, HULL, HULL_S, ALICE);
    docked_damaged(&mut w, HULL);
    launch(&mut w, ALICE, ship(ALICE), HULL).expect("launched");
    assert_eq!(damage_of(&w, HULL), (ARMOUR_HURT, STRUCTURE_HURT));
    assert!(crate::repair::hurt(&w.reg, HULL).is_none(), "no stale row");
}

#[test]
fn damage_in_the_bay_survives_a_restart() {
    let mut w = space();
    adrift(&mut w, HULL, HULL_S, ALICE);
    docked_damaged(&mut w, HULL);
    crate::repair::seed(&mut w.reg, HULL, HULL_S);
    let before = damage_of(&w, HULL);
    scoop(&mut w, ALICE, HULL).expect("scooped");
    let rows = w.reg.deltas().of(crate::repair::KIND).clone();
    let items = w.reg.store().items().to_vec();

    let mut again = space();
    again.reg.apply_snapshot(crate::store::Snapshot {
        items,
        next_item_id: 100_661_000,
        ..crate::store::Snapshot::default()
    });
    for (k, v) in rows {
        again.reg.deltas_mut().put(crate::repair::KIND, k, v);
    }
    launch(&mut again, ALICE, ship(ALICE), HULL).expect("launched");
    assert_eq!(damage_of(&again, HULL), before);
}
