//! The interrupt seam over a real socket (`eve_bot::watch`): a bot deep in a
//! blocking script -- cutting ice, sucking gas -- still notices the pilot who
//! locks it, and a stop word.
//!
//! **Invented rows only** (the no-client-data rule): the ids the bot knows its
//! own kit by (its public constants) with invented numbers, one invented ice
//! field and one invented gas site. **No `[A]` value is an expected value**:
//! the assertions are about kinds, verdicts and what was in the hold.

use super::common::{SYSTEM, config, dump, login, pilot, pump_until, serve, until};
use eve_bot::brain::ActKind;
use eve_bot::driver::{self, BotConfig, Handle, Pace, Verdict};
use eve_bot::watch::{Interrupt, Watch};
use eve_bot::{Conn, Error, huffer, ice, mine_ladder, probe};
use eve_marshal::PyValue;
use eve_server::celestial::{Band, Universe};
use eve_server::content::Content;
use eve_server::dungeon_data::{
    self, Dungeon, ENTRY_ANOMALY, ENTRY_SIGNATURE, Entry, Object, Resource, ResourceKind, Room,
    RoomRock,
};
use eve_server::population::{self, Diffs, Row};
use eve_server::typedata::{FIXTURE, Installed, Table};
use std::cell::Cell;
use std::net::SocketAddr;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const BOT: i64 = 90_000_001;
const ALICE: i64 = 90_000_002;
const ICE_ARCHETYPE: i64 = eve_server::signal_tracker::ARCHETYPE_ICE;
/// A gas site's archetype **[V]** (`population.rs`'s own gas rows).
const GAS_ARCHETYPE: i64 = 30;
/// Invented.
const FIELD: i64 = 999_901;
const BEACON: i64 = 990_901;

/// The hulls, the harvesters, the probes, the ice and the gas.
fn types() -> String {
    // Both hulls warp fast: at the default speed the flight home alone takes
    // about 80 s, nearly all of the time `runs_from_alice` allows.
    let hull = |id: i64, group: i64| {
        format!(
            "type\t{id}\t{group}\t6\t1\t1\t20000.0\t400.0\t1200000.0\t33.0\t0\t\t\
             9=310.0;11=45.0;12=2.0;13=2.0;14=3.0;37=355.0;48=125.0;55=150000.0;70=3.1;\
             76=21000.0;101=1.0;102=2.0;192=5.0;263=420.0;265=440.0;479=600000.0;482=260.0;\
             552=100.0;564=400.0;600=30.0;1281=1.0\tFixture hull {id}\n"
        )
    };
    let harvester = |id: i64, group: i64, effect: i64| {
        format!(
            "type\t{id}\t{group}\t7\t1\t1\t5.0\t0.0\t0.0\t1.0\t{effect}\t12,16,42,{effect}\t\
             6=1.0;30=1.0;50=10.0;54=9000.0;73=60000.0;77=25.0\tFixture harvester {id}\n"
        )
    };
    let (laser, clouds) = (ice::MINING_LASER, huffer::MINING_CLOUDS);
    let (launcher, core) = (probe::CORE_LAUNCHER, probe::CORE_PROBE);
    let (launchers, probes) = (probe::GROUP_LAUNCHER, probe::GROUP_PROBE);
    [
        format!("{FIXTURE}\n"),
        hull(mine_ladder::PROCURER, 463),
        hull(huffer::VENTURE, 25),
        harvester(ice::ICE_HARVESTER_I, 464, laser.1),
        harvester(huffer::GAS_CLOUD_SCOOP_I, 737, clouds.1),
        format!("effect\t{}\t2\t0\t73\t6\t54\t0\t0\t{}\teffects.Laser\n", laser.1, laser.0),
        format!("effect\t{}\t2\t0\t73\t6\t54\t0\t0\t{}\teffects.Clouds\n", clouds.1, clouds.0),
        format!(
            "type\t{launcher}\t{launchers}\t7\t1\t1\t5.0\t0.8\t0.0\t1.0\t0\t12,16\t30=1.0;50=10.0;604={probes}.0\tFixture launcher\n\
             type\t{core}\t{probes}\t8\t1\t1\t0.1\t0.0\t1.0\t1.0\t0\t\t281=3600000.0;1370=0.5;1371=50.0;1373={}\tFixture probe\n",
            probe::RANGE_FACTOR
        ),
        format!(
            "type\t{}\t{}\t25\t1\t100\t100.0\t0.0\t4000.0\t1.0\t0\t\t1980=0.75;1981=600.0;2727=5000.0\tFixture ice\n\
             type\t{}\t{}\t2\t1\t1\t2.5\t0.0\t0.0\t100.0\t0\t\t1980=0.75;1981=600.0\tFixture gas\n",
            ice::ICE_TYPES[0],
            ice::GROUP_ICE,
            huffer::GAS_TYPES[0],
            huffer::GROUP_GAS
        ),
    ]
    .concat()
}

