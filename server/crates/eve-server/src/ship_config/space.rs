//! **The ship maintenance bay in space**: a hull out of the bay, and a hull
//! back into it.
//!
//! - `ship.LaunchFromContainer(locationID, itemID)` (`invItemFunctions.
//!   LaunchSMAContents`, "Launch ship") [V]: the assembled hull `itemID` in
//!   the bay of `locationID` becomes an abandoned ship ([`crate::pilotless`]),
//!   as an ejected one is: a ball and a slim with no `charID`, to be boarded.
//! - `ship.ScoopToSMA(objectID)` (`menusvc.RealScoopSMA`) [V]: an abandoned
//!   hull goes into the bay of the pilot's ship.
//!
//! The client drops both answers, so a refusal is a `UserError`. Every check
//! comes before the first change, and both decide who may from the session
//! and the item records. The hull's contents are addressed to the hull, so
//! they travel with it, and its owner does not change either way.
//!
//! The raise sites are the server's **[A]** (the client has none), with these
//! rules, each with its falsifier:
//!
//! - **[A]** a hull comes out of a bay only for its own owner, on whichever
//!   ship's bay that owner may use: the bay's pilot may not launch a guest's
//!   ship, as they may not move it ([`super::plan`]) (a live carrier pilot
//!   launching a guest's ship from the bay);
//! - **[A]** a hull is scooped by its owner, or by a pilot of the owner's
//!   player corporation or fleet, and by nobody else (a live scoop of a
//!   stranger's empty hull);
//! - **[A]** a weapons timer refuses both (a live launch under a timer).
//!
//! A hull another player's ship has locked is not scooped
//! (`CannotScoopTargetedShip`). Armour, structure and module damage go into
//! the bay and come out again as they do over a dock ([`crate::repair`]).
//!
//! Tethering is not checked: the server keeps no tether state.

use super::{BayRefusal, FLAG_SMB, GROUP_CAPSULE, notify, reach, same_corp, same_fleet};
use crate::destiny::{BallsAdded, BallsRemoved, Park};
use crate::item::{Edit, Item, Slot};
use crate::model::Character;
use crate::pilotless::{self, Abandoned};
use crate::service::{Registry, ServiceError};
use crate::space_state::{Motion, Presence};

/// A raise with no arguments.
fn refuse(key: &str) -> ServiceError {
    ServiceError::Raise(eve_proto::user_error(key, vec![]))
}

/// The pilot and where their ship is, if they may work a bay now: in space in
/// their ship, not warping, not cloaked, and with no weapons timer.
fn ready(reg: &mut Registry, actor: Option<i64>) -> Result<(Character, Presence), ServiceError> {
    let c = actor
        .and_then(|a| reg.character(a))
        .cloned()
        .ok_or_else(|| notify("No character is selected."))?;
    let me = c.character_id;
    reg.advance_character(me);
    let here = reg
        .roster()
        .get(me)
        .filter(|p| p.ship_id == c.ship_id && reg.docked_station(me).is_none())
        .copied()
        .ok_or_else(|| notify("You must be in space to do that."))?;
    if here.motion.warp_active() {
        return Err(refuse("ShipInWarp"));
    }
    if crate::cloak::is_cloaked(reg, c.ship_id) {
        return Err(refuse("CantAccessWhileCloaked"));
    }
    if crate::crimewatch::has_weapons_timer(reg, me, crate::pyutil::filetime_now()) {
        return Err(refuse("CannotEjectActiveWeaponsTimer"));
    }
    Ok((c, here))
}

fn radius(reg: &Registry, type_id: i64) -> f64 {
    f64::from(crate::destiny::hull::of_in(reg.content(), type_id).radius)
}

fn store_refused(e: impl std::fmt::Display) -> ServiceError {
    crate::outln!("[inv] a ship bay move was refused: {e}");
    notify("The server could not move that ship.")
}

