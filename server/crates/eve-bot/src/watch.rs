//! **What a script stops for** (the interrupt seam). A blocking script (an ice
//! trip, a gas dive, a haul over the gates) flies the bot for minutes on its
//! own, with the driver's turn loop waiting behind it. A person flying the same
//! trip still sees a lock land on the ship, hears the fleet's boss and knows
//! when the evening is over. [`Watch`] is that part of the pilot: the driver
//! puts one on the [`Conn`](crate::Conn) for the length of a script
//! ([`crate::Conn::set_watch`]) and takes it back afterwards.
//!
//! - It is asked only by [`crate::Conn::pump`], the read a script waits on
//!   between two actions. A call that awaits its reply, and the evidence after
//!   it (a session change), are never cut short, so an interrupted script has
//!   no half-made call behind it.
//! - What it finds ends the script with [`crate::Error::Interrupted`]: not a
//!   lost connection and not a refusal, a fact the driver acts on (flee, obey,
//!   log off).
//! - **Once tripped it stays tripped**: a script that swallows one error gets
//!   the same answer at its next wait.
//! - A flag that is up already when the watch is made is left out
//!   ([`Watch::flag`]): the bot flying home *because* its session is over is
//!   not stopped again for that.
//!
//! The rules for who is a foe are the driver's own ([`threat::Judge`],
//! [`threat::foes`]), and so is the time a pilot takes to notice
//! ([`crate::react`]). An NPC is never a foe here: rats are the business of
//! the script that flies among them.

use crate::brain::{FleetView, RoleRef};
use crate::fleet_orders::{self, Heard};
use crate::park::World;
use crate::react;
use crate::session::SessionView;
use crate::threat::{self, Cause, Foe, Judge};
use eve_marshal::PyValue;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// How long a quiet [`crate::Conn::pump`] may go without asking the watch
/// **[A]**: well under the fastest reaction ([`react::LO`]). Falsified by a bot
/// whose reaction in a script is measurably slower than outside one.
pub const EVERY: Duration = Duration::from_millis(200);

/// Why a script was stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Interrupt {
    /// Pilots who are locking or shooting this ship, or uncloaked beside it,
    /// or shooting a mate on its grid.
    Attacked(Vec<Foe>),
    /// The bot was told to stop, or its run is over.
    Stop,
    /// The session's window closed.
    SessionEnd,
    /// The bubble released the bot.
    Released,
    /// A GM paused it.
    Paused,
    /// More bots are online than the budget allows, and it is this one's turn
    /// to log off.
    Budget,
    /// An order to follow at once: the fleet boss's, or a GM's.
    Order(&'static str),
}

impl std::fmt::Display for Interrupt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Interrupt::Attacked(foes) => {
                let worst = foes.iter().map(|x| x.cause).max().unwrap_or(Cause::Mate);
                write!(f, "threat: {} by {} pilot(s)", worst.word(), foes.len())
            }
            Interrupt::Stop => write!(f, "told to stop"),
            Interrupt::SessionEnd => write!(f, "the session is over"),
            Interrupt::Released => write!(f, "released by the bubble"),
            Interrupt::Paused => write!(f, "paused by a GM"),
            Interrupt::Budget => write!(f, "over the online budget"),
            Interrupt::Order(what) => write!(f, "{what}"),
        }
    }
}

/// The pilot's eye for other pilots, as [`crate::driver`] keeps it outside a
/// script: guns and locks on this ship, and ships that uncloaked.
pub struct Guard {
    pub judge: Judge,
    /// `shooter ship -> (target, when last heard)`.
    pub fire: BTreeMap<i64, (i64, Instant)>,
    pub decloaked: BTreeMap<i64, Instant>,
    /// Ships with a lock on this one.
    pub lockers: BTreeSet<i64>,
    /// `(the bot's seed, its Diligence)` for [`react::think`]; `None` reacts
    /// at once (a policy with the reaction jitter off).
    pub think: Option<(u64, f64)>,
    pub rng: u64,
    /// The least [`Cause`] that stops the script.
    from: Cause,
    /// Ships whose fire on this one is known already and stops nothing, and
    /// when each was last heard.
    known: BTreeMap<i64, Instant>,
    seen: react::State,
}

