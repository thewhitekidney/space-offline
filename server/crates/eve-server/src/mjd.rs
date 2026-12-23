//! **The Micro Jump Drive** (MJD-MASS, lane note `docs/lanes/mjd-mass.md`;
//! spec `handback/r-pvp-spec/report.md` §3).
//!
//! A pilot activates the module (`dogmaIM.Activate(moduleID, 'microJumpDrive',
//! ...)`, effect 4921, category 1, duration attribute 73 -- the spool). The
//! cycle is one cycle: the client sends `repeat` 0 or 1 because of
//! `disallowRepeatingActivation` 1014, and `modules::activate` makes it one whatever
//! it sent. While it spools, the ship's signature blooms by attribute 973
//! (`BaseMicroJumpDrive`, a Python effect: `crate::dogma` applies it). At the
//! end of the cycle the ship is moved [`DISTANCE`] metres along its heading
//! and keeps its velocity and its command.
//!
//! # The field generators
//!
//! The Micro Jump Field Generators (`microJumpPortalDrive` 6208, capital
//! 12126) spool the same way. At the end the generator and the ships within
//! `mjfgRadius` (2067) of it move `mjdJumpRange` (2066) metres along **the
//! generator's** heading, each keeping its place relative to it, its velocity
//! and its command. `mjdShipJumpCap` (2832) bounds how many others go,
//! nearest first; the capital one also bounds the capitals among them
//! (`mjdCapitalShipJumpCap`, 5686), and the small one takes none. Left behind:
//! a ship in warp, under undock protection, held by a scrambler, or unable to
//! move at all. Only ships go: no drones, wrecks, containers or structures.
//! `disallowInHighSec` (1970) refuses the activation in high security.
//! A moved NPC's home moves with it, unless it is already flying home.
//!
//! **[A]**, each with what would falsify it: the radius is centre to centre (a
//! live field moving a ship whose centre is outside it); the generator is not
//! counted in the cap (live footage of one that counts itself); only ships go
//! (footage of a field that moves drones); a protected ship stays (footage of
//! one that moves a tethered ship); a ship that cannot move stays (a sieged
//! ship that is jumped); the capital cap counts inside the ship cap (more
//! ships moved than 2832); moving someone else's ship starts no aggression
//! timer (a live suspect or weapons timer after moving a stranger). This
//! server holds no structure tether, so there is nothing to refuse while it
//! spools. The capital one's scramble after the jump
//! (`mjdPostActivationScramDuration`, 5687) is **not applied**: there is no
//! timed hold that is not a module's.
//!
//! # Facts
//!
//! - **[V]** the distance is `appConst.microJumpDriveDistance = 100000`, not
//!   a module attribute (type 4383 has no attribute 2066; that is the MJFG's).
//! - **[V]** "Upon arrival, the ship maintains its direction and velocity.
//!   Warp scramblers can be used to disrupt the module" (the module text).
//! - **[V]** `effects.MicroJumpDriveJump` reads `trigger.graphicInfo` as a
//!   position **relative to the viewer's ego ball**
//!   (`GenericEffect._SpawnClientBall`: `position + GetCurrentEgoPos()`), so
//!   the push is built **per viewer**.
//! - **[V]** the keys `MicroJumpDriveSpoolupPhase`,
//!   `CantActivateMJDBecauseOfZeroVelocity` and `ModuleIsBlocked`
//!   (`findings/user-errors.tsv`).
//!
//! # What is ours, and assumed
//!
//! - **[A]** the "facing" is the velocity direction when the ship moves faster
//!   than 1 m/s, else the direction of its goto point, else +z: this server
//!   tracks no orientation. Falsifier: an MJD from a near-stop lands somewhere
//!   other than the ship's nose.
//! - **[A]** a scram that lands during the spool fails the jump **at the end
//!   of the cycle** with `ModuleIsBlocked`; it does not abort the module the
//!   moment it lands. Falsifier: a TQ module stops when the scram lands.
//! - **[A]** a ship "immobile" means maximum velocity 0, not stationary.
//!   Falsifier: TQ refuses an MJD from a full stop.
//! - **[A]** the flash is drawn at the departure point, and the pilot's own
//!   client has already moved its ball (`SetBallPosition` precedes the effect
//!   in the same stamp), so the pilot's offset is taken from the destination.
//!   Falsifier: on TQ footage the flash draws at the landing spot, or the
//!   pilot sees it 100 km away.
//! - **[A]** warp, gate jumps and docking are refused during the spool with
//!   `MicroJumpDriveSpoolupPhase`; the key is [V], the list of actions is not.
//! - **[A]** a deactivation during the spool still jumps (it schedules a stop
//!   at the cycle's end, which is the moment of the jump).

