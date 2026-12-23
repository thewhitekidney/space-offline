//! Maintenance bots and salvage drones, and letting drones go and taking
//! them back (`entity.CmdSalvage`, `CmdAbandonDrone`,
//! `CmdReconnectToDrones`).
//!
//! Both kinds fly as combat drones do (`super::decide`); what differs is
//! what one cycle does. Nothing here lasts beyond the drone's order: an
//! order whose target is gone, or whose pilot has left the drone's ship, is
//! dropped by the next tick.

use super::*;
use crate::salvage::Worked;

/// `appConst.MAX_DRONE_RECONNECTS` **[V]**: the most the client asks for.
const MAX_RECONNECTS: usize = 25;

/// Whether the drone's owner is still in the ship it flies for. A pilot who
/// ejected or woke in a capsule gets nothing from a drone left behind.
fn aboard(w: &Registry, d: &Drone) -> bool {
    w.character(d.owner_id)
        .is_some_and(|c| c.ship_id == d.controller_id)
}

/// Where the ball `target` is, if `d` can repair it: a pilot's ship or a
/// drone in its system, not cloaked.
pub(super) fn repair_target(w: &Registry, d: &Drone, target: i64) -> Option<[f64; 3]> {
    if target == d.id || !aboard(w, d) || crate::cloak::is_cloaked(w, target) {
        return None;
    }
    w.roster()
        .by_ship(target)
        .filter(|p| p.solar_system_id == d.solar_system_id)
        .filter(|p| w.npcs().get(p.character_id).is_none())
        .map(|p| p.motion.position)
}

/// **One repair cycle ended.** Falloff none: in range it is the whole
/// amount, times the target's remote repair resistance when the drone's type
/// names one (attribute 2138). A cycle that repaired something is an act of
/// help, as a remote repair module's is; a whole target keeps the drone on
/// station.
pub(super) fn repair_cycle(w: &mut Registry, d: &Drone, target: i64, now: BlueTime) {
    let Role::Repair(layer) = d.kind.role else {
        return;
    };
    if repair_target(w, d, target).is_none() {
        return;
    }
    let resist = crate::typedata::attribute_in(
        w.content(),
        d.kind.type_id,
        crate::remote_rep::attr::RESISTANCE_ID,
    )
    .filter(|id| *id > 0.0)
    .and_then(|id| crate::remote_rep::target_attr(w, &crate::tackle::Live, target, id as i64))
    .unwrap_or(1.0);
    let amount = d.kind.power * resist.max(0.0);
    let (healed, change) = crate::remote_rep::mend_layer(w, target, layer, amount, now);
    if healed > 0.0 {
        // The combat line before the bars, as a remote repair module's
        // (`crate::remote_rep`).
        if let Some(to) = w.roster().by_ship(target).map(|p| p.character_id) {
            let source = (d.owner_id, d.controller_id, d.kind.type_id);
            crate::remote_rep::tell_assist(w, source, to, target, Some(layer), healed);
        }
        if let Some(change) = change {
            crate::remote_rep::announce_layer(w, target, change, now);
        }
        crate::crimewatch::assistance(w, d.owner_id, target, now, now);
        crate::npc_threat::assisted(w, d.controller_id, target, healed, now);
    }
}

/// The wreck `id` in `system`, if a salvage drone can work it: a wreck (not
/// a can, not an anchorable unit) with no loot left in it.
fn workable(w: &Registry, id: i64, system: i64) -> Option<&crate::combat::Wreck> {
    let wreck = w.combat().wreck(id)?;
    let ok = wreck.solar_system_id == system
        && !crate::anchor::is_unit(w, id)
        && w.store()
            .get(id)
            .is_some_and(|i| i.group_id == crate::combat::GROUP_WRECK)
        && w.store().contents_of(id).next().is_none();
    ok.then_some(wreck)
}