impl Guard {
    pub fn new(judge: Judge, think: Option<(u64, f64)>, rng: u64) -> Guard {
        Guard {
            judge,
            fire: BTreeMap::new(),
            decloaked: BTreeMap::new(),
            lockers: BTreeSet::new(),
            think,
            rng: rng | 1,
            from: Cause::Mate,
            known: BTreeMap::new(),
            seen: react::State::default(),
        }
    }

    /// **A fighter's eye, in flight**: only a gun or a hold on its own ship
    /// stops it, whoever the shooter is to it, and not one that was on `ship`
    /// at `now`, when it chose to fly on, until that one falls silent.
    pub fn fighter(mut self, ship: Option<i64>, now: Instant) -> Guard {
        self.from = Cause::Shot;
        self.judge.relations = None;
        self.judge.bots.clear();
        self.known = std::mem::take(&mut self.fire)
            .into_iter()
            .filter(|&(_, (target, at))| Some(target) == ship && fresh(at, now))
            .map(|(shooter, (_, at))| (shooter, at))
            .collect();
        self
    }

    fn on_push(&mut self, event: &str, args: &[PyValue], ship: Option<i64>, now: Instant) {
        match event {
            "OnTarget" => threat::note_lock(&mut self.lockers, args),
            "OnSpecialFX" => match threat::read_fx(args, ship) {
                Some(threat::Fx::Uncloak(s)) => {
                    self.decloaked.insert(s, now);
                }
                Some(threat::Fx::Fire { shooter, target }) => match self.known.get_mut(&shooter) {
                    Some(at) if fresh(*at, now) => *at = now,
                    _ => {
                        self.fire.insert(shooter, (target, now));
                    }
                },
                Some(threat::Fx::Ceased(s)) => {
                    self.fire.remove(&s);
                    self.known.remove(&s);
                }
                None => {}
            },
            _ => threat::note_fleet(&mut self.judge.mates, event, args),
        }
    }

    /// The foes to react to now: none while there are none, or while the pilot
    /// has not taken them in yet.
    fn look(&mut self, world: &World, ship: i64, now: Instant) -> Option<Vec<Foe>> {
        if self.fire.is_empty() && self.decloaked.is_empty() && self.lockers.is_empty() {
            return None;
        }
        self.fire.retain(|_, (_, at)| fresh(*at, now));
        self.decloaked
            .retain(|_, at| now.saturating_duration_since(*at) < threat::DECLOAK_FRESH);
        let mut foes = threat::foes(
            &self.judge,
            world,
            ship,
            &threat::Signs {
                fire: &self.fire,
                decloaked: &self.decloaked,
                lockers: &self.lockers,
                wards: None,
            },
            now,
        );
        foes.retain(|f| f.cause >= self.from);
        let first = foes.iter().map(|f| f.char_id).min()?;
        if let Some((seed, diligence)) = self.think {
            let on_us = foes.iter().any(|f| f.cause >= Cause::Locked);
            let rng = &mut self.rng;
            let wait = self.seen.gate(react::Class::Threat, first, now, || {
                react::think(seed, diligence, rng, on_us)
            });
            if wait.is_some() {
                return None;
            }
        }
        Some(foes)
    }
}

/// Whether a gun last heard `at` still counts as firing.
fn fresh(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) < threat::FIRE_STALE
}

/// `up`, asked at most once `every`; "no" in between, and at the first ask.
pub fn paced(every: Duration, up: impl Fn() -> bool) -> impl Fn() -> bool {
    let next = Cell::new(crate::clock::instant() + every);
    move || {
        let now = crate::clock::instant();
        if now < next.get() {
            return false;
        }
        next.set(now + every);
        up()
    }
}

