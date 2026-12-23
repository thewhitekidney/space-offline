//! The Micro Jump Drive's tests, and the ones for `SetBallMass` /
//! `SetBallAgility` that ride on the same change. **Every id and number here
//! is invented**: the types are 990,641,xxx, the systems 30,641,xxx, the
//! spool and the bloom are round numbers. The client's effect ids appear by
//! name only.

use super::*;
use crate::destiny::Mode;
use crate::modules::{Effect, MSEC};
use crate::sov_hub::fixture as hubfx;
use crate::space_state::{Motion, Presence};

const T0: i64 = 133_000_000_000_000_000;
/// Invented: a spool of twelve seconds.
const SPOOL_MS: i64 = 12_000;
const SPOOL: i64 = SPOOL_MS * MSEC;
/// Invented: the bloom, in percent.
const BLOOM: f64 = 400.0;
/// Invented: the module's reactivation delay, ms.
const REACTIVATION_MS: f64 = 180_000.0;
/// Invented: the MWD's mass addition.
const MASS_ADDITION: f64 = 500_000.0;

const SYSTEM: i64 = 30_641_001;
const ALICE: i64 = 90_641_001;
const BOB: i64 = 90_641_002;
const CAROL: i64 = 90_641_003;
const CORP: i64 = 98_641_001;

const MJD: i64 = 990_641_001;
const SCRAMBLER: i64 = 990_641_002;
const MWD: i64 = 990_641_003;
const IMMOBILE: i64 = 990_641_050;
const FRIGATE: i64 = 990_000_001;
const GROUP_MJD: i64 = 990_641;

const ALICE_MJD: i64 = 100_641_101;
const ALICE_MWD: i64 = 100_641_102;
const BOB_SCRAM: i64 = 100_641_103;
const CAROL_MJD: i64 = 100_641_104;

/// `flagMedSlot0` **[V]**.
const MED_SLOT_0: i64 = 19;

const SCRAMBLE: i64 = 5934;

fn ship(who: i64) -> i64 {
    100_641_000 + (who - ALICE) + 1
}

fn content() -> crate::content::Content {
    let mut c = crate::content::Content::fixture();
    let rows = format!(
        "{}attribute\t973\t0.0\tsignatureRadiusBonusPercent\n\
         attribute\t20\t0.0\tspeedFactor\n\
         type\t{IMMOBILE}\t25\t6\t1\t1\t20000.0\t130.0\t1200000.0\t33.0\t0\t5000\t\
         9=310.0;37=0.0;70=3.1;76=21000.0;263=420.0;265=440.0;552=100.0;600=5.0\tInvented Immobile\n\
         type\t{MJD}\t{GROUP_MJD}\t7\t1\t1\t50.0\t0.0\t0.0\t1.0\t4921\t13,16,4921\t\
         73={SPOOL_MS}.0;182=4385.0;973={BLOOM};669={REACTIVATION_MS};763=1.0;906=1.0;1014=1.0\tInvented Micro Jump Drive\n\
         type\t{SCRAMBLER}\t{GROUP_MJD}\t7\t1\t1\t50.0\t0.0\t0.0\t1.0\t{SCRAMBLE}\t13,16,{SCRAMBLE}\t\
         73=5000.0;1350=1.0;105=2.0\tInvented Scrambler\n\
         type\t{MWD}\t46\t7\t1\t1\t50.0\t0.0\t0.0\t1.0\t6730\t13,16,6730\t\
         73=5000.0;20=500.0;567=1000000.0;796={MASS_ADDITION};554=500.0\tInvented MWD\n\
         effect\t4921\t1\t0\t73\t0\t0\t0\t0\tmicroJumpDrive\teffects.MicroJumpDriveEngage\t0\n\
         effect\t{SCRAMBLE}\t2\t1\t73\t0\t54\t0\t0\twarpScrambleForEntity\teffects.WarpScramble\n\
         effect\t6730\t1\t0\t73\t6\t0\t0\t0\tmoduleBonusMicrowarpdrive\teffects.MicroWarpDrive\n\
         effect\t13\t0\t0\t0\t0\t0\t0\t0\tmedPower\t\n",
        crate::typedata::FIXTURE,
    );
    let table = crate::typedata::Table::parse(&rows).expect("the test rows parse");
    c.insert("typedata", crate::typedata::Installed::build(table));
    c
}

fn item(
    c: &crate::content::Content,
    item_id: i64,
    type_id: i64,
    owner: i64,
    flag_id: i64,
) -> crate::item::Item {
    let t = crate::item::find_in(c, type_id).expect("a test type");
    crate::item::Item {
        item_id,
        type_id,
        owner_id: owner,
        location_id: ship(owner),
        flag_id,
        quantity: 1,
        group_id: t.group_id,
        category_id: t.category_id,
        singleton: true,
    }
}

fn place(reg: &mut Registry, who: i64, at: [f64; 3], velocity: [f64; 3]) {
    let _ = reg.roster_mut().leave(who);
    let mut motion = Motion::arrived(at, velocity);
    if velocity != [0.0; 3] {
        // Flying along its heading.
        motion.mode = Mode::Goto([at[0] + 1.0e9, at[1], at[2]]);
        motion.speed_fraction = 1.0;
    }
    reg.roster_mut()
        .arrive(Presence::arriving(who, ship(who), SYSTEM, motion));
}