/// A server whose home system holds one site of `rock`.
fn start(archetype: i64, entry: Entry, kind: ResourceKind, rock: i64) -> SocketAddr {
    let object = |id, type_id, x: f64, radius| Object {
        room: 1,
        id,
        type_id,
        pos: [x, 0.0, 0.0],
        radius,
        ..Object::default()
    };
    let (entry_type, anchor) = match entry {
        Entry::Anomaly => (ENTRY_ANOMALY, BEACON),
        Entry::Signature => (ENTRY_SIGNATURE, ENTRY_SIGNATURE),
    };
    let field = Dungeon {
        id: FIELD,
        archetype,
        difficulty: Some(2),
        entry_type: Some(entry_type),
        name_id: Some(FIELD + 1),
        entry_object: Some(1),
        rooms: vec![Room {
            id: 1,
            ..Room::default()
        }],
        objects: vec![
            object(1, anchor, 0.0, None),
            object(2, rock, 4_000.0, Some(1_000.0)),
        ],
        room_rocks: vec![RoomRock {
            room: 1,
            type_id: rock,
            count: 1,
        }],
        resources: vec![Resource {
            kind,
            type_ids: vec![rock],
            ore_band: None,
        }],
        ..Dungeon::default()
    };
    let row = Row {
        key: "x_field".to_owned(),
        band: Band::High,
        archetypes: vec![archetype],
        entry,
        count: 1.0,
        difficulties: Diffs::Star,
        respawn_s: 600,
        ttl_s: 172_800,
        pochven: false,
    };
    let home =
        format!("{SYSTEM}\t19055001\t29055001\t\t\t0.9\t\t0\t0\t0\t0\t0\t0\t\t0\t\t\tFixture home");
    let universe = Universe::parse(
        &[home],
        &["19055001\t\t\t\t\tFixture region".to_owned()],
        &["29055001\t19055001\t\t\t\tFixture constellation".to_owned()],
    )
    .expect("the invented rows parse");
    let mut content = Content::fixture();
    content.insert("universe", universe);
    content.insert(
        "typedata",
        Installed::build(Table::parse(&types()).expect("the type rows parse")),
    );
    content.insert(
        "dungeon_data",
        dungeon_data::Table {
            dungeons: [(FIELD, field)].into(),
            ..dungeon_data::Table::default()
        },
    );
    content.insert(
        "population",
        population::Table::new(vec![row]).expect("one row"),
    );
    let mut config = config();
    config.sandbox.characters = vec![
        pilot(BOT, "Digger", 100_000_001),
        pilot(ALICE, "Alice", 100_000_002),
    ];
    config.content = Some(Arc::new(content));
    serve(config)
}

fn ice_server() -> SocketAddr {
    start(
        ICE_ARCHETYPE,
        Entry::Anomaly,
        ResourceKind::Ice,
        ice::ICE_TYPES[0],
    )
}

fn bot(addr: SocketAddr, role: eve_bot::brain::RoleRef) -> Handle {
    let mut config = BotConfig::new("Digger", addr, Pace::Fast);
    config.policy.role = role;
    config.policy.threat = true;
    config.policy.courtesy = false;
    driver::spawn(config).0
}