type Flag = (Interrupt, Box<dyn Fn() -> bool>);

/// The watch over one script (module header).
#[derive(Default)]
pub struct Watch {
    flags: Vec<Flag>,
    guard: Option<Guard>,
    /// The fleet and the role, for the boss's orders.
    fleet: Option<(FleetView, RoleRef)>,
    tripped: Option<Interrupt>,
}

impl Watch {
    /// Stop for `why` once `up` says so. Already up: not a reason to stop.
    pub fn flag(mut self, why: Interrupt, up: impl Fn() -> bool + 'static) -> Watch {
        if !up() {
            self.flags.push((why, Box::new(up)));
        }
        self
    }

    /// Stop for a hostile pilot.
    pub fn guard(mut self, guard: Option<Guard>) -> Watch {
        self.guard = guard;
        self
    }

    /// Stop for an order of the fleet's boss that `role` obeys.
    pub fn fleet(mut self, fleet: Option<FleetView>, role: RoleRef) -> Watch {
        self.fleet = fleet.map(|f| (f, role));
        self
    }

    /// What it stopped for, if it did.
    pub fn tripped(&self) -> Option<&Interrupt> {
        self.tripped.as_ref()
    }

    /// One push, as it is read.
    pub(crate) fn on_push(
        &mut self,
        event: &str,
        args: &[PyValue],
        session: &SessionView,
        now: Instant,
    ) {
        if let Some(g) = &mut self.guard {
            g.on_push(event, args, session.ship_id(), now);
        }
        if self.tripped.is_none()
            && let Some((fleet, role)) = self.fleet
            && let Some((heard, sender)) = fleet_orders::read(event, args, Some(fleet))
            && Some(sender) != session.char_id()
            && fleet_orders::obeys(role, &heard)
            // Docked, only these two can be carried out (`fleet_orders::act`).
            && (session.station_id().is_none()
                || matches!(heard, Heard::Travel { .. } | Heard::Hold))
        {
            self.tripped = Some(Interrupt::Order("the fleet boss's order"));
        }
    }