use crate::celestial::{SecurityClass, Universe};
use crate::modules::{ModuleType, Running, user_error};
use crate::movement_guard::Refusal;
use crate::service::{Registry, ServiceError};
use crate::space_state::Presence;
use eve_marshal::PyValue;

/// `microJumpDrive` **[V-data]**: the module's effect.
pub const EFFECT: i64 = crate::dogma::effect::MICRO_JUMP_DRIVE;

/// The field generators' effects **[V-data]**.
pub const FIELD: i64 = crate::dogma::effect::MICRO_JUMP_FIELD;
pub const FIELD_CAPITAL: i64 = crate::dogma::effect::MICRO_JUMP_FIELD_CAPITAL;

/// `mjdJumpRange`, `mjfgRadius`, `mjdShipJumpCap`, `mjdCapitalShipJumpCap`,
/// `disallowInHighSec`.
pub const ATTR_RANGE: i64 = 2066;
pub const ATTR_RADIUS: i64 = 2067;
pub const ATTR_SHIP_CAP: i64 = 2832;
pub const ATTR_CAPITAL_CAP: i64 = 5686;
const ATTR_NOT_IN_HIGH_SEC: i64 = 1970;

/// `appConst.microJumpDriveDistance` **[V]**, metres.
pub const DISTANCE: f64 = 100_000.0;

/// `OnSpecialFX`'s guid for the jump **[V]**.
pub const FX_JUMP: &str = "effects.MicroJumpDriveJump";

/// A ship slower than this has no heading from its velocity.
const MOVING: f64 = 1.0;

/// `MicroJumpDriveSpoolupPhase`: "You can't do that while Micro Jump Drive is
/// activating." **[V]**
pub const SPOOLING: &str = "MicroJumpDriveSpoolupPhase";

/// Whether `effect_id` is the Micro Jump Drive's or a field generator's.
pub fn is_mjd(effect_id: i64) -> bool {
    matches!(effect_id, EFFECT | FIELD | FIELD_CAPITAL)
}

/// Whether the ship has a drive or a field generator spooling now.
pub fn spooling_on(w: &Registry, ship_id: i64) -> bool {
    [EFFECT, FIELD, FIELD_CAPITAL]
        .into_iter()
        .any(|e| w.modules().effect_running_on(ship_id, e))
}

/// **The `WARP_GUARDS` / `JUMP_GUARDS` row**: nothing moves while the drive
/// spools.
pub fn spooling(w: &Registry, character_id: i64) -> Option<Refusal> {
    let ship = w.roster().get(character_id)?.ship_id;
    spooling_on(w, ship).then(|| Refusal {
        user_error: SPOOLING,
        args: Vec::new(),
    })
}

/// **The dock refusal**: `MicroJumpDriveSpoolupPhase` while the drive spools.
pub fn refuse_dock(w: &Registry, actor: Option<i64>) -> Result<(), ServiceError> {
    match actor.and_then(|a| spooling(w, a)) {
        Some(refusal) => Err(refusal.into_error()),
        None => Ok(()),
    }
}

/// **The activation check** `modules::activate` makes: an immobile ship
/// (maximum velocity 0) cannot jump (`CantActivateMJDBecauseOfZeroVelocity`,
/// no arguments), and a field generator that carries `disallowInHighSec` does
/// not start in high security (`CantInHighSecSpace`, the client's own refusal
/// for that attribute **[V]** `moduleRestrictions.py:34`).
pub fn check_activation(
    w: &Registry,
    ship_id: i64,
    module: &ModuleType,
    effect_id: i64,
) -> Result<(), ServiceError> {
    if effect_id != EFFECT
        && module
            .attribute(ATTR_NOT_IN_HIGH_SEC)
            .is_some_and(|v| v > 0.0)
        && w.roster().by_ship(ship_id).is_some_and(|p| {
            matches!(
                w.content()
                    .get::<Universe>()
                    .security_class(p.solar_system_id),
                Some(SecurityClass::High | SecurityClass::Safe)
            )
        })
    {
        return Err(user_error("CantInHighSecSpace", Vec::new()));
    }
    match crate::dogma::hull(w, ship_id) {
        Some(h) if h.max_velocity <= 0.0 => Err(user_error(
            "CantActivateMJDBecauseOfZeroVelocity",
            Vec::new(),
        )),
        _ => Ok(()),
    }
}