/// Alice in space, on the bot's grid, once the bot harvests a rock of `kind`:
/// she looks for it through the GM's `/tr` until she sees both, then waits
/// for the harvester's effect `fx` to start.
fn alice_beside(
    addr: SocketAddr,
    bot: &Handle,
    kind: fn(i64) -> bool,
    range: f64,
    fx: &str,
) -> (Conn, i64) {
    let mut alice = login(addr, "Alice");
    alice.keep_pushes();
    alice.undock().expect("Alice undocks");
    alice.enter_space(SYSTEM).expect("Alice's state");
    let mut ship = None;
    let there = pump_until(&mut alice, Duration::from_secs(240), |a| {
        let w = a.world_now();
        let at_work = w.ship_of(BOT).map(|b| b.ball_id).filter(|&s| {
            w.balls().any(|b| {
                b.type_id().is_some_and(kind)
                    && w.surface_distance(s, b.ball_id).is_some_and(|d| d < range)
            })
        });
        if at_work.is_some() {
            ship = at_work;
            return true;
        }
        if a.pump(Duration::from_secs(1)).is_ok() {
            let _ = a.call(
                "slash",
                "SlashCmd",
                vec![PyValue::Bytes(format!("/tr me {BOT}").into_bytes())],
            );
        }
        false
    });
    assert!(there, "the bot is at its rock:\n{}", dump(bot));
    let ship = ship.expect("the bot's ship");
    // `OnSpecialFX(ship, module, type, target, charge, guid, offensive, start)`.
    let works = pump_until(&mut alice, Duration::from_secs(60), |a| {
        a.take_pushes().iter().any(|(name, args)| {
            name == "OnSpecialFX"
                && args.first() == Some(&PyValue::Int(ship))
                && matches!(args.get(5), Some(PyValue::Bytes(g)) if g.as_slice() == fx.as_bytes())
                && matches!(args.get(7), Some(PyValue::Int(1) | PyValue::Bool(true)))
        })
    });
    assert!(works, "the bot's harvester runs:\n{}", dump(bot));
    (alice, ship)
}

/// The verdict of the bot's last `kind`, once it has one.
fn verdict(bot: &Handle, kind: ActKind) -> Option<Verdict> {
    let log = bot.log();
    log.iter()
        .rev()
        .find(|e| e.kind == kind)
        .map(|e| e.verdict.clone())
}

/// Locked while its script runs, the bot breaks off, docks for that reason
/// and stays connected.
fn runs_from_alice(addr: SocketAddr, bot: &Handle, kind: ActKind, rock: fn(i64) -> bool, fx: &str) {
    let (mut alice, ship) = alice_beside(addr, bot, rock, 9_000.0, fx);
    assert_eq!(verdict(bot, kind), None, "mid-script:\n{}", dump(bot));
    // The server cancels a lock begun too soon after the GM's move: again.
    let mut locked = false;
    let fled = pump_until(&mut alice, Duration::from_secs(90), |a| {
        locked = locked || a.lock_target(ship).is_ok();
        bot.log().iter().any(|e| {
            e.kind == ActKind::Dock && e.verdict == Verdict::Ok && e.what.contains("threat")
        })
    });
    assert!(locked, "Alice locked the bot:\n{}", dump(bot));
    assert!(fled, "the bot docks because of the lock:\n{}", dump(bot));
    assert!(
        matches!(verdict(bot, kind), Some(Verdict::Interrupted(w)) if w.contains("threat")),
        "the script was broken off, not failed:\n{}",
        dump(bot)
    );
    assert!(
        !bot.log().iter().any(|e| e.kind == ActKind::Lost),
        "the connection stood:\n{}",
        dump(bot)
    );
}

#[test]
fn an_ice_miner_locked_mid_harvest_warps_home_and_docks() {
    let addr = ice_server();
    let bot = bot(addr, &ice::ROLE);
    runs_from_alice(addr, &bot, ActKind::Ice, ice::is_ice, "effects.Laser");
    bot.stop();
}

#[test]
fn a_gas_huffer_locked_mid_harvest_warps_home_and_docks() {
    let addr = start(
        GAS_ARCHETYPE,
        Entry::Signature,
        ResourceKind::Gas,
        huffer::GAS_TYPES[0],
    );
    let bot = bot(addr, &huffer::ROLE);
    runs_from_alice(addr, &bot, ActKind::Huff, huffer::is_gas, "effects.Clouds");
    bot.stop();
}