/// Where the wreck `id` is, if `d` can salvage it.
pub(super) fn salvage_target(w: &Registry, d: &Drone, id: i64) -> Option<[f64; 3]> {
    if !aboard(w, d) {
        return None;
    }
    workable(w, id, d.solar_system_id).map(|wr| wr.position)
}

/// The wreck an unordered salvage drone takes next: the nearest to the ship,
/// within control range, that the pilot has loot rights to and no other of
/// their drones is working. `[A]` (falsifier: drones of the live server that
/// take other pilots' wrecks unordered).
fn pick_wreck(w: &Registry, d: &Drone) -> Option<i64> {
    let ship = position_in(w, d.controller_id, d.solar_system_id)?;
    let range = drone_skills::control_range(w, d.owner_id, d.controller_id);
    let taken: Vec<i64> = w
        .modules()
        .drones()
        .iter()
        .filter(|o| o.id != d.id && o.owner_id == d.owner_id)
        .filter_map(|o| match o.order {
            Order::Salvage { wreck, .. } => wreck,
            _ => None,
        })
        .collect();
    let mut near: Vec<(f64, i64)> = w
        .combat()
        .wrecks()
        .filter(|wr| wr.solar_system_id == d.solar_system_id)
        .map(|wr| (crate::space_state::distance(ship, wr.position), wr.wreck_id))
        .filter(|(gap, id)| *gap <= range && !taken.contains(id))
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    near.into_iter().map(|(_, id)| id).find(|id| {
        workable(w, *id, d.solar_system_id)
            .is_some_and(|wr| crate::combat::has_loot_right(w, d.owner_id, wr))
    })
}

/// Before the drone decides: an unordered salvage drone whose wreck is gone
/// (or no longer the pilot's to take) picks another, or stops looking.
pub(super) fn retarget_salvage(w: &mut Registry, d: &mut Drone) {
    let Order::Salvage { wreck, auto: true } = d.order else {
        return;
    };
    let still = wreck.is_some_and(|id| {
        workable(w, id, d.solar_system_id)
            .is_some_and(|wr| crate::combat::has_loot_right(w, d.owner_id, wr))
    });
    if still && aboard(w, d) {
        return;
    }
    let next = if aboard(w, d) { pick_wreck(w, d) } else { None };
    d.order = next.map_or(Order::Idle, |id| Order::Salvage {
        wreck: Some(id),
        auto: true,
    });
    // A new wreck is a new flight.
    d.phase = Phase::Stopped;
    if let Some(slot) = w.modules_mut().drones_mut().get_mut(d.id) {
        slot.order = d.order;
        slot.phase = d.phase;
    }
}

/// End the beam and the wreck: `next` is the order that follows.
fn finish(w: &mut Registry, id: i64, next: Order) {
    let Some(d) = w.modules().drones().get(id).copied() else {
        return;
    };
    if let Some(t) = d.firing {
        fx(w, Via::Clock, &d, t, false);
    }
    if let Some(r) = w.modules_mut().drones_mut().get_mut(id) {
        r.firing = None;
        r.order = next;
        r.phase = Phase::Stopped;
    }
}

/// **One salvage cycle ended**: the salvager module's own attempt
/// ([`crate::salvage::work_wreck`]). A hold without room for the most the
/// wreck can yield stops the drone before the roll, so nothing is lost
/// **[A]** as a mining drone stops on a full hold.
pub(super) fn salvage_cycle(w: &mut Registry, d: &Drone, wreck_id: i64, at: BlueTime) {
    let Some(live) = w.modules().drones().get(d.id).copied() else {
        return;
    };
    let Order::Salvage {
        wreck: Some(ordered),
        auto,
    } = live.order
    else {
        return;
    };
    if ordered != wreck_id || live.firing != Some(wreck_id) {
        return;
    }
    let Some(wreck) = workable(w, wreck_id, d.solar_system_id).copied() else {
        return;
    };
    // A fleet left since the drone set out takes the loot rights with it.
    if auto && !crate::combat::has_loot_right(w, d.owner_id, &wreck) {
        return;
    }
    let Some(ship_type_id) = w.character(d.owner_id).map(|c| c.ship_type_id) else {
        return;
    };
    let need = crate::salvage::room_needed(w, wreck.type_id);
    if crate::mining::cargo_free(w, d.controller_id, ship_type_id) < need {
        finish(w, d.id, Order::Idle);
        tell_state(w, Via::Clock, d.id, ENTITY_IDLE, None);
        return;
    }
    let p = crate::salvage::chance_for(w, d.owner_id, d.kind.power);
    let worked = crate::salvage::work_wreck(w, d.owner_id, d.controller_id, wreck_id, d.id, p, at);
    if worked == Worked::Failed {
        return;
    }
    if auto {
        finish(
            w,
            d.id,
            Order::Salvage {
                wreck: None,
                auto: true,
            },
        );
    } else {
        finish(w, d.id, Order::Idle);
        tell_state(w, Via::Clock, d.id, ENTITY_IDLE, None);
    }
}