/// `ship.LaunchFromContainer(locationID, itemID)`.
pub fn launch(
    reg: &mut Registry,
    actor: Option<i64>,
    location_id: i64,
    item_id: i64,
) -> Result<(), ServiceError> {
    // ---- refusals, nothing changed ----
    let (c, here) = ready(reg, actor)?;
    let me = c.character_id;
    let carrier: Item = reg
        .item(location_id)
        .cloned()
        .ok_or_else(|| refuse("ShipNotHere"))?;
    if location_id != c.ship_id {
        reg.advance_character(carrier.owner_id);
    }
    reach(reg, &c, &carrier, FLAG_SMB).map_err(|e| e.to_error())?;
    // Where the carrier flies: under its owner's key, as `reach` found it.
    let from = if location_id == c.ship_id {
        here
    } else {
        reg.roster()
            .get(carrier.owner_id)
            .copied()
            .ok_or_else(|| BayRefusal::TooFar.to_error())?
    };
    if from.motion.warp_active() {
        return Err(refuse("ShipInWarp"));
    }
    if crate::cloak::is_cloaked(reg, location_id) {
        return Err(refuse("CantAccessWhileCloaked"));
    }
    let hull = reg
        .item(item_id)
        .filter(|i| {
            i.location_id == location_id
                && i.flag_id == FLAG_SMB
                && pilotless::is_abandonable(i)
                && i.group_id != GROUP_CAPSULE
        })
        .cloned()
        .ok_or_else(|| refuse("ShipNotHere"))?;
    if hull.owner_id != me {
        return Err(BayRefusal::NoAccess.to_error());
    }

    // ---- the store ----
    let system = here.solar_system_id;
    reg.apply_items(&[Edit::Move {
        item_id,
        to: Slot::new(hull.owner_id, system, crate::combat::FLAG_IN_SPACE),
    }])
    .map_err(store_refused)?;

    // ---- the world: clear of the carrier, at rest ----
    let gap =
        radius(reg, carrier.type_id) + radius(reg, hull.type_id) + crate::drones::LAUNCH_CLEARANCE;
    // One of eight bearings by item id, so hulls launched one after another
    // do not all sit on one spot.
    let angle = std::f64::consts::TAU * item_id.rem_euclid(8) as f64 / 8.0;
    let at = from.motion.position;
    let motion = Motion::arrived(
        [at[0] + gap * angle.cos(), at[1], at[2] + gap * angle.sin()],
        [0.0; 3],
    );
    let now = crate::pyutil::filetime_now();
    let a = Abandoned {
        ship_id: item_id,
        type_id: hull.type_id,
        owner_id: hull.owner_id,
        corp_id: c.corporation_id,
        alliance_id: c.alliance_id,
        system,
        abandoned_at: now,
    };
    pilotless::abandon(reg, a, motion);

    // Damage it went into the bay with, before the gauges are read.
    crate::repair::seed(reg, item_id, hull.type_id);

    // ---- what the park is told ----
    let ball = pilotless::ball(reg, &a, &motion);
    let damage = crate::combat::damage_state(reg, item_id, now).to_pyvalue();
    let modules = vec![(item_id, crate::modules::slim_modules(reg.store(), item_id))];
    let extras = crate::slim_extra::for_slims(reg, &[item_id]);
    let to = crate::dungeon::audience(reg, system);
    let stamp = reg.next_destiny_stamp();
    if let Some(added) = BallsAdded::new(
        to,
        stamp,
        Park {
            current_time: stamp,
            balls: vec![ball],
        },
        vec![(pilotless::slim(&a), Some(damage))],
    ) {
        reg.push(added.with_modules(modules).with_extras(extras));
    }
    Ok(())
}

