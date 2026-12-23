//! **Fleet warp: a commander's warp takes the fleet along** (SOC-C7).
//!
//! Lane note: `docs/lanes/soc-c7.md`. The client has one call for it, the
//! warp every pilot makes, with a keyword:
//!
//! - `menusvc.WarpFleet(targetID, warpRange)` (`menusvc.py:3250`) is
//!   `bp.CmdWarpToStuff('item', targetID, minRange=warpRange, fleet=True)`
//!   **[V]**; `WarpFleetToMember` is the same with `'char'` and a character
//!   id, and `movementFunctions.WarpFleetToBookmark` with `'bookmark'`
//!   **[V]**. `fleetbroadcastexports.GetWarpLocationMenu` offers the one
//!   `WarpFleet` under three labels -- fleet, wing, squad -- by
//!   `session.fleetrole` **[V]**, so the **server** decides who follows from
//!   the commander's seat **[I]**.
//!
//! So `CmdWarpToStuff` warps the caller as before, and then [`follow`] warps
//! each follower to the same target with the same `minRange`, as if each
//! had sent the call: the same resolvers, the same movement guards (a
//! scrambled member stays), the same pushes. Who follows is [`followers`],
//! pure over the fleet:
//!
//! - the boss or the fleet commander: every member; a wing commander: the
//!   wing; a squad commander: the squad; anybody else: nobody **[I]**;
//! - only members whose `memberOptOuts.acceptsFleetWarp` is on (the client's
//!   own opt-out, `evefleet/members.GetNewMemberOptOutsKeyval` **[V]**);
//! - only members in space in the commander's system ([`follow`]): a fleet
//!   warp does not cross systems or undock anybody **[A]** (falsified by a
//!   member in another system being moved);
//! - never the member being warped to (`'char'`).
//!
//! **A fleet warp to the commander himself is a regroup** [A]: the
//! commander does not move ([`is_to_self`]) and the fleet warps to him;
//! falsified by a client whose "Warp Fleet to Member" on oneself is refused or
//! moves the commander. The fleet window's own Regroup button sends
//! `beyonce.CmdFleetRegroup()` (`fleetSvc.py:914` [V]): [`regroup`], the same
//! warp, but for the members who accept regroups.
//!
//! Registration is one hunk in `service/space.rs`'s `CmdWarpToStuff` arm
//! (coordinator diff): the warp itself stays private to that module and is
//! handed in as a closure.

use crate::fleet::{Fleet, Member, consts};
use crate::service::{Registry, Request};
use eve_marshal::PyValue;

/// The keyword that makes a warp a fleet warp **[V]** (`menusvc.WarpFleet`).
pub const FLEET_KW: &str = "fleet";

/// `CmdWarpToStuff`'s subject for a character **[V]**.
const SUBJECT_CHAR: &[u8] = crate::space_state::WARP_SUBJECT_CHAR;

/// Whether the call asked for a fleet warp: a truthy `fleet=` keyword.
pub fn is_fleet_warp(req: &Request<'_>) -> bool {
    crate::service::args::as_flag_lax(crate::service::args::Args::new(req).kw(FLEET_KW))
}

/// The warp's destination as a plain id, when it is one.
fn destination(req: &Request<'_>) -> Option<i64> {
    crate::service::args::Args::new(req)
        .int(1)
        .filter(|n| *n != 0)
}

/// **A fleet warp to the commander's own character: the regroup.** The
/// commander stays where he is (module header, [A]).
pub fn is_to_self(req: &Request<'_>, subject: &[u8]) -> bool {
    is_fleet_warp(req)
        && subject == SUBJECT_CHAR
        && req.actor.is_some()
        && destination(req) == req.actor
}

/// **Who follows `commander`'s fleet warp**, by seat (module header). Pure;
/// the commander is never in the answer. Sorted by character id.
pub fn followers(fleet: &Fleet, commander: i64) -> Vec<i64> {
    led(fleet, commander, |m| m.opt_outs.accepts_fleet_warp)
}