/// `entity.CmdSalvage(droneIDs, targetID)` (`droneFunctions.Salvage:179-184`)
/// **[V]**. The target is the active target and may be `None`: the drones
/// then pick wrecks themselves ([`pick_wreck`]). A named wreck may be
/// anybody's; the salvager's theft rule applies.
pub(super) fn salvage(
    w: &mut Registry,
    actor: Option<i64>,
    ids: &[i64],
    target: Option<i64>,
) -> PyValue {
    let Some(actor) = actor else {
        return errors(
            ids.iter()
                .map(|id| (*id, refusal_text("No character.")))
                .collect(),
        );
    };
    w.advance_character(actor);
    let ship = w.roster().get(actor).copied();
    let mut refused = Vec::new();
    for &id in ids {
        let d = match commandable(w, actor, id) {
            Ok(d) => d,
            Err(e) => {
                refused.push((id, e));
                continue;
            }
        };
        if d.kind.role != Role::Salvage {
            refused.push((id, refusal_text("That drone cannot salvage.")));
            continue;
        }
        let Some(s) = ship.filter(|s| s.solar_system_id == d.solar_system_id) else {
            refused.push((id, refusal_text("Your drones can only salvage in space.")));
            continue;
        };
        if let Some(t) = target {
            let Some(at) = salvage_target(w, &d, t) else {
                refused.push((
                    id,
                    refusal_text("Your drones can only salvage empty wrecks."),
                ));
                continue;
            };
            if crate::space_state::distance(s.motion.position, at)
                > drone_skills::control_range(w, actor, d.controller_id)
            {
                refused.push((
                    id,
                    refusal_text("That wreck is beyond your drone control range."),
                ));
                continue;
            }
        }
        let order = Order::Salvage {
            wreck: target,
            auto: target.is_none(),
        };
        // The same order again keeps its cycle.
        if d.order == order
            || (target.is_none() && matches!(d.order, Order::Salvage { auto: true, .. }))
        {
            continue;
        }
        if let Some(t) = d.firing.filter(|t| Some(*t) != target) {
            fx(w, Via::Answer, &d, t, false);
            if let Some(r) = w.modules_mut().drones_mut().get_mut(id) {
                r.firing = None;
            }
        }
        if let Some(r) = w.modules_mut().drones_mut().get_mut(id) {
            r.order = order;
            r.phase = Phase::Stopped;
            r.escort = None;
        }
        tell_escort(w, Via::Answer, id);
        tell_state(w, Via::Answer, id, ENTITY_SALVAGING, target);
    }
    errors(refused)
}