/// Alice (a frigate with an MJD and an MWD) at the origin flying +x at
/// 100 m/s, Bob (a frigate with a scrambler) 50 km down +x and at rest,
/// Carol (an immobile hull with an MJD). Every push drained.
fn world() -> Registry {
    let pilot = |id: i64, name: &str| crate::model::Character {
        character_id: id,
        name: name.to_owned(),
        ship_id: ship(id),
        solar_system_id: Some(SYSTEM),
        corporation_id: CORP,
        ..crate::model::Character::default()
    };
    let content = std::sync::Arc::new(content());
    let mut reg = Registry::new(crate::model::SandboxConfig {
        characters: vec![
            pilot(ALICE, "Alice"),
            pilot(BOB, "Bob"),
            pilot(CAROL, "Carol"),
        ],
        ..crate::model::SandboxConfig::default()
    })
    .with_content(content.clone());
    let mut items = reg.store().items().to_vec();
    for i in items.iter_mut() {
        if i.item_id == ship(ALICE) || i.item_id == ship(BOB) {
            i.type_id = FRIGATE;
            i.group_id = 25;
        }
        if i.item_id == ship(CAROL) {
            i.type_id = IMMOBILE;
            i.group_id = 25;
        }
    }
    items.extend([
        item(&content, ALICE_MJD, MJD, ALICE, MED_SLOT_0),
        item(&content, ALICE_MWD, MWD, ALICE, MED_SLOT_0 + 1),
        item(&content, BOB_SCRAM, SCRAMBLER, BOB, MED_SLOT_0),
        item(&content, CAROL_MJD, MJD, CAROL, MED_SLOT_0),
    ]);
    reg.apply_snapshot(crate::store::Snapshot {
        items,
        next_item_id: 100_642_000,
        ..crate::store::Snapshot::default()
    });
    reg.character_mut(ALICE).expect("a pilot").ship_type_id = FRIGATE;
    reg.character_mut(BOB).expect("a pilot").ship_type_id = FRIGATE;
    reg.character_mut(CAROL).expect("a pilot").ship_type_id = IMMOBILE;
    place(&mut reg, ALICE, [0.0; 3], [100.0, 0.0, 0.0]);
    place(&mut reg, BOB, [50_000.0, 0.0, 0.0], [0.0; 3]);
    place(&mut reg, CAROL, [0.0, 0.0, 300_000.0], [0.0; 3]);
    let _ = hubfx::pending(&mut reg);
    let _ = hubfx::due(&mut reg);
    reg
}

fn pushes(reg: &mut Registry) -> Vec<hubfx::Sent> {
    let mut v = hubfx::pending(reg);
    v.extend(hubfx::due(reg));
    v
}

/// Every string and number in a value, joined.
fn flat(v: &PyValue) -> String {
    match v {
        PyValue::Bytes(b) => format!("{} ", String::from_utf8_lossy(b)),
        PyValue::Unicode(s) => format!("{s} "),
        PyValue::Int(n) => format!("{n} "),
        PyValue::Real(n) => format!("{n} "),
        PyValue::Bool(b) => format!("{b} "),
        PyValue::Tuple(l) | PyValue::List(l) => l.iter().map(flat).collect(),
        PyValue::Dict(d) => d.iter().map(|(a, b)| flat(a) + &flat(b)).collect(),
        PyValue::Instance { state, .. } => flat(state),
        PyValue::ObjectEx {
            header, list, dict, ..
        } => {
            flat(header)
                + &list.iter().map(flat).collect::<String>()
                + &dict
                    .iter()
                    .map(|(a, b)| flat(a) + &flat(b))
                    .collect::<String>()
        }
        _ => String::new(),
    }
}

fn text(sent: &[hubfx::Sent]) -> Vec<(String, Option<Vec<i64>>)> {
    sent.iter()
        .map(|(_, a, to)| (a.iter().map(flat).collect::<String>(), to.clone()))
        .collect()
}

/// The raised `UserError`'s key.
fn key(e: &ServiceError) -> String {
    let ServiceError::Raise(PyValue::ObjectEx { header, .. }) = e else {
        panic!("not a raised UserError: {e:?}");
    };
    let PyValue::Tuple(h) = &**header else {
        panic!("odd header")
    };
    let PyValue::Tuple(args) = &h[1] else {
        panic!("odd args")
    };
    let PyValue::Bytes(k) = &args[0] else {
        panic!("odd key")
    };
    String::from_utf8_lossy(k).into_owned()
}

fn engage(reg: &mut Registry, who: i64, module: i64, t: i64) -> Result<PyValue, ServiceError> {
    crate::modules::activate(reg, Some(who), module, "microJumpDrive", None, 1, t)
}

fn position(reg: &Registry, who: i64) -> [f64; 3] {
    reg.roster().get(who).expect("in space").motion.position
}

fn close(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= tol)
}

fn signature(reg: &Registry, who: i64) -> f64 {
    crate::dogma::hull(reg, ship(who))
        .expect("a sheet")
        .signature_radius
}

