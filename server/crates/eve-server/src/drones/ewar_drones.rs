//! Electronic warfare drones: each drone holding its target is one more
//! source in `crate::ewar`, beside the fitted modules, so the stacking
//! penalty, the icons, the ECM roll, the capacitor drain and the aggression
//! are the modules' own.
//!
//! Nothing is stored for it: a source exists while the drone's beam is on
//! (`Drone::firing`), so a recall, a loss, a dock or a target that left ends
//! it with the drone's next tick.

use super::*;
use crate::modules::{Effect, Running};

/// Whether `d` may act on `target` at all: an electronic warfare drone needs
/// its pilot in the ship that controls it and a target that is not cloaked.
/// Any other role is not judged here.
pub(super) fn may_hold(w: &Registry, d: &Drone, target: i64) -> bool {
    !matches!(d.kind.role, Role::Ewar(_))
        || (w
            .character(d.owner_id)
            .is_some_and(|c| c.ship_id == d.controller_id)
            && !crate::cloak::is_cloaked(w, target))
}

/// Every drone holding some target now, as a running effect (the owner's,
/// from the drone's ball), by the ball it holds.
pub(crate) fn ewar_running(w: &Registry) -> BTreeMap<i64, Vec<Running>> {
    let mut by_target: BTreeMap<i64, Vec<Running>> = BTreeMap::new();
    for d in w.modules().drones().iter() {
        let (Role::Ewar(_), Some(t)) = (d.kind.role, d.firing) else {
            continue;
        };
        let (guid, is_offensive) = d.kind.role.fx();
        let period = d.kind.weapon_period().max(1);
        by_target.entry(t).or_default().push(Running {
            character_id: d.owner_id,
            ship_id: d.id,
            module_id: d.id,
            type_id: d.kind.type_id,
            effect: Effect {
                effect_id: effect_of(w, d.kind.type_id),
                name: "",
                category: crate::modules::CATEGORY_TARGET,
                guid,
                is_offensive,
                duration_attribute: d.kind.role.cycle_attribute(),
                warp_safe: None,
            },
            target_id: Some(t),
            started: d.next_shot_at - d.cycles * period,
            period,
            repeat: 1000,
            cycles: d.cycles,
            stop_at: None,
        });
    }
    by_target
}

fn effect_of(w: &Registry, type_id: i64) -> i64 {
    typedata::installed_in(w.content())
        .table()
        .get(type_id)
        .and_then(|r| r.default_effect)
        .unwrap_or(0)
}