/// `entity.CmdAbandonDrone(droneIDs)` (`droneFunctions.AbandonDrone:223`)
/// **[V]**: the drone stops where it is, stays the pilot's, and leaves their
/// drone list.
pub(super) fn let_go(w: &mut Registry, actor: Option<i64>, ids: &[i64]) -> PyValue {
    let Some(actor) = actor else {
        return errors(
            ids.iter()
                .map(|id| (*id, refusal_text("No character.")))
                .collect(),
        );
    };
    let mut refused = Vec::new();
    for &id in ids {
        let d = match commandable(w, actor, id) {
            Ok(d) => d,
            Err(e) => {
                refused.push((id, e));
                continue;
            }
        };
        w.advance_system(d.solar_system_id);
        if let Some(t) = d.firing {
            fx(w, Via::Answer, &d, t, false);
        }
        if let Some(r) = w.modules_mut().drones_mut().get_mut(id) {
            r.firing = None;
            r.order = Order::Idle;
            r.phase = Phase::Stopped;
            r.escort = None;
            r.abandoned = true;
            r.lost_since = None;
            r.activity = ENTITY_IDLE;
            r.activity_target = None;
        }
        tell_escort(w, Via::Answer, id);
        let stop = Action::Stop { ball: id };
        if let Some(p) = w.roster_mut().get_mut(id) {
            p.motion.after(stop);
        }
        let to = audience(w, d.solar_system_id);
        let stamp = w.next_destiny_stamp();
        if let Some(update) = destiny::ActionUpdate::new(to, stamp, vec![stop]) {
            send(w, Via::Answer, update);
        }
        send(
            w,
            Via::Answer,
            StateChange {
                to: vec![actor],
                row: DroneRow::gone(id, d.kind.type_id),
            },
        );
    }
    errors(refused)
}

/// `entity.CmdReconnectToDrones(droneIDs)`
/// (`droneFunctions._ReconnectToDroneCandidates:269-272`) **[V]**: take back
/// the pilot's drones that nobody controls (abandoned, or left by a ship
/// they are no longer in). The answer is `{errStr: args}` and `{}` is
/// success. A drone that is out of control range or does not fit the Drones
/// skill and the hull's bandwidth is skipped without a word `[A]` (falsifier:
/// the client's own error text for a partial reconnect).
pub(super) fn reconnect(w: &mut Registry, actor: Option<i64>, ids: &[i64]) -> PyValue {
    let done = PyValue::Dict(Vec::new());
    let Some(c) = actor.and_then(|a| w.character(a)).cloned() else {
        return done;
    };
    let owner = c.character_id;
    w.advance_character(owner);
    let Some(here) = w
        .roster()
        .get(owner)
        .copied()
        .filter(|p| p.ship_id == c.ship_id)
    else {
        return done;
    };
    let ship_id = c.ship_id;
    let bandwidth = drone_skills::bay_of(w, ship_id).map_or(0.0, |b| b.bandwidth);
    let limit = max_active(w, owner);
    let range = drone_skills::control_range(w, owner, ship_id);
    for &id in ids.iter().take(MAX_RECONNECTS) {
        let Some(d) = w.modules().drones().get(id).copied() else {
            continue;
        };
        if d.owner_id != owner
            || d.solar_system_id != here.solar_system_id
            || !(d.abandoned || d.controller_id != ship_id)
            || drone_skills::missing_skill(w, owner, d.kind.type_id).is_some()
            || no_room_for(w, ship_id, &d.kind, limit, bandwidth).is_some()
            || !w.roster().get(id).is_some_and(|p| {
                crate::space_state::distance(here.motion.position, p.motion.position) <= range
            })
        {
            continue;
        }
        if let Some(t) = d.firing {
            fx(w, Via::Answer, &d, t, false);
        }
        let Some(r) = w.modules_mut().drones_mut().get_mut(id) else {
            continue;
        };
        r.controller_id = ship_id;
        r.abandoned = false;
        r.lost_since = None;
        r.order = Order::Idle;
        r.phase = Phase::Stopped;
        r.firing = None;
        r.escort = None;
        r.activity = ENTITY_IDLE;
        r.activity_target = None;
        let row = r.row(owner);
        tell_escort(w, Via::Answer, id);
        send(
            w,
            Via::Answer,
            StateChange {
                to: vec![owner],
                row,
            },
        );
    }
    // With this ship's bonuses, not the last one's.
    restat(w, ship_id);
    done
}