/// The scram check at the end of the cycle: `Some` fails the jump
/// (`ModuleIsBlocked`, the same refusal the activation makes).
pub fn blocked(w: &Registry, r: &Running, at: i64) -> Option<Refusal> {
    crate::tackle::activation_blocked(w, r.ship_id, r.type_id, at)
}

/// A refusal as the `(key, dict)` of an `OnGodmaShipEffect` stop's error.
pub fn error_of(refusal: Refusal) -> PyValue {
    // The pairs are held `(value, key)` (`pyutil::pypairs`).
    PyValue::Tuple(vec![
        crate::pyutil::bstr(refusal.user_error),
        PyValue::Dict(refusal.args),
    ])
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len.is_finite() && len > 0.0).then(|| [v[0] / len, v[1] / len, v[2] / len])
}

/// The direction the ship faces, by the **[A]** model in the module header.
pub fn facing(position: [f64; 3], velocity: [f64; 3], goto: Option<[f64; 3]>) -> [f64; 3] {
    let speed =
        (velocity[0] * velocity[0] + velocity[1] * velocity[1] + velocity[2] * velocity[2]).sqrt();
    if speed > MOVING
        && let Some(d) = unit(velocity)
    {
        return d;
    }
    goto.and_then(|p| unit([p[0] - position[0], p[1] - position[1], p[2] - position[2]]))
        .unwrap_or([0.0, 0.0, 1.0])
}

/// `OnSpecialFX(ship, module, moduleType, None, None, 'effects.MicroJumpDriveJump',
/// 0, 1, 0, -1, None, None, 0, graphicInfo)` to **one** viewer, with the
/// departure point relative to **that viewer's** ego ball.
#[derive(Debug, Clone, PartialEq)]
pub struct JumpFx {
    pub to: i64,
    pub stamp: u32,
    pub ship: i64,
    pub module_id: i64,
    pub type_id: i64,
    /// `origin - ego`, metres.
    pub offset: [f64; 3],
}

impl crate::notify::Push for JumpFx {
    fn restamp(&mut self, stamp: u32) {
        self.stamp = stamp;
    }

    fn to_push(&self) -> (&'static str, Vec<PyValue>) {
        let args = vec![
            PyValue::Int(self.ship),
            PyValue::Int(self.module_id),
            PyValue::Int(self.type_id),
            // targetID, otherTypeID.
            PyValue::None,
            PyValue::None,
            crate::pyutil::bstr(FX_JUMP),
            // isOffensive, start, active.
            PyValue::Int(0),
            PyValue::Int(1),
            PyValue::Int(0),
            // duration, repeat, startTime, timeFromStart: the signature's own
            // defaults, as `jump::JumpFx` sends them **[V]**.
            PyValue::Int(-1),
            PyValue::None,
            PyValue::None,
            PyValue::Int(0),
            // graphicInfo: a position relative to the viewer's ego ball.
            PyValue::Tuple(self.offset.iter().map(|c| PyValue::Real(*c)).collect()),
        ];
        let entry = PyValue::Tuple(vec![
            PyValue::Int(i64::from(self.stamp)),
            PyValue::Tuple(vec![
                crate::pyutil::bstr("OnSpecialFX"),
                PyValue::Tuple(args),
            ]),
        ]);
        (
            "DoDestinyUpdate",
            vec![PyValue::List(vec![entry]), PyValue::Int(0)],
        )
    }

    fn audience(&self) -> Option<Vec<i64>> {
        Some(vec![self.to])
    }

    /// Goes to the viewer if he holds the ship.
    fn grid(&self) -> crate::grid::GridRole {
        crate::grid::GridRole::Names(vec![self.ship])
    }
}

/// What a jump did, for the caller and the tests.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jumped {
    pub from: [f64; 3],
    pub to: [f64; 3],
}