/// What a drone source answers for `attribute`: its range as flown (with the
/// pilot's skills and the hull's bonuses), else its own roll when mutated,
/// else its type's.
pub(crate) fn ewar_attribute(w: &Registry, r: &Running, attribute: i64) -> Option<f64> {
    if attribute == crate::ewar::attr::MAX_RANGE {
        return w
            .modules()
            .drones()
            .get(r.module_id)
            .map(|d| d.kind.optimal);
    }
    crate::modules::own_attribute(w, r.module_id, r.type_id, attribute)
        .or_else(|| crate::typedata::attribute_in(w.content(), r.type_id, attribute))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drones::tests::{ALICE, ALICE_SHIP, DRONE};
    use crate::drones::utility_tests::{
        BOB, BOB_SHIP, CYCLE_MS, OPTIMAL, PERIOD, command, content_of, drone, drone_row, entity,
        list, place, world_of,
    };
    use crate::ewar::{Kind, attr as ew};
    use crate::tackle::Data;

    const WEBBER: i64 = 990_582_101;
    const NEUTER: i64 = 990_582_102;
    const PAINTER: i64 = 990_582_103;
    const DAMPER: i64 = 990_582_104;
    const DISRUPTOR: i64 = 990_582_105;
    const JAMMER: i64 = 990_582_106;
    /// A fitted web of Alice's: a module, not a drone.
    const MODULE: i64 = 990_582_900;

    const SLOW: f64 = -50.0;
    const DRAIN: f64 = 40.0;
    const NEUT_MS: i64 = 7_000;
    const NEUT_REACH: f64 = 4_000.0;
    const JAM_MS: i64 = 9_000;
    const JAM_REACH: f64 = 3_000.0;
    const JAM_LASTS_MS: i64 = 2_000;
    /// Bob's sensor strength; the jammer's is far above it, so it always
    /// jams.
    const SENSOR: f64 = 10.0;

    fn content() -> crate::content::Content {
        let rows = [
            drone_row(
                WEBBER,
                641,
                EFFECT_EWAR_WEB,
                &format!("20={SLOW}"),
                "Fixture Web Drone",
            ),
            drone_row(
                NEUTER,
                544,
                EFFECT_EWAR_NEUT,
                &format!("97={DRAIN};98={NEUT_REACH};942={NEUT_MS}.0"),
                "Fixture Neut Drone",
            ),
            drone_row(PAINTER, 639, EFFECT_EWAR_PAINT, "554=20.0", "Fixture Paint"),
            drone_row(DAMPER, 639, EFFECT_EWAR_DAMP, "309=-10.0", "Fixture Damp"),
            drone_row(
                DISRUPTOR,
                639,
                EFFECT_EWAR_TRACKING,
                "767=-10.0",
                "Fixture Disruptor",
            ),
            drone_row(
                JAMMER,
                639,
                EFFECT_EWAR_ECM,
                &format!("239=1000.0;929={JAM_MS}.0;936={JAM_REACH};2822={JAM_LASTS_MS}.0"),
                "Fixture Jammer",
            ),
        ]
        .concat();
        // A resistance of 1 is each resistance attribute's default.
        content_of(&format!(
            "{rows}attribute\t{}\t1.0\tenergyWarfareResistance\n\
             attribute\t{ECM_RESISTANCE}\t1.0\tECMResistance\n",
            ew::ENERGY_RESISTANCE
        ))
    }

    /// Bob's sensors, and the fitted web's strength.
    struct Fix {
        /// Bob's ECM resistance, if any.
        resist: Option<f64>,
    }

    const PLAIN: Fix = Fix { resist: None };
    /// `ECMResistance`.
    const ECM_RESISTANCE: i64 = 2253;

    impl Data for Fix {
        fn ship_attr(&self, _: &Registry, ship_id: i64, attribute_id: i64) -> Option<f64> {
            if ship_id != BOB_SHIP {
                return None;
            }
            match attribute_id {
                ew::SCAN_LADAR => Some(SENSOR),
                ECM_RESISTANCE => self.resist,
                _ => None,
            }
        }

        fn module_attr(&self, _: &Registry, r: &Running, attribute_id: i64) -> Option<f64> {
            (r.module_id == MODULE && attribute_id == ew::SPEED_FACTOR).then_some(SLOW)
        }

        fn type_attr(&self, w: &Registry, type_id: i64, attribute_id: i64) -> Option<f64> {
            crate::typedata::attribute_in(w.content(), type_id, attribute_id)
        }
    }

    fn world(drones: &[(i64, i64)]) -> (Registry, Vec<i64>) {
        world_of(content(), drones)
    }

    fn step(reg: &mut Registry, at: BlueTime) {
        tick(reg, at);
        crate::ewar::reconcile(reg, at, &PLAIN);
    }

    fn engage_bob(reg: &mut Registry, ids: &[i64]) {
        assert_eq!(command(reg, "CmdEngage", ids, Some(BOB_SHIP)), 0);
    }

    /// The source balls of the pushes called `name` due to Bob.
    fn icons(reg: &mut Registry, name: &str) -> Vec<i64> {
        reg.take_due(std::time::Instant::now() + Duration::from_secs(600))
            .into_iter()
            .filter_map(|p| {
                let to = p.audience();
                let (n, args) = p.to_push();
                match args.first() {
                    Some(PyValue::Int(ball)) if n == name && to == Some(vec![BOB]) => Some(*ball),
                    _ => None,
                }
            })
            .collect()
    }

    fn capacitor(reg: &mut Registry, at: BlueTime) -> f64 {
        let ty = reg.pilot(BOB).expect("Bob").ship_type_id;
        crate::modules::capacitor_at(reg, BOB_SHIP, ty, at).0
    }

    fn timer(reg: &Registry, who: i64, at: BlueTime) -> bool {
        crate::crimewatch::has_weapons_timer(reg, who, at)
    }

    #[test]
    fn each_effect_gives_its_role_cycle_and_range() {
        let c = content();
        for (id, kind, period, range) in [
            (WEBBER, Kind::Web, CYCLE_MS, OPTIMAL),
            (NEUTER, Kind::Neut, NEUT_MS, NEUT_REACH),
            (PAINTER, Kind::Paint, CYCLE_MS, OPTIMAL),
            (DAMPER, Kind::Damp, CYCLE_MS, OPTIMAL),
            (DISRUPTOR, Kind::Tracking, CYCLE_MS, OPTIMAL),
            (JAMMER, Kind::Ecm, JAM_MS, JAM_REACH),
        ] {
            let k = find_in(&c, id).expect("a drone this server flies");
            assert_eq!(k.role, Role::Ewar(kind), "{id}");
            assert_eq!((k.weapon_period_ms, k.optimal), (period, range), "{id}");
        }
    }

    #[test]
    fn a_web_drone_holds_its_target_and_is_stacked_with_a_web_module() {
        let (mut reg, ids) = world(&[(WEBBER, 1)]);
        let now = crate::pyutil::filetime_now();
        engage_bob(&mut reg, &ids);
        step(&mut reg, now);
        let one = crate::ewar::speed_factor(&reg, BOB_SHIP);
        assert!((one - (1.0 + SLOW / 100.0)).abs() < 1e-9, "{one}");
        assert_eq!(icons(&mut reg, "OnEwarStart"), [ids[0]]);
        assert!(timer(&reg, ALICE, now), "the owner gets the timer");
        assert!(!timer(&reg, ids[0], now), "not the drone");

        assert!(reg.locks_mut().add(ALICE_SHIP, BOB_SHIP));
        reg.modules_mut().insert_running(Running {
            character_id: ALICE,
            ship_id: ALICE_SHIP,
            module_id: MODULE,
            type_id: WEBBER,
            effect: Effect {
                effect_id: crate::ewar::WEB,
                name: "",
                category: crate::modules::CATEGORY_TARGET,
                guid: "",
                is_offensive: true,
                duration_attribute: ATTR_DURATION,
                warp_safe: None,
            },
            target_id: Some(BOB_SHIP),
            started: now,
            period: PERIOD,
            repeat: 1000,
            cycles: 1,
            stop_at: None,
        });
        step(&mut reg, now + 1);
        let two = crate::ewar::speed_factor(&reg, BOB_SHIP);
        assert!(two < one && two > one * one, "{two}");
    }

    #[test]
    fn a_recall_a_death_and_an_abandon_each_end_the_hold() {
        for how in [
            "CmdReturnHome",
            "CmdReturnBay",
            "CmdAbandonDrone",
            "destroyed",
        ] {
            let (mut reg, ids) = world(&[(WEBBER, 1)]);
            let now = crate::pyutil::filetime_now();
            engage_bob(&mut reg, &ids);
            step(&mut reg, now);
            let _ = icons(&mut reg, "OnEwarStart");
            if how == "destroyed" {
                destroyed(&mut reg, ids[0], vec![ALICE, BOB]);
            } else {
                entity(&mut reg, how, &[list(&ids)]);
            }
            step(&mut reg, now + 1);
            assert_eq!(icons(&mut reg, "OnEwarEnd"), [ids[0]], "{how}");
            assert_eq!(crate::ewar::speed_factor(&reg, BOB_SHIP), 1.0, "{how}");
        }
    }

    #[test]
    fn a_drone_out_of_range_or_its_owner_elsewhere_holds_nothing() {
        let (mut reg, ids) = world(&[(WEBBER, 1)]);
        let now = crate::pyutil::filetime_now();
        place(&mut reg, BOB, [2.0 * OPTIMAL, 0.0, 0.0]);
        engage_bob(&mut reg, &ids);
        step(&mut reg, now);
        assert_eq!(crate::ewar::speed_factor(&reg, BOB_SHIP), 1.0);
        assert!(!timer(&reg, ALICE, now));

        place(&mut reg, BOB, [1_000.0, 0.0, 0.0]);
        step(&mut reg, now + 1);
        assert!(crate::ewar::speed_factor(&reg, BOB_SHIP) < 1.0);
        // Alice leaves the ship that controls the drone.
        reg.modules_mut()
            .drones_mut()
            .get_mut(ids[0])
            .expect("out")
            .controller_id = ALICE_SHIP + 500;
        step(&mut reg, now + 2);
        assert_eq!(crate::ewar::speed_factor(&reg, BOB_SHIP), 1.0);
    }

    #[test]
    fn a_neut_drone_takes_capacitor_once_a_cycle_however_it_is_ordered() {
        let (mut reg, ids) = world(&[(NEUTER, 1)]);
        let now = crate::pyutil::filetime_now();
        let period = NEUT_MS * BLUE_PER_MS;
        let full = capacitor(&mut reg, now);
        engage_bob(&mut reg, &ids);
        step(&mut reg, now);
        step(&mut reg, now + 1);
        let one = full - capacitor(&mut reg, now);
        assert!((one - DRAIN).abs() < 0.01, "{one}");
        // Recalled and sent again inside the cycle: the cycle still runs out.
        entity(&mut reg, "CmdReturnHome", &[list(&ids)]);
        step(&mut reg, now + 2);
        engage_bob(&mut reg, &ids);
        step(&mut reg, now + 3);
        assert_eq!(drone(&reg, ids[0]).firing, None);
        assert!((full - capacitor(&mut reg, now) - DRAIN).abs() < 0.01);
        step(&mut reg, now + period);
        assert!((full - capacitor(&mut reg, now) - 2.0 * DRAIN).abs() < 0.01);
    }

    #[test]
    fn an_ecm_drone_jams_and_breaks_locks_once_a_cycle() {
        let (mut reg, ids) = world(&[(JAMMER, 1)]);
        let now = crate::pyutil::filetime_now();
        let period = JAM_MS * BLUE_PER_MS;
        assert!(reg.locks_mut().add(BOB_SHIP, ALICE_SHIP));
        engage_bob(&mut reg, &ids);
        step(&mut reg, now);
        assert!(reg.locks().targets_of(BOB_SHIP).is_empty());
        assert!(crate::ewar::jammed_at(&reg, BOB_SHIP, now));
        assert_eq!(icons(&mut reg, "OnJamStart"), [ids[0]]);
        assert!(reg.locks_mut().add(BOB_SHIP, ALICE_SHIP));
        step(&mut reg, now + 1);
        assert!(!reg.locks().targets_of(BOB_SHIP).is_empty(), "same cycle");
        // The jam ends before the cycle does, and is not rolled again in it.
        let over = now + JAM_LASTS_MS * BLUE_PER_MS;
        assert!(crate::ewar::jammed_at(&reg, BOB_SHIP, over - 1));
        assert!(!crate::ewar::jammed_at(&reg, BOB_SHIP, over));
        step(&mut reg, over);
        assert_eq!(icons(&mut reg, "OnEwarEnd"), [ids[0]]);
        step(&mut reg, over + 1);
        assert!(!crate::ewar::jammed_at(&reg, BOB_SHIP, over + 1));
        assert!(!reg.locks().targets_of(BOB_SHIP).is_empty(), "same cycle");
        step(&mut reg, now + period);
        assert!(reg.locks().targets_of(BOB_SHIP).is_empty(), "the next one");
    }

    #[test]
    fn a_ship_that_resists_ecm_is_not_jammed_by_a_drone() {
        let (mut reg, ids) = world(&[(JAMMER, 1)]);
        let now = crate::pyutil::filetime_now();
        assert!(reg.locks_mut().add(BOB_SHIP, ALICE_SHIP));
        engage_bob(&mut reg, &ids);
        tick(&mut reg, now);
        let immune = Fix { resist: Some(0.0) };
        crate::ewar::reconcile(&mut reg, now, &immune);
        assert!(!crate::ewar::jammed_at(&reg, BOB_SHIP, now));
        assert!(!reg.locks().targets_of(BOB_SHIP).is_empty());
    }

    #[test]
    fn a_drone_does_not_hold_its_own_ship() {
        let (mut reg, ids) = world(&[(WEBBER, 1), (DRONE, 1)]);
        assert_eq!(command(&mut reg, "CmdEngage", &ids, Some(ALICE_SHIP)), 2);
        assert_eq!(drone(&reg, ids[0]).order, Order::Idle);
        assert_eq!(drone(&reg, ids[1]).order, Order::Idle);
    }
}
