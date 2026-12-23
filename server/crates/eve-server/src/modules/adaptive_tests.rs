//! The Reactive hardeners' and the energizer's tests. **Every type and number
//! here is invented** (types 990,730,xxx, round values); only the client's
//! effect and attribute ids are real.

use super::adaptive::shift;
use super::*;
use crate::damage::{Damage, Layer, Profile, ShipDamage};
use crate::space_state::{Motion, Presence};

const T0: i64 = 133_000_000_000_000_000;
const SEC: i64 = 1_000 * MSEC;
const ALICE: i64 = 90_730_001;
const SHIP: i64 = 100_730_001;
const SYSTEM: i64 = 30_730_001;
const HULL: i64 = 990_730_001;
const ARMOR: i64 = 990_730_002;
const SHIELD: i64 = 990_730_003;
const ENERGIZER: i64 = 990_730_004;
const PLATING: i64 = 990_730_005;
const M_ARMOR: i64 = 100_730_101;
const M_SHIELD: i64 = 100_730_102;
const M_ENERGIZER: i64 = 100_730_103;
const M_PLATING: i64 = 100_730_104;
const E_PLATING: i64 = 990_730;
const ARMOR_EM: i64 = 267;
const ARMOR_KINETIC: i64 = 269;
const HULL_EM: i64 = 113;
/// Invented: the resonance every hardener starts from, and its step.
const OWN: f64 = 0.8;
const STEP: f64 = 0.1;
/// Invented: what the energizer multiplies the hull's resonances by.
const HULL_FACTOR: f64 = 0.25;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

// ---------------------------------------------------------------------------
// The rule
// ---------------------------------------------------------------------------

/// What any adaptation keeps: the sum, the range and the step. And the type
/// felt most is resisted better than before.
fn check_shift(res: [f64; 4], felt: [f64; 4]) {
    let got = shift(res, felt, STEP);
    let (before, after): (f64, f64) = (res.iter().sum(), got.iter().sum());
    assert!(close(before, after), "{res:?} {felt:?} -> {got:?}");
    assert!(got.iter().all(|r| (0.0..=1.0).contains(r)), "{got:?}");
    let most = (0..4)
        .max_by(|&a, &b| felt[a].total_cmp(&felt[b]))
        .expect("four types");
    assert!(got[most] < res[most], "{res:?} {felt:?} -> {got:?}");
    // No type gives more than a step.
    assert!((0..4).all(|i| got[i] - res[i] <= STEP + 1e-9), "{got:?}");
}