/// **The jump** at the end of the spool: the drive moves its ship
/// [`DISTANCE`] along its heading, a field generator moves its ship and the
/// ships round it by its own range. Velocity and command are kept. `None`
/// when the pilot is not in space or is in a warp tunnel (nothing moves);
/// else where the pilot's ship went from and to.
///
/// The scram re-check of the jumping module is the caller's ([`blocked`]): it
/// also needs the stop's error.
pub fn jump(w: &mut Registry, clock: bool, r: &Running) -> Option<Jumped> {
    let here = w.roster().get(r.character_id).copied()?;
    if here.ship_id != r.ship_id {
        return None;
    }
    let field = r.effect.effect_id != EFFECT;
    if field {
        // Every ship read at one instant.
        w.advance_system(here.solar_system_id);
    } else {
        w.advance_character(r.character_id);
    }
    let p = w.roster().get(r.character_id).copied()?;
    if p.motion.warp_active() {
        return None;
    }
    let goto = match p.motion.mode {
        crate::destiny::Mode::Goto(point) => Some(point),
        _ => None,
    };
    let dir = facing(p.motion.position, p.motion.velocity, goto);
    let range = if field {
        module_value(w, r, ATTR_RANGE)
    } else {
        DISTANCE
    };
    let offset = [dir[0] * range, dir[1] * range, dir[2] * range];
    let from = p.motion.position;
    let mut ships = vec![Mover {
        key: r.character_id,
        ship: r.ship_id,
        from,
    }];
    if field {
        ships.extend(neighbours(w, r, &p, r.next_boundary()));
    }
    relocate(w, clock, r, p.solar_system_id, &ships, offset);
    Some(Jumped {
        from,
        to: add(from, offset),
    })
}