/// The graphicInfo of each jump flash, with who it went to.
fn flashes(sent: &[hubfx::Sent]) -> Vec<(Vec<i64>, Vec<f64>)> {
    let mut out = Vec::new();
    for (name, args, to) in sent {
        if *name != "DoDestinyUpdate"
            || !args.iter().map(flat).collect::<String>().contains(FX_JUMP)
        {
            continue;
        }
        let PyValue::List(entries) = &args[0] else {
            continue;
        };
        for e in entries {
            let PyValue::Tuple(e) = e else { continue };
            let PyValue::Tuple(call) = &e[1] else {
                continue;
            };
            let PyValue::Tuple(fx) = &call[1] else {
                continue;
            };
            let PyValue::Tuple(info) = fx.last().expect("arguments") else {
                panic!("graphicInfo is a tuple");
            };
            let v = info
                .iter()
                .map(|c| match c {
                    PyValue::Real(r) => *r,
                    other => panic!("a real: {other:?}"),
                })
                .collect();
            out.push((to.clone().unwrap_or_default(), v));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The jump
// ---------------------------------------------------------------------------

#[test]
fn the_drive_jumps_a_hundred_km_along_the_heading_and_keeps_its_velocity() {
    let mut reg = world();
    engage(&mut reg, ALICE, ALICE_MJD, T0).expect("activates");
    // The spool blooms the signature, and only while it runs.
    assert_eq!(signature(&reg, ALICE), 100.0 * (1.0 + BLOOM / 100.0));
    let _ = pushes(&mut reg);
    crate::modules::tick(&mut reg, T0 + SPOOL - 1);
    assert!(close(position(&reg, ALICE), [0.0; 3], 5.0), "not yet");
    crate::modules::tick(&mut reg, T0 + SPOOL);
    let p = position(&reg, ALICE);
    assert!(
        close(p, [DISTANCE, 0.0, 0.0], 5.0),
        "a hundred km down +x: {p:?}"
    );
    let v = reg.roster().get(ALICE).expect("in space").motion.velocity;
    assert!(close(v, [100.0, 0.0, 0.0], 1.0), "velocity kept: {v:?}");
    assert_eq!(signature(&reg, ALICE), 100.0, "the bloom ends");
    let sent = text(&pushes(&mut reg));
    let moved: Vec<_> = sent
        .iter()
        .filter(|(t, _)| t.contains("SetBallPosition"))
        .collect();
    assert_eq!(moved.len(), 1, "one batch moves the ball: {sent:?}");
    assert!(
        !moved[0].0.contains("SetBallVelocity"),
        "no velocity in it: {}",
        moved[0].0
    );
    assert!(
        sent.iter().all(|(t, _)| !t.contains("SetBallVelocity")),
        "the velocity is not touched"
    );
}

#[test]
fn each_viewer_gets_the_flash_relative_to_his_own_ego_ball() {
    let mut reg = world();
    engage(&mut reg, ALICE, ALICE_MJD, T0).expect("activates");
    let _ = pushes(&mut reg);
    crate::modules::tick(&mut reg, T0 + SPOOL);
    let all = flashes(&pushes(&mut reg));
    let to_bob = all
        .iter()
        .find(|(to, _)| to == &vec![BOB])
        .expect("Bob is sent the flash");
    // Alice left from about the origin; Bob is at 50 km.
    assert!(
        (to_bob.1[0] + 50_000.0).abs() < 5.0 && to_bob.1[1].abs() < 5.0 && to_bob.1[2].abs() < 5.0,
        "origin minus Bob's ego: {:?}",
        to_bob.1
    );
    let to_alice = all
        .iter()
        .find(|(to, _)| to == &vec![ALICE])
        .expect("Alice is sent the flash");
    assert!(
        (to_alice.1[0] + DISTANCE).abs() < 5.0,
        "origin minus Alice's own (new) position: {:?}",
        to_alice.1
    );
    assert_ne!(to_bob.1, to_alice.1, "one shared position would be wrong");
}

#[test]
fn a_scram_at_the_end_of_the_spool_blocks_the_jump() {
    let mut reg = world();
    engage(&mut reg, ALICE, ALICE_MJD, T0).expect("activates");
    let _ = pushes(&mut reg);
    // Bob locks Alice and scrams her, six seconds in.
    assert!(reg.locks_mut().add(ship(BOB), ship(ALICE)));
    reg.modules_mut().insert_running(Running {
        character_id: BOB,
        ship_id: ship(BOB),
        module_id: BOB_SCRAM,
        type_id: SCRAMBLER,
        effect: Effect {
            effect_id: SCRAMBLE,
            name: "warpScrambleForEntity",
            category: 2,
            guid: "effects.WarpScramble",
            is_offensive: true,
            duration_attribute: 73,
            warp_safe: None,
        },
        target_id: Some(ship(ALICE)),
        started: T0 + 6_000 * MSEC,
        period: 5_000 * MSEC,
        repeat: 1000,
        cycles: 1,
        stop_at: None,
    });
    crate::modules::tick(&mut reg, T0 + SPOOL);
    assert!(close(position(&reg, ALICE), [0.0; 3], 5.0), "no jump");
    let sent = text(&pushes(&mut reg));
    assert!(
        sent.iter()
            .any(|(t, to)| t.contains("ModuleIsBlocked") && to.as_deref() == Some(&[ALICE][..])),
        "the stop says why: {sent:?}"
    );
    assert!(flashes(&hubfx::pending(&mut reg)).is_empty());
}

#[test]
fn nothing_warps_jumps_or_docks_while_the_drive_spools() {
    let mut reg = world();
    assert!(spooling(&reg, ALICE).is_none());
    engage(&mut reg, ALICE, ALICE_MJD, T0).expect("activates");
    let r = spooling(&reg, ALICE).expect("spooling");
    assert_eq!(r.user_error, SPOOLING);
    assert!(
        crate::movement_guard::check(crate::movement_guard::WARP_GUARDS, &reg, ALICE).is_some()
    );
    assert!(
        crate::movement_guard::check(crate::movement_guard::JUMP_GUARDS, &reg, ALICE).is_some()
    );
    assert_eq!(key(&refuse_dock(&reg, Some(ALICE)).unwrap_err()), SPOOLING);
    // Bob is free.
    assert!(spooling(&reg, BOB).is_none());
    crate::modules::tick(&mut reg, T0 + SPOOL);
    assert!(spooling(&reg, ALICE).is_none(), "free again");
    assert!(refuse_dock(&reg, Some(ALICE)).is_ok());
}

#[test]
fn the_drive_cannot_be_activated_again_until_its_delay_is_over() {
    let mut reg = world();
    engage(&mut reg, ALICE, ALICE_MJD, T0).expect("activates");
    crate::modules::tick(&mut reg, T0 + SPOOL);
    let e = engage(&mut reg, ALICE, ALICE_MJD, T0 + SPOOL + 100_000 * MSEC).expect_err("too soon");
    assert_eq!(key(&e), "ModuleReactivationDelayed2");
    engage(&mut reg, ALICE, ALICE_MJD, T0 + SPOOL + 200_000 * MSEC).expect("after the delay");
}

#[test]
fn an_immobile_ship_cannot_activate_it() {
    let mut reg = world();
    let e = engage(&mut reg, CAROL, CAROL_MJD, T0).expect_err("immobile");
    assert_eq!(key(&e), "CantActivateMJDBecauseOfZeroVelocity");
    assert!(spooling(&reg, CAROL).is_none());
}

#[test]
fn a_stationary_ship_jumps_toward_its_goto_point() {
    let mut reg = world();
    {
        let p = reg.roster_mut().get_mut(ALICE).expect("in space");
        p.motion.velocity = [0.0; 3];
        p.motion.mode = Mode::Goto([0.0, 1.0e9, 0.0]);
    }
    engage(&mut reg, ALICE, ALICE_MJD, T0).expect("activates");
    crate::modules::tick(&mut reg, T0 + SPOOL);
    let p = position(&reg, ALICE);
    assert!(p[1] > DISTANCE - 1_000.0, "up the goto line: {p:?}");
}

#[test]
fn facing_prefers_the_velocity_then_the_goto_point_then_z() {
    assert_eq!(
        facing([0.0; 3], [0.0, 50.0, 0.0], Some([1.0, 0.0, 0.0])),
        [0.0, 1.0, 0.0]
    );
    assert_eq!(
        facing([0.0; 3], [0.5, 0.0, 0.0], Some([0.0, 0.0, 9.0])),
        [0.0, 0.0, 1.0]
    );
    assert_eq!(facing([0.0; 3], [0.0; 3], None), [0.0, 0.0, 1.0]);
    assert_eq!(
        facing([1.0, 1.0, 1.0], [0.0; 3], Some([1.0, 1.0, 5.0])),
        [0.0, 0.0, 1.0]
    );
}

// ---------------------------------------------------------------------------
// Mass and agility
// ---------------------------------------------------------------------------

fn mwd(reg: &mut Registry, activate: bool, t: i64) {
    if activate {
        crate::modules::activate(
            reg,
            Some(ALICE),
            ALICE_MWD,
            "moduleBonusMicrowarpdrive",
            None,
            1000,
            t,
        )
        .expect("the MWD runs");
    } else {
        assert!(crate::modules::stop(reg, ALICE_MWD, t, None));
    }
}

#[test]
fn a_microwarpdrive_tells_the_park_its_new_mass_and_the_stop_tells_it_back() {
    let mut reg = world();
    let hull = crate::dogma::hull(&reg, ship(ALICE)).expect("a sheet");
    let _ = pushes(&mut reg);
    mwd(&mut reg, true, T0);
    let on = crate::dogma::hull(&reg, ship(ALICE)).expect("a sheet");
    assert_eq!(on.mass, hull.mass + MASS_ADDITION);
    let sent = text(&pushes(&mut reg));
    let batch = sent
        .iter()
        .find(|(t, to)| t.contains("SetMaxSpeed") && to.as_ref().is_some_and(|v| v.contains(&BOB)))
        .expect("the pilot and the observer are told");
    assert!(batch.0.contains("SetBallMass"), "{}", batch.0);
    assert!(batch.0.contains(&format!("{}", hull.mass + MASS_ADDITION)));
    assert!(
        !batch.0.contains("SetBallAgility") || on.agility != hull.agility,
        "agility only if it moved"
    );
    // The stop puts the hull's mass back.
    mwd(&mut reg, false, T0 + 1);
    let sent = text(&pushes(&mut reg));
    let back = sent
        .iter()
        .find(|(t, _)| t.contains("SetBallMass"))
        .expect("the stop is told");
    assert!(back.0.contains(&format!("{}", hull.mass)), "{}", back.0);
    assert!(!back.0.contains(&format!("{}", hull.mass + MASS_ADDITION)));
}

#[test]
fn a_change_of_speed_alone_sends_no_mass() {
    // The web path (`ewar`, `npc_ewar`) calls `SetMaxSpeed` itself; this
    // is the module path: with `before` equal in mass and agility, only the
    // speed goes.
    let mut reg = world();
    let h = crate::dogma::hull(&reg, ship(ALICE)).expect("a sheet");
    let _ = pushes(&mut reg);
    let mut before = h;
    before.max_velocity = h.max_velocity - 10.0;
    crate::modules::motion_changed_for_test(&mut reg, ALICE, ship(ALICE), Some(before));
    let sent = text(&pushes(&mut reg));
    let batch = sent
        .iter()
        .find(|(t, _)| t.contains("SetMaxSpeed"))
        .expect("the speed moved");
    assert!(!batch.0.contains("SetBallMass"), "{}", batch.0);
    assert!(!batch.0.contains("SetBallAgility"), "{}", batch.0);
    // With nothing to compare against, all three go.
    crate::modules::motion_changed_for_test(&mut reg, ALICE, ship(ALICE), None);
    let sent = text(&pushes(&mut reg));
    let batch = sent
        .iter()
        .find(|(t, _)| t.contains("SetMaxSpeed"))
        .expect("everything is sent");
    assert!(batch.0.contains("SetBallMass") && batch.0.contains("SetBallAgility"));
}

// ---------------------------------------------------------------------------
// The field generators. Every number is invented, the types 990,641,2xx.
// ---------------------------------------------------------------------------

const GENERATOR: i64 = 990_641_201;
const NARROW: i64 = 990_641_202;
const CAPITAL_GENERATOR: i64 = 990_641_203;
const DREAD: i64 = 990_641_210;
const NOT_A_SHIP: i64 = 990_641_211;

const DAVE: i64 = 90_641_004;
const ERIN: i64 = 90_641_005;

const FIELD_MODULE: i64 = 100_641_201;
const NARROW_MODULE: i64 = 100_641_202;
const CAPITAL_MODULE: i64 = 100_641_203;
const ERIN_SCRAM: i64 = 100_641_204;

/// Invented: how far a field jumps, how wide it is, what it takes.
const RANGE: f64 = 80_000.0;
const RADIUS: f64 = 5_000.0;
const NARROW_CAP: usize = 2;
const CAPITAL_CAP: usize = 1;

const HIGH_SYSTEM: i64 = 30_641_002;

fn field_content() -> crate::content::Content {
    let mut c = content();
    let generator = |id: i64, effect: i64, cap: i64, capital_cap: i64| {
        format!(
            "type\t{id}\t{GROUP_MJD}\t7\t1\t1\t50.0\t0.0\t0.0\t1.0\t{effect}\t13,16,{effect}\t\
             73={SPOOL_MS}.0;182=4385.0;973={BLOOM};1014=1.0;1970=1.0;2066={RANGE};\
             2067={RADIUS};2343=1.0;2832={cap}.0;5686={capital_cap}.0\tInvented Field\n"
        )
    };
    let hull = |id: i64, group: i64, category: i64| {
        format!(
            "type\t{id}\t{group}\t{category}\t1\t1\t20000.0\t130.0\t1200000.0\t33.0\t0\t\t\
             9=310.0;37=300.0;70=3.1;76=21000.0;263=420.0;265=440.0;552=100.0;600=5.0\tInvented Hull\n"
        )
    };
    let mut rows = format!(
        "{}attribute\t973\t0.0\tsignatureRadiusBonusPercent\n\
         attribute\t20\t0.0\tspeedFactor\n\
         attribute\t2343\t0.0\tdisallowTethering\n",
        crate::typedata::FIXTURE
    );
    rows.push_str(&generator(GENERATOR, FIELD, 10, 0));
    rows.push_str(&generator(NARROW, FIELD, NARROW_CAP as i64, 0));
    rows.push_str(&generator(
        CAPITAL_GENERATOR,
        FIELD_CAPITAL,
        10,
        CAPITAL_CAP as i64,
    ));
    rows.push_str(&hull(DREAD, 485, 6));
    // The fixture rat, standing for a dreadnought.
    rows.push_str(&format!(
        "type\t{}\t99111\t11\t1\t1\t20000.0\t130.0\t1200000.0\t33.0\t0\t\t1766=485.0\tInvented Capital Rat\n",
        crate::npc::FIXTURE_RAT.type_id
    ));
    rows.push_str(&hull(NOT_A_SHIP, 100, 18));
    rows.push_str(&hull(IMMOBILE, 25, 6).replace("37=300.0", "37=0.0"));
    rows.push_str(&format!(
        "type\t{SCRAMBLER}\t{GROUP_MJD}\t7\t1\t1\t50.0\t0.0\t0.0\t1.0\t{SCRAMBLE}\t13,16,{SCRAMBLE}\t\
         73=5000.0;1350=1.0;105=2.0\tInvented Scrambler\n\
         effect\t{FIELD}\t1\t1\t73\t0\t0\t0\t0\tmicroJumpPortalDrive\t\n\
         effect\t{FIELD_CAPITAL}\t1\t1\t73\t0\t0\t0\t0\tmicroJumpPortalDriveCapital\t\n\
         effect\t{SCRAMBLE}\t2\t1\t73\t0\t54\t0\t0\twarpScrambleForEntity\teffects.WarpScramble\n\
         effect\t13\t0\t0\t0\t0\t0\t0\t0\tmedPower\t\n"
    ));
    let table = crate::typedata::Table::parse(&rows).expect("the test rows parse");
    c.insert("typedata", crate::typedata::Installed::build(table));
    let sys = |id: i64, sec: &str, name: &str| {
        format!("{id}\t10641001\t20641001\t\t\t{sec}\t\t0\t0\t0\t0\t0\t0\t\t0\t\t\t{name}")
    };
    let universe = crate::celestial::Universe::parse(
        &[
            sys(SYSTEM, "-0.45", "Invented Null"),
            sys(HIGH_SYSTEM, "0.9", "Invented High"),
        ],
        &["10641001\t\t\t\t\tInvented Region".to_owned()],
        &["20641001\t10641001\t\t\t\tInvented Constellation".to_owned()],
    )
    .expect("the test universe parses");
    c.insert("universe", universe);
    c
}

/// Alice, whose ship carries the three generators, at the origin flying +x.
/// Bob 2 km, Carol 3 km and Dave 4 km from her at rest, Erin (with a
/// scrambler) 20 km away.
fn field_world() -> Registry {
    let pilots = [ALICE, BOB, CAROL, DAVE, ERIN];
    let content = std::sync::Arc::new(field_content());
    let mut reg = Registry::new(crate::model::SandboxConfig {
        characters: pilots
            .iter()
            .map(|&id| crate::model::Character {
                character_id: id,
                name: format!("Pilot {id}"),
                ship_id: ship(id),
                ship_type_id: FRIGATE,
                solar_system_id: Some(SYSTEM),
                corporation_id: CORP,
                ..crate::model::Character::default()
            })
            .collect(),
        ..crate::model::SandboxConfig::default()
    })
    .with_content(content.clone());
    let mut items = reg.store().items().to_vec();
    items.retain(|i| !pilots.iter().any(|&p| ship(p) == i.item_id));
    for who in pilots {
        items.push(crate::item::Item {
            item_id: ship(who),
            type_id: FRIGATE,
            owner_id: who,
            location_id: SYSTEM,
            flag_id: 0,
            quantity: 1,
            group_id: 25,
            category_id: 6,
            singleton: true,
        });
    }
    items.extend([
        item(&content, FIELD_MODULE, GENERATOR, ALICE, MED_SLOT_0),
        item(&content, NARROW_MODULE, NARROW, ALICE, MED_SLOT_0 + 1),
        item(
            &content,
            CAPITAL_MODULE,
            CAPITAL_GENERATOR,
            ALICE,
            MED_SLOT_0 + 2,
        ),
        item(&content, ERIN_SCRAM, SCRAMBLER, ERIN, MED_SLOT_0),
    ]);
    reg.apply_snapshot(crate::store::Snapshot {
        items,
        next_item_id: 100_642_000,
        ..crate::store::Snapshot::default()
    });
    place(&mut reg, ALICE, [0.0; 3], [100.0, 0.0, 0.0]);
    place(&mut reg, BOB, [0.0, 2_000.0, 0.0], [0.0; 3]);
    place(&mut reg, CAROL, [0.0, 0.0, 3_000.0], [0.0; 3]);
    place(&mut reg, DAVE, [0.0, -4_000.0, 0.0], [0.0; 3]);
    place(&mut reg, ERIN, [0.0, 0.0, -20_000.0], [0.0; 3]);
    let _ = pushes(&mut reg);
    reg
}

fn retype(reg: &mut Registry, who: i64, type_id: i64) {
    let mut items = reg.store().items().to_vec();
    for i in items.iter_mut().filter(|i| i.item_id == ship(who)) {
        i.type_id = type_id;
        let t = crate::item::find_in(reg.content(), type_id).expect("a test type");
        i.group_id = t.group_id;
        i.category_id = t.category_id;
    }
    reg.apply_snapshot(crate::store::Snapshot {
        items,
        next_item_id: 100_642_000,
        ..crate::store::Snapshot::default()
    });
}

fn field(reg: &mut Registry, module: i64) -> Result<PyValue, ServiceError> {
    let effect = if module == CAPITAL_MODULE {
        "microJumpPortalDriveCapital"
    } else {
        "microJumpPortalDrive"
    };
    crate::modules::activate(reg, Some(ALICE), module, effect, None, 1, T0)
}

fn jump_with(reg: &mut Registry, module: i64) {
    field(reg, module).expect("activates");
    let _ = pushes(reg);
    crate::modules::tick(reg, T0 + SPOOL);
}

/// Who has moved by the jump, of the four others.
fn moved(reg: &Registry, before: &Registry) -> Vec<i64> {
    [BOB, CAROL, DAVE, ERIN]
        .into_iter()
        .filter(|&who| !close(position(reg, who), position(before, who), 5.0))
        .collect()
}

fn lock_and_scram(reg: &mut Registry, target: i64) {
    assert!(reg.locks_mut().add(ship(ERIN), ship(target)));
    reg.modules_mut().insert_running(Running {
        character_id: ERIN,
        ship_id: ship(ERIN),
        module_id: ERIN_SCRAM,
        type_id: SCRAMBLER,
        effect: Effect {
            effect_id: SCRAMBLE,
            name: "warpScrambleForEntity",
            category: 2,
            guid: "effects.WarpScramble",
            is_offensive: true,
            duration_attribute: 73,
            warp_safe: None,
        },
        target_id: Some(ship(target)),
        started: T0,
        period: 5_000 * MSEC,
        repeat: 1000,
        cycles: 1,
        stop_at: None,
    });
}

#[test]
fn a_field_takes_the_ships_in_its_radius_by_the_generators_heading() {
    let mut reg = field_world();
    let before = field_world();
    field(&mut reg, FIELD_MODULE).expect("activates");
    let _ = pushes(&mut reg);
    crate::modules::tick(&mut reg, T0 + SPOOL);
    assert_eq!(moved(&reg, &before), vec![BOB, CAROL, DAVE]);
    for who in [ALICE, BOB, CAROL, DAVE] {
        let from = position(&before, who);
        let want = [from[0] + RANGE, from[1], from[2]];
        let got = position(&reg, who);
        assert!(close(got, want, 5.0), "{who}: {got:?}");
    }
    let v = reg.roster().get(ALICE).expect("in space").motion.velocity;
    assert!(close(v, [100.0, 0.0, 0.0], 1.0), "velocity kept: {v:?}");
    let sent = pushes(&mut reg);
    let lines = text(&sent);
    assert!(lines.iter().all(|(t, _)| !t.contains("SetBallVelocity")));
    assert!(lines.iter().any(|(t, _)| t.contains("SetBallPosition")));
    // Each of the five viewers gets a flash for each of the four ships.
    assert_eq!(flashes(&sent).len(), 20);
}

#[test]
fn a_full_field_takes_no_more_than_its_cap_and_the_nearest() {
    let mut reg = field_world();
    let before = field_world();
    jump_with(&mut reg, NARROW_MODULE);
    let gone = moved(&reg, &before);
    assert!(!gone.is_empty() && gone.len() <= NARROW_CAP, "{gone:?}");
    let gap = |who| crate::space_state::distance([0.0; 3], position(&before, who));
    for left in [BOB, CAROL, DAVE] {
        if !gone.contains(&left) {
            assert!(gone.iter().all(|&g| gap(g) <= gap(left)), "{gone:?}");
        }
    }
}

#[test]
fn a_held_protected_or_immobile_ship_stays_and_so_does_what_is_no_ship() {
    let before = field_world();
    let mut reg = field_world();
    lock_and_scram(&mut reg, BOB);
    crate::invuln::set_enabled(&mut reg, true);
    crate::invuln::grant(&mut reg, CAROL, ship(CAROL), T0);
    retype(&mut reg, DAVE, IMMOBILE);
    jump_with(&mut reg, FIELD_MODULE);
    assert!(
        moved(&reg, &before).is_empty(),
        "{:?}",
        moved(&reg, &before)
    );
    assert!(position(&reg, ALICE)[0] > RANGE / 2.0, "she went");

    let mut reg = field_world();
    retype(&mut reg, BOB, NOT_A_SHIP);
    jump_with(&mut reg, FIELD_MODULE);
    assert_eq!(moved(&reg, &before), vec![CAROL, DAVE]);
}

#[test]
fn a_ship_in_warp_stays() {
    let before = field_world();
    let mut reg = field_world();
    reg.roster_mut().get_mut(BOB).expect("in space").motion.mode = Mode::Warp {
        goto: [1.0e12, 0.0, 0.0],
        effect_stamp: crate::space_state::now_seconds() as i32,
        total_distance: 1.0e12,
        stop_distance: 0.0,
        warp_factor: 3_000,
    };
    field(&mut reg, FIELD_MODULE).expect("activates");
    crate::modules::tick(&mut reg, T0 + SPOOL);
    let bob = position(&reg, BOB);
    assert!(
        bob[0] < RANGE / 2.0 || bob[0] > 2.0 * RANGE,
        "warp goes on: {bob:?}"
    );
    assert_eq!(
        moved(&reg, &before).iter().filter(|&&w| w != BOB).count(),
        2
    );
}

#[test]
fn a_scrambled_generator_jumps_nobody() {
    let before = field_world();
    let mut reg = field_world();
    field(&mut reg, FIELD_MODULE).expect("activates");
    let _ = pushes(&mut reg);
    lock_and_scram(&mut reg, ALICE);
    crate::modules::tick(&mut reg, T0 + SPOOL);
    assert!(moved(&reg, &before).is_empty());
    assert!(close(position(&reg, ALICE), [0.0; 3], 5.0));
    let sent = text(&pushes(&mut reg));
    assert!(
        sent.iter().any(|(t, _)| t.contains("ModuleIsBlocked")),
        "{sent:?}"
    );
}

#[test]
fn only_the_capital_field_takes_capitals_and_only_so_many() {
    let before = field_world();
    let mut reg = field_world();
    retype(&mut reg, BOB, DREAD);
    retype(&mut reg, CAROL, DREAD);
    jump_with(&mut reg, FIELD_MODULE);
    assert_eq!(moved(&reg, &before), vec![DAVE]);

    let mut reg = field_world();
    retype(&mut reg, BOB, DREAD);
    retype(&mut reg, CAROL, DREAD);
    jump_with(&mut reg, CAPITAL_MODULE);
    let gone = moved(&reg, &before);
    let capitals = gone.iter().filter(|w| [BOB, CAROL].contains(w)).count();
    assert!(capitals > 0 && capitals <= CAPITAL_CAP, "{gone:?}");
    assert!(gone.contains(&DAVE), "{gone:?}");
}

#[test]
fn a_spooling_field_blooms_disallows_tethering_and_holds_the_ship() {
    let mut reg = field_world();
    let quiet = signature(&reg, ALICE);
    let tethering = |reg: &Registry| {
        crate::dogma::sheet(reg, ship(ALICE))
            .expect("a sheet")
            .ship(2343)
    };
    assert_eq!(tethering(&reg), 0.0);
    field(&mut reg, FIELD_MODULE).expect("activates");
    assert_eq!(signature(&reg, ALICE), quiet * (1.0 + BLOOM / 100.0));
    assert_eq!(tethering(&reg), 1.0);
    assert!(spooling(&reg, ALICE).is_some());
    crate::modules::tick(&mut reg, T0 + SPOOL);
    assert_eq!(signature(&reg, ALICE), quiet);
    assert_eq!(tethering(&reg), 0.0);
    assert!(spooling(&reg, ALICE).is_none());
}

#[test]
fn a_field_generator_does_not_start_in_high_security() {
    let mut reg = field_world();
    let p = reg.roster_mut().leave(ALICE).expect("in space");
    reg.roster_mut()
        .arrive(Presence::arriving(ALICE, p.ship_id, HIGH_SYSTEM, p.motion));
    let e = field(&mut reg, FIELD_MODULE).expect_err("high security");
    assert_eq!(key(&e), "CantInHighSecSpace");
}

#[test]
fn a_moved_rat_takes_its_home_with_it() {
    let mut reg = field_world();
    let at = [1_000.0, 1_000.0, 0.0];
    let rat = crate::npc::spawn(&mut reg, &crate::npc::FIXTURE_RAT, SYSTEM, at).expect("a rat");
    jump_with(&mut reg, CAPITAL_MODULE);
    let now = reg.roster().get(rat).expect("in space").motion.position;
    assert!(close(now, [at[0] + RANGE, at[1], at[2]], 5.0), "{now:?}");
    let home = reg
        .npcs()
        .get(rat)
        .expect("alive")
        .mind
        .home
        .expect("a home");
    assert!(close(home, [at[0] + RANGE, at[1], at[2]], 5.0), "{home:?}");
}

#[test]
fn a_capital_rat_counts_as_a_capital() {
    let at = [1_000.0, 1_000.0, 0.0];
    let rat_after = |module| {
        let mut reg = field_world();
        let rat = crate::npc::spawn(&mut reg, &crate::npc::FIXTURE_RAT, SYSTEM, at).expect("a rat");
        jump_with(&mut reg, module);
        reg.roster().get(rat).expect("in space").motion.position
    };
    let small = rat_after(FIELD_MODULE);
    assert!(
        close(small, at, 5.0),
        "the small field leaves it: {small:?}"
    );
    // Nearest of all, so the capital field's one capital.
    let capital = rat_after(CAPITAL_MODULE);
    assert!(
        close(capital, [at[0] + RANGE, at[1], at[2]], 5.0),
        "{capital:?}"
    );
}

/// The batch `warp_to_point` books for the observers of a warp that landed.
fn book_settle(reg: &mut Registry, ship: i64) {
    let update = crate::destiny::ActionUpdate::new(
        vec![ERIN, BOB],
        1,
        vec![
            crate::destiny::Action::SetBallPosition {
                ball: ship,
                point: [0.0; 3],
            },
            crate::destiny::Action::SetBallVelocity {
                ball: ship,
                velocity: [0.0; 3],
            },
            crate::destiny::Action::Stop { ball: ship },
        ],
    )
    .expect("a batch");
    reg.schedule(std::time::Duration::from_secs(60), update);
}

fn settle_booked(reg: &Registry, ship: i64) -> bool {
    reg.has_scheduled(|p| crate::service::space::is_warp_settle(p, ship))
}

#[test]
fn a_jump_drops_the_late_arrival_batch_of_each_ship_it_moves() {
    let mut reg = field_world();
    for who in [ALICE, BOB, ERIN] {
        book_settle(&mut reg, ship(who));
        assert!(settle_booked(&reg, ship(who)));
    }
    field(&mut reg, FIELD_MODULE).expect("activates");
    crate::modules::tick(&mut reg, T0 + SPOOL);
    assert!(!settle_booked(&reg, ship(ALICE)));
    assert!(!settle_booked(&reg, ship(BOB)));
    assert!(settle_booked(&reg, ship(ERIN)), "she was not moved");

    // The drive's one ship too.
    let mut reg = world();
    book_settle(&mut reg, ship(ALICE));
    engage(&mut reg, ALICE, ALICE_MJD, T0).expect("activates");
    crate::modules::tick(&mut reg, T0 + SPOOL);
    assert!(!settle_booked(&reg, ship(ALICE)));
}

#[test]
fn a_viewer_far_from_both_ends_is_shown_no_flash() {
    let mut reg = field_world();
    place(
        &mut reg,
        ERIN,
        [0.0, 0.0, 3.0 * crate::grid::GRID_LEAVE],
        [0.0; 3],
    );
    jump_with(&mut reg, FIELD_MODULE);
    let shown = flashes(&pushes(&mut reg));
    assert!(shown.iter().any(|(to, _)| to == &vec![BOB]));
    assert!(shown.iter().all(|(to, _)| to != &vec![ERIN]), "{shown:?}");
}