/// The members `commander`'s seat leads who also `accept`.
fn led(fleet: &Fleet, commander: i64, accept: impl Fn(&Member) -> bool) -> Vec<i64> {
    let Some(me) = fleet.members.get(&commander) else {
        return Vec::new();
    };
    let in_scope = |m: &Member| -> bool {
        if me.is_boss() || me.role == consts::ROLE_LEADER {
            true
        } else if me.role == consts::ROLE_WING_CMDR {
            m.wing_id == me.wing_id
        } else if me.role == consts::ROLE_SQUAD_CMDR {
            m.squad_id == me.squad_id
        } else {
            false
        }
    };
    fleet
        .members
        .values()
        .filter(|m| m.char_id != commander)
        .filter(|m| accept(m))
        .filter(|m| in_scope(m))
        .map(|m| m.char_id)
        .collect()
}

/// **Warp the followers**, after the commander's own warp was accepted.
/// `warp` is `service::space::warp` for one pilot's request. Returns how
/// many followers were sent; a follower whose warp a guard refused is not
/// counted and not an error (he stays, as a scrambled pilot does).
pub fn follow(
    reg: &mut Registry,
    req: &Request<'_>,
    subject: &[u8],
    warp: impl FnMut(&mut Registry, &Request<'_>) -> Option<crate::movement_guard::Refusal>,
) -> usize {
    follow_if(reg, req, subject, is_fleet_warp(req), warp)
}

/// [`follow`] with the fleet flag given: `agentMgr.WarpToLocation` carries it
/// as its positional 3, not as a keyword (FLEET-MISSION).
pub fn follow_if(
    reg: &mut Registry,
    req: &Request<'_>,
    subject: &[u8],
    fleet: bool,
    mut warp: impl FnMut(&mut Registry, &Request<'_>) -> Option<crate::movement_guard::Refusal>,
) -> usize {
    let Some(commander) = req.actor else {
        return 0;
    };
    if !fleet {
        return 0;
    }
    let Some(fleet) = reg.fleets().fleet_of(commander) else {
        return 0;
    };
    let mut who = followers(fleet, commander);
    let Some(system) = reg.roster().get(commander).map(|p| p.solar_system_id) else {
        return 0;
    };
    if subject == SUBJECT_CHAR
        && let Some(target) = destination(req)
    {
        who.retain(|&c| c != target);
    }
    who.retain(|&c| {
        reg.roster()
            .get(c)
            .is_some_and(|p| p.solar_system_id == system)
    });
    // `fleet=` is dropped: a follower's warp is his own, and a follower who
    // is a commander does not take *his* wing along a second time.
    let kwargs: Vec<(PyValue, PyValue)> = req
        .kwargs
        .iter()
        .filter(|(_, k)| crate::pyutil::as_bytes(k) != Some(FLEET_KW.as_bytes()))
        .cloned()
        .collect();
    let mut sent = 0;
    for member in who {
        let one = Request {
            service: req.service,
            method: req.method,
            args: req.args,
            kwargs: &kwargs,
            bind_params: None,
            actor: Some(member),
        };
        if warp(reg, &one).is_none() {
            sent += 1;
        }
    }
    sent
}

/// **`CmdFleetRegroup()`**: every member the caller's seat leads, who accepts
/// regroups and is in space in his system, warps to him; he stays. Only a
/// fleet, wing or squad commander may call it: the client offers it to those
/// roles alone (`fleetwindow`, `eveCommands.CmdFleetGroup`) [V]. A member
/// already in warp is left to finish it, so a repeated call moves nobody
/// twice. `warp` is
/// `service::space::warp` to a character, for one pilot's request. Returns
/// how many were sent.
pub fn regroup(
    reg: &mut Registry,
    req: &Request<'_>,
    mut warp: impl FnMut(
        &mut Registry,
        &Request<'_>,
        &PyValue,
    ) -> Option<crate::movement_guard::Refusal>,
) -> usize {
    let Some(commander) = req.actor else {
        return 0;
    };
    let Some(system) = reg.roster().get(commander).map(|p| p.solar_system_id) else {
        return 0;
    };
    let Some(fleet) = reg.fleets().fleet_of(commander) else {
        return 0;
    };
    let commands = fleet
        .members
        .get(&commander)
        .is_some_and(|me| consts::CMDR_ROLES.contains(&me.role));
    if !commands {
        return 0;
    }
    let mut who = led(fleet, commander, |m| m.opt_outs.accepts_fleet_regroups);
    who.retain(|&c| {
        // A warp that has ended is settled before it is asked about.
        reg.advance_character(c);
        reg.roster()
            .get(c)
            .is_some_and(|p| p.solar_system_id == system && !p.motion.warp_active())
    });
    let to = PyValue::Int(commander);
    who.into_iter()
        .filter(|&member| {
            let one = Request {
                actor: Some(member),
                bind_params: None,
                ..req.clone()
            };
            warp(reg, &one, &to).is_none()
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fleet::Fleets;

    const BOSS: i64 = 1_980_001;
    const ANN: i64 = 1_980_002;
    const BEN: i64 = 1_980_003;
    const CAT: i64 = 1_980_004;
    const SHIP: i64 = 670;

    /// A fleet of four: the boss and three members in the default squad.
    fn fleet() -> (Fleets, i64) {
        let mut f = Fleets::new(1);
        let id = f.create(BOSS).expect("created");
        f.init(BOSS, id, Some(SHIP), None, None).expect("init");
        for who in [ANN, BEN, CAT] {
            f.invite(BOSS, id, who, None, None, None).expect("invited");
            f.accept_invite(who, id, Some(SHIP), None, None)
                .expect("accepted");
        }
        (f, id)
    }

    #[test]
    fn the_boss_takes_every_member_and_a_member_takes_nobody() {
        let (f, id) = fleet();
        let fleet = f.fleet(id).expect("a fleet");
        assert_eq!(followers(fleet, BOSS), vec![ANN, BEN, CAT]);
        assert!(
            followers(fleet, ANN).is_empty(),
            "a plain member commands nobody"
        );
        assert!(followers(fleet, 9).is_empty(), "nor does a stranger");
    }

    #[test]
    fn a_member_who_opted_out_of_fleet_warp_stays() {
        let (mut f, id) = fleet();
        f.set_opt_out(BEN, id, "SetTakesFleetWarp", false)
            .expect("opted out");
        let fleet = f.fleet(id).expect("a fleet");
        assert_eq!(followers(fleet, BOSS), vec![ANN, CAT]);
    }

    /// `CmdFleetRegroup`: the members who accept regroups and are here warp to
    /// the caller, each as himself; the caller and the others stay.
    #[test]
    fn a_regroup_calls_the_members_who_are_here_and_accept_it() {
        use crate::model::{Character, SandboxConfig};
        use crate::space_state::{Motion, Presence};
        let pilots = [(BOSS, 1), (ANN, 1), (BEN, 1), (CAT, 2)];
        let mut reg = Registry::new(SandboxConfig {
            characters: pilots
                .iter()
                .map(|&(id, _)| Character {
                    character_id: id,
                    ship_id: id + 1_000,
                    ..Character::default()
                })
                .collect(),
            ..SandboxConfig::default()
        });
        for (id, system) in pilots {
            reg.roster_mut().arrive(Presence::arriving(
                id,
                id + 1_000,
                system,
                Motion::arrived([0.0; 3], [0.0; 3]),
            ));
        }
        let (mut fleets, id) = fleet();
        // Opted out of fleet warps: that is another box, Ann still regroups.
        fleets
            .set_opt_out(ANN, id, "SetTakesFleetWarp", false)
            .expect("set");
        fleets
            .set_opt_out(BEN, id, "SetAcceptsRegroupValue", false)
            .expect("set");
        *reg.fleets_mut() = fleets;
        let mut run = |caller: i64| {
            let mut sent = Vec::new();
            let r = Request {
                service: "beyonce",
                method: "CmdFleetRegroup",
                args: &[],
                kwargs: &[],
                bind_params: None,
                actor: Some(caller),
            };
            regroup(&mut reg, &r, |_, one, to| {
                sent.push((one.actor, to.clone()));
                None
            });
            sent
        };
        assert_eq!(run(BOSS), vec![(Some(ANN), PyValue::Int(BOSS))]);
        assert!(run(ANN).is_empty(), "a plain member calls nobody");
        assert!(run(9).is_empty(), "nor does a stranger");

        let ann = reg.roster_mut().get_mut(ANN).expect("in space");
        ann.motion.mode = crate::destiny::Mode::Warp {
            goto: [1.0e9, 0.0, 0.0],
            effect_stamp: crate::destiny::tick() as i32,
            total_distance: 1.0e9,
            stop_distance: 0.0,
            warp_factor: 4_000,
        };
        let r = Request {
            service: "beyonce",
            method: "CmdFleetRegroup",
            args: &[],
            kwargs: &[],
            bind_params: None,
            actor: Some(BOSS),
        };
        let sent = regroup(&mut reg, &r, |_, _, _| None);
        assert_eq!(sent, 0, "a member in warp is left alone");
    }

    /// The boss who holds no command seat is not offered the button.
    #[test]
    fn a_boss_without_a_command_seat_regroups_nobody() {
        use crate::model::SandboxConfig;
        use crate::space_state::{Motion, Presence};
        let mut reg = Registry::new(SandboxConfig::default());
        for id in [BOSS, ANN] {
            reg.roster_mut().arrive(Presence::arriving(
                id,
                id + 1_000,
                1,
                Motion::arrived([0.0; 3], [0.0; 3]),
            ));
        }
        let (mut fleets, id) = fleet();
        let squad = fleets.fleet(id).expect("a fleet").members[&ANN].squad_id;
        let wing = fleets.fleet(id).expect("a fleet").members[&ANN].wing_id;
        fleets
            .move_member(
                BOSS,
                id,
                BOSS,
                Some(wing),
                Some(squad),
                Some(consts::ROLE_MEMBER),
            )
            .expect("stepped down");
        *reg.fleets_mut() = fleets;
        let r = Request {
            service: "beyonce",
            method: "CmdFleetRegroup",
            args: &[],
            kwargs: &[],
            bind_params: None,
            actor: Some(BOSS),
        };
        assert_eq!(regroup(&mut reg, &r, |_, _, _| None), 0);
    }

    #[test]
    fn only_a_truthy_fleet_keyword_is_a_fleet_warp() {
        let args = [PyValue::Bytes(b"char".to_vec()), PyValue::Int(BOSS)];
        let fleet_kw = [(PyValue::Bool(true), PyValue::Bytes(b"fleet".to_vec()))];
        let plain_kw = [(PyValue::Real(0.0), PyValue::Bytes(b"minRange".to_vec()))];
        let r = Request {
            service: "beyonce",
            method: "CmdWarpToStuff",
            args: &args,
            kwargs: &fleet_kw,
            bind_params: None,
            actor: Some(BOSS),
        };
        assert!(is_fleet_warp(&r));
        assert!(
            is_to_self(&r, b"char"),
            "a fleet warp to oneself is the regroup"
        );
        assert!(!is_to_self(&r, b"item"));
        let plain = Request {
            kwargs: &plain_kw,
            ..r
        };
        assert!(!is_fleet_warp(&plain));
        assert!(!is_to_self(&plain, b"char"));
        let other = Request {
            actor: Some(ANN),
            ..r
        };
        assert!(
            !is_to_self(&other, b"char"),
            "warping the fleet to the boss is no regroup for Ann"
        );
    }

    #[test]
    fn the_destination_is_a_plain_nonzero_integer() {
        let at = |v: PyValue| {
            let args = [PyValue::Bytes(b"item".to_vec()), v];
            let r = Request {
                service: "beyonce",
                method: "CmdWarpToStuff",
                args: &args,
                kwargs: &[],
                bind_params: None,
                actor: Some(BOSS),
            };
            destination(&r)
        };
        assert_eq!(at(PyValue::Int(CAT)), Some(CAT));
        assert_eq!(at(PyValue::Int(0)), None, "zero is no destination");
        assert_eq!(at(PyValue::Bool(true)), None, "a bool is not an id");
        assert_eq!(at(PyValue::Real(5.0)), None);
        assert_eq!(at(PyValue::None), None);
    }
}