#[test]
fn an_adaptation_keeps_the_sum_and_improves_the_type_felt_most() {
    check_shift([OWN; 4], [0.0, 0.0, 5.0, 0.0]);
    check_shift([OWN; 4], [7.0, 0.0, 0.0, 3.0]);
    check_shift([OWN; 4], [1.0, 9.0, 2.0, 8.0]);
    // A giver that has little left to give.
    check_shift([0.99, 0.5, 0.5, 0.5], [0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn the_sum_stays_and_nothing_leaves_the_range() {
    let mut res = [OWN, 0.7, 0.9, 0.6];
    let sum: f64 = res.iter().sum();
    for i in 0..20 {
        let felt = [f64::from(i % 3), 1.0, 0.0, 0.0];
        res = shift(res, felt, STEP);
        assert!(close(res.iter().sum(), sum), "{res:?}");
        assert!(res.iter().all(|r| (0.0..=1.0).contains(r)), "{res:?}");
    }
}

#[test]
fn no_damage_leaves_the_resonances_alone() {
    let res = [0.4, 0.9, 0.8, 0.7];
    assert_eq!(shift(res, [0.0; 4], STEP), res);
}

// ---------------------------------------------------------------------------
// What a layer felt
// ---------------------------------------------------------------------------

#[test]
fn a_layer_counts_what_it_took_after_its_resonances_and_up_to_what_it_had() {
    let res = |em| Damage {
        em,
        explosive: 1.0,
        kinetic: 1.0,
        thermal: 1.0,
    };
    let profile = Profile {
        shield_capacity: 100.0,
        shield_recharge_rate: 1_000_000.0,
        armor_hp: 1_000.0,
        hp: 1_000.0,
        shield_resonance: res(0.5),
        armor_resonance: res(0.25),
        hull_resonance: res(1.0),
    };
    let mut s = ShipDamage::full(profile, T0);
    let untouched = s;
    // 400 em is 200 to the shield, which has 100: half the volley goes on,
    // and 200 em of it is 50 to the armour.
    s.apply(
        Damage {
            em: 400.0,
            ..Damage::ZERO
        },
        T0,
    );
    let shield = s.take_felt(Layer::Shield);
    assert!(close(shield.em, 100.0) && close(shield.total(), 100.0));
    let armour = s.take_felt(Layer::Armour);
    assert!(close(armour.em, 50.0) && close(armour.total(), 50.0));
    assert_eq!(s.take_felt(Layer::Shield), Damage::ZERO, "read once");
    assert_eq!(s.take_felt(Layer::Armour), Damage::ZERO);
    assert_eq!(s.take_felt(Layer::Hull), Damage::ZERO);
    assert_ne!(s, untouched, "the health differs");
}

// ---------------------------------------------------------------------------
// In a world
// ---------------------------------------------------------------------------

fn content() -> crate::content::Content {
    let mut c = crate::content::Content::fixture();
    let hardener = |id: i64, group: i64, effect: i64, attrs: [i64; 4], name: &str| {
        let res: String = attrs.iter().map(|a| format!("{a}={OWN};")).collect();
        format!(
            "type\t{id}\t{group}\t7\t1\t1\t5.0\t0.0\t0.0\t1.0\t{effect}\t13,16,{effect}\t\
             {res}73=5000.0;6=0.0;9=40.0;763=1.0;1849={}\t{name}\n",
            STEP * 100.0
        )
    };
    let rows = format!(
        "{}\
         type\t{HULL}\t25\t6\t1\t1\t20000.0\t130.0\t1200000.0\t33.0\t0\t5000\t\
         9=310.0;37=355.0;76=20000.0;263=420.0;265=440.0;113=0.6;283=25.0\tInvented Hull\n\
         {}{}\
         type\t{ENERGIZER}\t81\t7\t1\t1\t5.0\t0.0\t0.0\t1.0\t6484\t11,16,6484\t\
         73=5000.0;6=0.0;9=40.0;763=1.0;1014=1.0;974={HULL_FACTOR};975={HULL_FACTOR};\
         976={HULL_FACTOR};977={HULL_FACTOR}\tInvented Energizer\n\
         type\t{PLATING}\t78\t7\t1\t1\t5.0\t0.0\t0.0\t1.0\t0\t11,16,{E_PLATING}\t\
         267=0.7\tInvented Plating\n\
         effect\t4928\t1\t0\t73\t0\t0\t0\t0\tadaptiveArmorHardener\t1\n\
         effect\t13096\t1\t0\t73\t0\t0\t0\t0\tadaptiveShieldHardener\t1\n\
         effect\t6484\t1\t1\t73\t0\t0\t0\t0\temergencyHullEnergizer\t1\n\
         effect\t{E_PLATING}\t4\t0\t0\t0\t0\t0\t0\tinventedPlating\t\n\
         modifier\t{E_PLATING}\tshipID\tItemModifier\t267\t267\t0\t\t\n\
         attrmeta\t{ARMOR_EM}\t0\t0\t0\t0\t5\n",
        crate::typedata::FIXTURE,
        hardener(
            ARMOR,
            77,
            4928,
            [267, 268, 269, 270],
            "Invented Armor Hardener"
        ),
        hardener(
            SHIELD,
            79,
            13096,
            [271, 272, 273, 274],
            "Invented Shield Hardener"
        ),
    );
    let table = crate::typedata::Table::parse(&rows).expect("the test rows parse");
    c.insert("typedata", crate::typedata::Installed::build(table));
    c
}

/// Alice in space with the two hardeners and the energizer fitted, nothing
/// running; `plating` adds a passive armour resist of the same kind.
fn world(plating: bool) -> Registry {
    let content = std::sync::Arc::new(content());
    let mut reg = Registry::new(crate::model::SandboxConfig {
        characters: vec![crate::model::Character {
            character_id: ALICE,
            name: "Alice".to_owned(),
            ship_id: SHIP,
            ship_type_id: HULL,
            solar_system_id: Some(SYSTEM),
            ..crate::model::Character::default()
        }],
        ..crate::model::SandboxConfig::default()
    })
    .with_content(content.clone());
    let mut items = reg.store().items().to_vec();
    for i in items.iter_mut().filter(|i| i.item_id == SHIP) {
        i.type_id = HULL;
        i.group_id = 25;
    }
    let mut fit = vec![
        (M_ARMOR, ARMOR, 11),
        (M_SHIELD, SHIELD, 19),
        (M_ENERGIZER, ENERGIZER, 12),
    ];
    if plating {
        fit.push((M_PLATING, PLATING, 13));
    }
    for (id, ty, flag) in fit {
        let t = crate::item::find_in(&content, ty).expect("a test type");
        items.push(crate::item::Item {
            item_id: id,
            type_id: ty,
            owner_id: ALICE,
            location_id: SHIP,
            flag_id: flag,
            quantity: 1,
            group_id: t.group_id,
            category_id: t.category_id,
            singleton: true,
        });
    }
    reg.apply_snapshot(crate::store::Snapshot {
        items,
        next_item_id: 100_731_000,
        ..crate::store::Snapshot::default()
    });
    let _ = reg.roster_mut().leave(ALICE);
    reg.roster_mut().arrive(Presence::arriving(
        ALICE,
        SHIP,
        SYSTEM,
        Motion::arrived([0.0; 3], [0.0; 3]),
    ));
    drain(&mut reg);
    reg
}

/// Every attribute change pushed so far, as `(item, attribute, new)`.
fn drain(reg: &mut Registry) -> Vec<(i64, i64, f64)> {
    let mut pushes: Vec<_> = reg.take_pending().into_iter().map(|(_, p)| p).collect();
    pushes.extend(reg.take_due(std::time::Instant::now() + Duration::from_secs(3_600)));
    pushes
        .into_iter()
        .map(|p| p.to_push())
        .filter(|(n, _)| *n == "OnModuleAttributeChange")
        .filter_map(|(_, a)| match (&a[1], &a[2], &a[4]) {
            (PyValue::Int(item), PyValue::Int(id), PyValue::Real(new)) => Some((*item, *id, *new)),
            _ => None,
        })
        .collect()
}

fn profile(reg: &Registry) -> Profile {
    crate::dogma::profile(reg, SHIP).expect("a sheet")
}

fn on(reg: &mut Registry, module: i64, effect: &str, t: i64) -> Result<PyValue, ServiceError> {
    activate(reg, Some(ALICE), module, effect, None, 1000, t)
}

/// A record with no shield left, so a volley lands on the armour.
fn bare_armour(reg: &mut Registry) {
    let mut record = ShipDamage::full(profile(reg), T0);
    record.apply(
        Damage {
            em: record.profile().shield_capacity,
            ..Damage::ZERO
        },
        T0,
    );
    reg.combat_mut().set_ship(SHIP, record);
}

fn em_volley(reg: &mut Registry, t: i64) -> f64 {
    let volley = Damage {
        em: 50.0,
        ..Damage::ZERO
    };
    reg.combat_mut()
        .ship_mut(SHIP)
        .expect("a record")
        .apply(volley, t)
        .armour
}

#[test]
fn a_hardener_resists_only_while_it_runs() {
    let mut reg = world(false);
    assert!(close(profile(&reg).armor_resonance.em, 1.0), "online only");
    assert!(close(profile(&reg).shield_resonance.em, 1.0));
    on(&mut reg, M_ARMOR, "adaptiveArmorHardener", T0).expect("armour");
    let p = profile(&reg);
    for r in [
        p.armor_resonance.em,
        p.armor_resonance.explosive,
        p.armor_resonance.kinetic,
        p.armor_resonance.thermal,
    ] {
        assert!(close(r, OWN), "{r}");
    }
    assert!(close(p.shield_resonance.em, 1.0), "the other layer");
    on(&mut reg, M_SHIELD, "adaptiveShieldHardener", T0).expect("shield");
    assert!(close(profile(&reg).shield_resonance.em, OWN));
}

#[test]
fn a_hardener_shares_the_stacking_penalty_with_another_multiplier() {
    let mut reg = world(true);
    assert!(close(profile(&reg).armor_resonance.em, 0.7));
    on(&mut reg, M_ARMOR, "adaptiveArmorHardener", T0).expect("armour");
    let got = profile(&reg).armor_resonance.em;
    // Both apply, and the weaker one less than in full.
    assert!(got < 0.7 && got > 0.7 * OWN, "{got}");
}

#[test]
fn a_hardener_adapts_at_each_cycle_and_starts_even_again() {
    let mut reg = world(false);
    bare_armour(&mut reg);
    on(&mut reg, M_ARMOR, "adaptiveArmorHardener", T0).expect("armour");
    drain(&mut reg);
    let first = em_volley(&mut reg, T0 + SEC);
    tick(&mut reg, T0 + 5 * SEC);
    let r = profile(&reg).armor_resonance;
    assert!(r.em < OWN, "{r:?}");
    let sum = r.em + r.explosive + r.kinetic + r.thermal;
    assert!(close(sum, 4.0 * OWN), "{r:?}");
    let told = drain(&mut reg);
    for (item, id, new) in [
        (M_ARMOR, ARMOR_EM, r.em),
        (M_ARMOR, ARMOR_KINETIC, r.kinetic),
        (SHIP, ARMOR_EM, r.em),
        (SHIP, ARMOR_KINETIC, r.kinetic),
    ] {
        // A resonance that did not move is not told.
        assert!(
            close(new, OWN)
                || told
                    .iter()
                    .any(|&(i, a, v)| i == item && a == id && close(v, new)),
            "{item} {id} {new}: {told:?}"
        );
    }
    let second = em_volley(&mut reg, T0 + 6 * SEC);
    assert!(second < first, "{second} < {first}");

    deactivate(
        &mut reg,
        Some(ALICE),
        M_ARMOR,
        "adaptiveArmorHardener",
        T0 + 6 * SEC,
    )
    .expect("asked");
    drain(&mut reg);
    tick(&mut reg, T0 + 10 * SEC);
    assert!(reg.modules().running(M_ARMOR).is_none());
    assert!(close(profile(&reg).armor_resonance.em, 1.0));
    let told = drain(&mut reg);
    assert!(
        told.iter()
            .any(|&(i, a, v)| i == M_ARMOR && a == ARMOR_EM && close(v, OWN)),
        "the module is even again: {told:?}"
    );
    on(&mut reg, M_ARMOR, "adaptiveArmorHardener", T0 + 30 * SEC).expect("again");
    assert!(close(profile(&reg).armor_resonance.em, OWN));
}

#[test]
fn damage_from_before_the_hardener_ran_does_not_count() {
    let mut reg = world(false);
    bare_armour(&mut reg);
    em_volley(&mut reg, T0);
    on(&mut reg, M_ARMOR, "adaptiveArmorHardener", T0 + SEC).expect("armour");
    tick(&mut reg, T0 + 6 * SEC);
    assert!(close(profile(&reg).armor_resonance.em, OWN));
}

#[test]
fn going_offline_mid_cycle_gives_the_module_its_own_values_back() {
    let mut reg = world(false);
    bare_armour(&mut reg);
    on(&mut reg, M_ARMOR, "adaptiveArmorHardener", T0).expect("armour");
    em_volley(&mut reg, T0 + SEC);
    tick(&mut reg, T0 + 5 * SEC);
    drain(&mut reg);
    set_online_inner_for_test(&mut reg, M_ARMOR, false, T0 + 6 * SEC);
    assert!(close(profile(&reg).armor_resonance.em, 1.0));
    tick(&mut reg, T0 + 7 * SEC);
    let told = drain(&mut reg);
    assert!(
        told.iter()
            .any(|&(i, a, v)| i == M_ARMOR && a == ARMOR_EM && close(v, OWN)),
        "{told:?}"
    );
}

fn set_online_inner_for_test(reg: &mut Registry, module: i64, up: bool, t: i64) {
    let f = fitted(reg, Some(ALICE), module).expect("fitted");
    set_online(reg, f, up, t).expect("switched");
}

#[test]
fn the_energizer_resists_for_its_one_cycle_and_burns_out() {
    let mut reg = world(false);
    let before = profile(&reg).hull_resonance;
    on(&mut reg, M_ENERGIZER, "emergencyHullEnergizer", T0).expect("activates");
    let during = profile(&reg).hull_resonance;
    assert!(close(during.em, before.em * HULL_FACTOR), "{during:?}");
    assert!(close(during.explosive, before.explosive * HULL_FACTOR));
    assert!(close(during.kinetic, before.kinetic * HULL_FACTOR));
    assert!(close(during.thermal, before.thermal * HULL_FACTOR));
    assert!(crate::overheat::burnt_out(&reg, M_ENERGIZER));
    let told = drain(&mut reg);
    assert!(
        told.iter()
            .any(|&(i, a, v)| i == SHIP && a == HULL_EM && close(v, before.em * HULL_FACTOR)),
        "{told:?}"
    );
    tick(&mut reg, T0 + 5 * SEC);
    assert!(reg.modules().running(M_ENERGIZER).is_none(), "one cycle");
    assert!(!reg.modules().is_online(M_ENERGIZER), "burnt out");
    assert!(close(profile(&reg).hull_resonance.em, before.em));
    assert!(
        on(
            &mut reg,
            M_ENERGIZER,
            "emergencyHullEnergizer",
            T0 + 9 * SEC
        )
        .is_err()
    );
}

/// A ship left mid-cycle: the module is offline and cannot be run again.
#[test]
fn an_energizer_cut_short_is_still_spent() {
    let mut reg = world(false);
    on(&mut reg, M_ENERGIZER, "emergencyHullEnergizer", T0).expect("activates");
    stop_ship(&mut reg, SHIP, T0 + SEC);
    tick(&mut reg, T0 + 2 * SEC);
    assert!(!reg.modules().is_online(M_ENERGIZER));
    assert!(
        on(
            &mut reg,
            M_ENERGIZER,
            "emergencyHullEnergizer",
            T0 + 3 * SEC
        )
        .is_err()
    );
}

/// Leaving the ship mid-cycle: the record the next volley reads loses what
/// the module gave.
#[test]
fn a_left_hull_keeps_no_resists_from_its_stopped_modules() {
    for (module, effect) in [
        (M_ENERGIZER, "emergencyHullEnergizer"),
        (M_ARMOR, "adaptiveArmorHardener"),
    ] {
        let mut reg = world(false);
        let bare = profile(&reg);
        bare_armour(&mut reg);
        on(&mut reg, module, effect, T0).expect("activates");
        let held = *reg.combat().ship(SHIP).expect("a record").profile();
        assert_ne!(held, bare, "{effect}: the record has the resists");
        stop_ship(&mut reg, SHIP, T0 + SEC);
        let left = *reg.combat().ship(SHIP).expect("a record").profile();
        assert_eq!(left, bare, "{effect}");
    }
}