/// May `me` take the abandoned hull `a` into a bay?
fn may_scoop(reg: &Registry, me: i64, a: &Abandoned) -> bool {
    a.owner_id == me
        || same_fleet(reg, me, a.owner_id)
        // An NPC corporation is no tie between two pilots.
        || (same_corp(reg, me, a.owner_id)
            && reg
                .character(me)
                .is_some_and(|c| !crate::war::is_npc_corporation(c.corporation_id)))
}

/// Does a player's ship other than `own` have `ship` locked, or is it locking
/// it?
fn locked_by_a_player(reg: &Registry, ship: i64, own: i64) -> bool {
    reg.locks().targeters_of(ship).into_iter().any(|s| {
        s != own
            && reg
                .roster()
                .by_ship(s)
                .and_then(|p| reg.pilot(p.character_id))
                .is_some_and(|p| p.char_id.is_some())
    })
}

/// `ship.ScoopToSMA(objectID)`.
pub fn scoop(reg: &mut Registry, actor: Option<i64>, object_id: i64) -> Result<(), ServiceError> {
    // ---- refusals, nothing changed ----
    let (c, here) = ready(reg, actor)?;
    let me = c.character_id;
    let Some(a) = pilotless::get(reg, object_id) else {
        // A ball under another key has a pilot.
        return Err(refuse(match reg.roster().by_ship(object_id) {
            Some(_) => "ShipAlreadyHasPilot",
            None => "ShipNotHere",
        }));
    };
    let hull = reg
        .item(object_id)
        .filter(|i| pilotless::is_abandonable(i))
        .cloned()
        .ok_or_else(|| refuse("ShipNotHere"))?;
    if a.system != here.solar_system_id {
        return Err(refuse("ShipNotHere"));
    }
    if hull.group_id == GROUP_CAPSULE {
        return Err(BayRefusal::NotAShip.to_error());
    }
    if !may_scoop(reg, me, &a) {
        return Err(notify("That is not yours to scoop."));
    }
    if locked_by_a_player(reg, object_id, c.ship_id) {
        return Err(refuse("CannotScoopTargetedShip"));
    }
    if crate::item::hold_capacity_in(reg.content(), c.ship_type_id, FLAG_SMB) <= 0.0 {
        return Err(notify("Your ship has no ship maintenance bay."));
    }
    reg.advance_character(object_id);
    let there = reg
        .roster()
        .get(object_id)
        .copied()
        .ok_or_else(|| refuse("ShipNotHere"))?;
    // The range of the other scoops (`jettison::scoop_into`).
    let surface = crate::space_state::distance(here.motion.position, there.motion.position)
        - radius(reg, c.ship_type_id)
        - radius(reg, hull.type_id);
    if surface > crate::combat::LOOT_RANGE + crate::combat::LOOT_RANGE_SLACK {
        return Err(crate::fitting::Refusal::TooFar {
            maxdist: crate::combat::LOOT_RANGE,
        }
        .to_error());
    }
    // The assembled volume, which is the type's.
    crate::fitting::check_room_in_hold(
        reg.content(),
        reg.store(),
        c.ship_id,
        hull.type_id,
        1,
        FLAG_SMB,
    )
    .map_err(|r| r.to_error())?;

    // ---- the store ----
    reg.apply_items(&[Edit::Move {
        item_id: object_id,
        to: Slot::new(hull.owner_id, c.ship_id, FLAG_SMB),
    }])
    .map_err(store_refused)?;

    // The damage goes with it: the next combat tick forgets the record of a
    // ship that is out of space.
    crate::repair::stash(reg, object_id);

    // ---- the world: locks first, while the roster still finds the ball ----
    crate::targeting::left_space(
        reg,
        object_id,
        crate::targeting::Reason::Unlocked,
        crate::targeting::Delivery::WithAnswer,
    );
    pilotless::release(reg, object_id);
    let to = crate::dungeon::audience(reg, a.system);
    let stamp = reg.next_destiny_stamp();
    if let Some(gone) = BallsRemoved::new(to, stamp, vec![object_id]) {
        reg.push(gone);
    }
    Ok(())
}