    /// Stop now? The same answer for good once there is one.
    pub(crate) fn check(
        &mut self,
        world: &World,
        session: &SessionView,
        now: Instant,
    ) -> Option<Interrupt> {
        if self.tripped.is_none() {
            self.tripped = self
                .flags
                .iter()
                .find(|(_, up)| up())
                .map(|(why, _)| why.clone());
        }
        if self.tripped.is_none()
            && session.station_id().is_none()
            && let (Some(g), Some(ship)) = (&mut self.guard, session.ship_id())
        {
            self.tripped = g.look(world, ship, now).map(Interrupt::Attacked);
        }
        self.tripped.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threat::tests::{ME, STARTER, grid, judge};
    use std::rc::Rc;

    const SHIP: i64 = 100_000_101;
    const OTHER: i64 = 100_000_102;
    const ALICE: i64 = 90_000_002;

    fn session(docked: bool) -> SessionView {
        let mut s = SessionView::default();
        let mut set = |k: &str, v| s.attributes.insert(k.to_owned(), v);
        set("charid", PyValue::Int(ME));
        set("shipid", PyValue::Int(SHIP));
        if docked {
            set("stationid", PyValue::Int(60_000_001));
        }
        s
    }

    fn locked() -> [PyValue; 2] {
        [crate::bstr("otheradd"), PyValue::Int(OTHER)]
    }

    #[test]
    fn a_flag_trips_once_for_good_and_never_when_it_was_up_at_the_start() {
        let up = Rc::new(Cell::new(false));
        let flag = up.clone();
        let mut w = Watch::default()
            .flag(Interrupt::SessionEnd, || true)
            .flag(Interrupt::Stop, move || flag.get());
        let (world, s, now) = (World::default(), session(false), Instant::now());
        assert_eq!(w.check(&world, &s, now), None);
        up.set(true);
        assert_eq!(w.check(&world, &s, now), Some(Interrupt::Stop));
        up.set(false);
        assert_eq!(w.check(&world, &s, now), Some(Interrupt::Stop), "sticky");
    }

    #[test]
    fn a_paced_question_is_not_asked_before_its_time() {
        let asked = Cell::new(0);
        let up = paced(Duration::from_secs(3_600), || {
            asked.set(asked.get() + 1);
            true
        });
        assert!(!up() && !up());
        let now = paced(Duration::ZERO, || {
            asked.set(asked.get() + 1);
            true
        });
        assert!(now());
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn a_lock_stops_a_script_in_space_after_the_pilots_reaction() {
        let world = grid(&[
            (SHIP, Some(ME), STARTER, 0.0),
            (OTHER, Some(ALICE), STARTER, 5_000.0),
        ]);
        let now = Instant::now();
        let hit = |think, docked, at| {
            let mut w = Watch::default().guard(Some(Guard::new(judge(STARTER), think, 7)));
            let s = session(docked);
            w.on_push("OnTarget", &locked(), &s, now);
            let first = w.check(&world, &s, now);
            (first, w.check(&world, &s, at))
        };
        let foe = Some(Interrupt::Attacked(vec![Foe {
            char_id: ALICE,
            cause: Cause::Locked,
        }]));
        assert_eq!(hit(None, false, now), (foe.clone(), foe.clone()));
        assert_eq!(hit(None, true, now), (None, None), "docked: safe");
        // A person takes a moment.
        let later = now + react::HI;
        assert_eq!(hit(Some((7, 0.5)), false, later), (None, foe));
        assert_eq!(hit(Some((7, 0.5)), false, now), (None, None));
    }

    #[test]
    fn shots_at_a_fleet_member_on_the_grid_stop_a_script_too() {
        const BOB: i64 = 90_000_003;
        const HIS: i64 = OTHER + 1;
        let world = grid(&[
            (SHIP, Some(ME), STARTER, 0.0),
            (OTHER, Some(ALICE), STARTER, 5_000.0),
            (HIS, Some(BOB), STARTER, 6_000.0),
        ]);
        let (s, now) = (session(false), Instant::now());
        let shots = [
            PyValue::Int(OTHER),
            PyValue::Int(5),
            PyValue::Int(6),
            PyValue::Int(HIS),
            PyValue::None,
            crate::bstr("effects.Laser"),
            PyValue::Int(1),
            PyValue::Int(1),
        ];
        let mut w = Watch::default().guard(Some(Guard::new(judge(STARTER), None, 7)));
        w.on_push("OnSpecialFX", &shots, &s, now);
        assert_eq!(w.check(&world, &s, now), None, "a stranger's fight");
        // He joins the fleet while the script runs.
        let member = PyValue::Dict(vec![(PyValue::Int(BOB), crate::bstr("charID"))]);
        w.on_push("OnFleetJoin", &[member], &s, now);
        assert_eq!(
            w.check(&world, &s, now),
            Some(Interrupt::Attacked(vec![Foe {
                char_id: ALICE,
                cause: Cause::Mate,
            }]))
        );
    }

    #[test]
    fn a_fighter_in_flight_stops_for_a_new_gun_on_it_and_for_nothing_less() {
        const OLD: i64 = OTHER + 1;
        const BOB: i64 = 90_000_003;
        let world = grid(&[
            (SHIP, Some(ME), STARTER, 0.0),
            (OTHER, Some(ALICE), STARTER, 5_000.0),
            (OLD, Some(BOB), STARTER, 6_000.0),
        ]);
        let (s, now) = (session(false), Instant::now());
        let shots = |by: i64| {
            [
                PyValue::Int(by),
                PyValue::Int(5),
                PyValue::Int(6),
                PyValue::Int(SHIP),
                PyValue::None,
                crate::bstr("effects.Laser"),
                PyValue::Int(1),
                PyValue::Int(1),
            ]
        };
        // The other bots of the process are no friends of a fighter they shoot.
        let mut j = judge(STARTER);
        j.bots.insert(ALICE);
        let mut g = Guard::new(j, None, 7);
        g.fire.insert(OLD, (SHIP, now));
        let mut w = Watch::default().guard(Some(g.fighter(Some(SHIP), now)));
        w.on_push("OnTarget", &locked(), &s, now);
        w.on_push("OnSpecialFX", &shots(OLD), &s, now);
        assert_eq!(w.check(&world, &s, now), None, "a lock, and an old gun");
        w.on_push("OnSpecialFX", &shots(OTHER), &s, now);
        assert_eq!(
            w.check(&world, &s, now),
            Some(Interrupt::Attacked(vec![Foe {
                char_id: ALICE,
                cause: Cause::Shot,
            }]))
        );
    }

    /// Only a gun that is on the fighter's own ship as it leaves is an old one.
    #[test]
    fn a_gun_that_was_elsewhere_or_silent_is_a_new_one_to_a_fighter() {
        let world = grid(&[
            (SHIP, Some(ME), STARTER, 0.0),
            (OTHER, Some(ALICE), STARTER, 5_000.0),
        ]);
        let (s, now) = (session(false), Instant::now());
        let later = now + threat::FIRE_STALE;
        let fx = |start: i64| {
            [
                PyValue::Int(OTHER),
                PyValue::Int(5),
                PyValue::Int(6),
                PyValue::Int(SHIP),
                PyValue::None,
                crate::bstr("effects.Laser"),
                PyValue::Int(1),
                PyValue::Int(start),
            ]
        };
        for (what, target, ceased, heard, stops) in [
            ("on it all along", SHIP, false, now, false),
            ("at another ship", OTHER + 1, false, now, true),
            ("stopped, then again", SHIP, true, now, true),
            ("silent for long", SHIP, false, later, true),
        ] {
            let mut g = Guard::new(judge(STARTER), None, 7);
            g.fire.insert(OTHER, (target, now));
            let mut w = Watch::default().guard(Some(g.fighter(Some(SHIP), now)));
            if ceased {
                w.on_push("OnSpecialFX", &fx(0), &s, now);
            }
            w.on_push("OnSpecialFX", &fx(1), &s, heard);
            assert_eq!(w.check(&world, &s, heard).is_some(), stops, "{what}");
        }
        // Heard long before it left.
        let mut g = Guard::new(judge(STARTER), None, 7);
        g.fire.insert(OTHER, (SHIP, now));
        let mut w = Watch::default().guard(Some(g.fighter(Some(SHIP), later)));
        w.on_push("OnSpecialFX", &fx(1), &s, later);
        assert!(w.check(&world, &s, later).is_some());
    }

    #[test]
    fn only_the_boss_and_only_an_order_the_role_obeys_stops_it() {
        let boss = 90_000_009;
        let fleet = Some(FleetView {
            fleet_id: 1,
            boss: Some(boss),
        });
        let cast = |name: &str, sender: i64| {
            vec![
                crate::bstr(name),
                PyValue::Int(0),
                PyValue::Int(sender),
                PyValue::Int(30_990_001),
                PyValue::Int(55),
            ]
        };
        use fleet_orders::{HOLD_POSITION, WARP_TO};
        for (what, name, sender, docked, stops) in [
            ("hold", HOLD_POSITION, boss, false, true),
            ("hold, docked", HOLD_POSITION, boss, true, true),
            ("not the boss", HOLD_POSITION, ALICE, false, false),
            ("a warp a hunter follows", WARP_TO, boss, false, true),
            ("a warp, docked", WARP_TO, boss, true, false),
        ] {
            let mut w = Watch::default().fleet(fleet, &crate::hunt::ROLE);
            let s = session(docked);
            let now = Instant::now();
            w.on_push(crate::fleet::BROADCAST_EVENT, &cast(name, sender), &s, now);
            let got = w.check(&World::default(), &s, now);
            assert_eq!(matches!(got, Some(Interrupt::Order(_))), stops, "{what}");
        }
    }
}