/// A ship about to be moved: its roster key, ball and place.
#[derive(Debug, Clone, Copy)]
struct Mover {
    key: i64,
    ship: i64,
    from: [f64; 3],
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// A generator attribute as its ship's sheet has it, else its type's, else 0.
fn module_value(w: &Registry, r: &Running, attribute: i64) -> f64 {
    crate::dogma::module_attribute(w, r.ship_id, r.module_id, attribute)
        .or_else(|| crate::typedata::attribute_in(w.content(), r.type_id, attribute))
        .unwrap_or(0.0)
}

/// The ship type of a roster entry: `None` for one that is no ship.
fn ship_type_of(w: &Registry, p: &Presence) -> Option<i64> {
    if let Some(npc) = w.npcs().get(p.character_id) {
        return Some(npc.kind.type_id);
    }
    w.item(p.ship_id)
        .filter(|i| i.category_id == crate::typedata::CATEGORY_SHIP)
        .map(|i| i.type_id)
}

/// Whether the ship has no speed at all (a siege mode, a sentry).
fn immobile(w: &Registry, ship_id: i64, type_id: i64) -> bool {
    crate::dogma::hull(w, ship_id)
        .or_else(|| crate::destiny::hull::find_in(w.content(), type_id).copied())
        .is_some_and(|h| h.max_velocity <= 0.0)
}

/// `entityOverviewShipGroupID`: the ship class an NPC type stands for.
const ATTR_ENTITY_SHIP_GROUP: i64 = 1766;

/// Whether a ship type is a capital: a ship by its group, an NPC (an entity
/// type, whose group is its faction's) by the ship class it names.
fn is_capital(w: &Registry, type_id: i64) -> bool {
    crate::typedata::is_capital_hull_in(w.content(), type_id)
        || crate::typedata::attribute_in(w.content(), type_id, ATTR_ENTITY_SHIP_GROUP)
            .is_some_and(|g| crate::typedata::is_capital_group(g as i64))
}

/// **The ships a field takes with it**, nearest first, chosen before anything
/// moves. The module header has the rules.
fn neighbours(w: &Registry, r: &Running, generator: &Presence, at: i64) -> Vec<Mover> {
    let origin = generator.motion.position;
    let radius = module_value(w, r, ATTR_RADIUS);
    let cap = module_value(w, r, ATTR_SHIP_CAP).max(0.0) as usize;
    let mut capitals_left = if r.effect.effect_id == FIELD_CAPITAL {
        module_value(w, r, ATTR_CAPITAL_CAP).max(0.0) as usize
    } else {
        0
    };
    let mut near: Vec<(f64, Mover, bool)> = w
        .roster()
        .ids_in(generator.solar_system_id)
        .filter(|id| *id != r.character_id)
        .filter_map(|id| {
            let p = w.roster().get(id)?;
            let gap = crate::space_state::distance(origin, p.motion.position);
            if gap > radius || p.ship_id == r.ship_id || p.motion.warp_active() {
                return None;
            }
            let type_id = ship_type_of(w, p)?;
            if crate::invuln::ship_protected(w, p.ship_id, at)
                || crate::tackle::drive_blocked(w, p.ship_id, at)
                || immobile(w, p.ship_id, type_id)
            {
                return None;
            }
            let mover = Mover {
                key: id,
                ship: p.ship_id,
                from: p.motion.position,
            };
            let capital = is_capital(w, type_id);
            Some((gap, mover, capital))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.key.cmp(&b.1.key)));
    near.into_iter()
        .filter(|(_, _, capital)| {
            if !*capital {
                return true;
            }
            let room = capitals_left > 0;
            capitals_left = capitals_left.saturating_sub(1);
            room
        })
        .map(|(_, m, _)| m)
        .take(cap)
        .collect()
}

/// **A landed ship's late arrival batch is off** once it is moved: the
/// observers' `SetBallPosition` + `SetBallVelocity 0` + `Stop` is booked to
/// run late on purpose, and would put the ship back where it landed. A ship
/// that has a warp ordered keeps its own.
fn drop_warp_settles(w: &mut Registry, ships: &[Mover]) {
    let landed: Vec<i64> = ships
        .iter()
        .filter(|m| {
            w.roster()
                .get(m.key)
                .is_some_and(|p| !p.motion.warp_commanded())
        })
        .map(|m| m.ship)
        .collect();
    w.cancel_scheduled(|p| {
        landed
            .iter()
            .any(|&ship| crate::service::space::is_warp_settle(p, ship))
    });
}

/// Whether `viewer`, whose ship is at `ego`, is shown the flash of `m`'s
/// jump: the client holds the ball, or the arrival is on its grid. A client
/// whose park is not modelled is judged by distance alone.
fn sees_jump(w: &Registry, viewer: i64, ego: [f64; 3], m: &Mover, to: [f64; 3]) -> bool {
    if m.key == viewer || crate::grid::on_grid(ego, to, false) {
        return true;
    }
    match w.ext::<crate::grid::Parks>().of(viewer) {
        Some(park) => park.contains(&m.ship),
        None => crate::grid::on_grid(ego, m.from, false),
    }
}

/// Put every ship of `ships` `offset` from where it is: one `SetBallPosition`
/// each in one stamp, then each viewer's flashes, then the grids.
fn relocate(
    w: &mut Registry,
    clock: bool,
    r: &Running,
    system: i64,
    ships: &[Mover],
    offset: [f64; 3],
) {
    let actions: Vec<crate::destiny::Action> = ships
        .iter()
        .map(|m| crate::destiny::Action::SetBallPosition {
            ball: m.ship,
            point: add(m.from, offset),
        })
        .collect();
    drop_warp_settles(w, ships);
    for (m, action) in ships.iter().zip(&actions) {
        if let Some(pr) = w.roster_mut().get_mut(m.key) {
            pr.motion.after(*action);
            // A ship still aligning warps from where it now is.
            if let crate::destiny::Mode::Warp {
                goto,
                total_distance,
                ..
            } = &mut pr.motion.mode
            {
                *total_distance = crate::space_state::distance(pr.motion.position, *goto);
            }
        }
        // An NPC's leash is measured from its home: it goes along, or the
        // rat would turn back at once. One already flying home keeps the
        // place it is flying to.
        w.npcs_mut().shift_home(m.key, offset);
    }
    let mut audience = vec![r.character_id];
    audience.extend(w.roster().others_in_system(system, r.character_id));
    audience.retain(|id| w.character(*id).is_some());
    let stamp = w.next_destiny_stamp();
    // One stamp: the positions first, then each viewer's flashes. No
    // `SetBallVelocity`: velocities are kept.
    if let Some(update) = crate::destiny::ActionUpdate::new(audience.clone(), stamp, actions) {
        emit(w, clock, update);
    }
    for viewer in audience {
        // The viewer's ego position now. A moved viewer's ball has moved.
        let ego = match ships.iter().find(|m| m.key == viewer) {
            Some(m) => add(m.from, offset),
            None => {
                w.advance_character(viewer);
                w.roster()
                    .get(viewer)
                    .map_or([0.0; 3], |v| v.motion.position)
            }
        };
        for m in ships {
            if !sees_jump(w, viewer, ego, m, add(m.from, offset)) {
                continue;
            }
            emit(
                w,
                clock,
                JumpFx {
                    to: viewer,
                    stamp,
                    ship: m.ship,
                    module_id: r.module_id,
                    type_id: r.type_id,
                    offset: [m.from[0] - ego[0], m.from[1] - ego[1], m.from[2] - ego[2]],
                },
            );
        }
    }
    crate::grid::reconcile_in(w, system);
}

/// `w.push` with the answer, `w.schedule` on the clock.
fn emit(w: &mut Registry, clock: bool, push: impl crate::notify::Push + 'static) {
    if clock {
        w.schedule(std::time::Duration::ZERO, push);
    } else {
        w.push(push);
    }
}

#[cfg(test)]
mod tests;