/// A stop word ends the script itself: the bot closes its connection, rather
/// than have it cut.
#[test]
fn a_stop_word_ends_a_script_at_its_next_wait() {
    let addr = ice_server();
    let bot = bot(addr, &ice::ROLE);
    let _alice = alice_beside(addr, &bot, ice::is_ice, 9_000.0, "effects.Laser");
    assert_eq!(verdict(&bot, ActKind::Ice), None, "mid-script");
    bot.stop();
    assert!(
        until(Duration::from_secs(20), || verdict(&bot, ActKind::Ice)
            .is_some()),
        "the script ends:\n{}",
        dump(&bot)
    );
    assert_eq!(
        verdict(&bot, ActKind::Ice),
        Some(Verdict::Interrupted(Interrupt::Stop.to_string())),
        "{}",
        dump(&bot)
    );
}

/// Paused in the middle of its harvest, the bot breaks off, docks and parks;
/// resumed, it goes to work again.
#[test]
fn a_pause_ends_a_script_and_the_bot_docks_and_parks() {
    let addr = ice_server();
    let bot = bot(addr, &ice::ROLE);
    let _alice = alice_beside(addr, &bot, ice::is_ice, 9_000.0, "effects.Laser");
    assert_eq!(verdict(&bot, ActKind::Ice), None, "mid-script");
    bot.pause();
    assert!(
        until(Duration::from_secs(90), || bot.is_parked()),
        "it parks:\n{}",
        dump(&bot)
    );
    assert_eq!(
        verdict(&bot, ActKind::Ice),
        Some(Verdict::Interrupted(Interrupt::Paused.to_string())),
        "{}",
        dump(&bot)
    );
    bot.resume();
    assert!(
        until(Duration::from_secs(30), || !bot.is_parked()),
        "{}",
        dump(&bot)
    );
    bot.stop();
}

/// Lent to another station in the middle of its harvest, the bot breaks off
/// and takes the loan.
#[test]
fn a_lend_ends_a_script_and_is_taken_at_once() {
    const ELSEWHERE: i64 = 60_900_901;
    let addr = ice_server();
    let bot = bot(addr, &ice::ROLE);
    let _alice = alice_beside(addr, &bot, ice::is_ice, 9_000.0, "effects.Laser");
    assert_eq!(verdict(&bot, ActKind::Ice), None, "mid-script");
    bot.lend(ELSEWHERE);
    assert!(
        until(Duration::from_secs(30), || bot.leased_to()
            == Some(ELSEWHERE)),
        "the loan is taken:\n{}",
        dump(&bot)
    );
    assert!(
        matches!(verdict(&bot, ActKind::Ice), Some(Verdict::Interrupted(_))),
        "{}",
        dump(&bot)
    );
    bot.stop();
}

/// A call gets its answer whatever the watch says; the wait after it does
/// not, and neither does the next one. Taken off, the connection is as it was.
#[test]
fn a_watch_stops_waits_and_never_a_call() {
    let addr = ice_server();
    let mut c = login(addr, "Alice");
    let up = Rc::new(Cell::new(false));
    let flag = up.clone();
    let quiet = Duration::from_millis(300);
    c.set_watch(Some(
        Watch::default().flag(Interrupt::Released, move || flag.get()),
    ));
    c.pump(quiet).expect("nothing to stop for yet");
    up.set(true);
    c.hangar_items().expect("the call is answered");
    for _ in 0..2 {
        assert!(matches!(
            c.pump(quiet),
            Err(Error::Interrupted(Interrupt::Released))
        ));
    }
    // Sticky: the reason may pass, the script is over all the same.
    up.set(false);
    assert!(c.pump(quiet).is_err());
    let off = c.set_watch(None).expect("the watch that was on");
    assert_eq!(off.tripped(), Some(&Interrupt::Released));
    c.pump(quiet).expect("no watch, no interruption");
    // What stands when the watch is made is no reason to stop.
    c.set_watch(Some(Watch::default().flag(Interrupt::SessionEnd, || true)));
    c.pump(quiet).expect("known before the script began");
}
