//! **A civilian's threat sense** (THREAT, S3 of the EvEJS bot comparison): a
//! miner, foreman, hauler or any other non-combat bot that a **player-style
//! pilot** (a human, or a bot the relations call hostile; never a friend, a
//! fleet mate or an NPC) locks or shoots leaves the way a person would --
//! warps to its station and docks, calls up to [`MAX_GUARDS`] armed corp mates
//! with the existing `NeedBackup` and says an under-attack line in Local
//! ([`crate::chatter::under_attack`]). A pilot who sees a corp mate or a
//! fleet member shot on its grid leaves too ([`Cause::Mate`]).
//!
//! **EvEJS first, as a hint** (`brain/src/bubble/threat.mts`,
//! `orders/distress.mts`): EvEJS detects a lock list (`GetTargeters`) and a
//! shield/armour drop with a stranger on grid, lies low for a window chosen
//! by cause (locked 4-8 min, shot 5-10, mate 3-6, bystander 2-4, rats 1-2)
//! and has an attacked corp member call up to 3 awake guards of its corp.
//! Those windows are **[A]** here (falsified by a human round in which the
//! bots sit docked long after a harmless lock, or are caught undocking into
//! the same gun). What is ours: the owner's addition, below.
//!
//! **The decision once docked.** The window is a *minimum*, not a sentence.
//! The bot reads Local's roster ([`Scene::local`], the chat's presences):
//!
//! - none of the aggressors (by character) is in Local any more: undock and
//!   go back to work **at once**;
//! - one is still there when the window ends: extend once by half a window;
//! - still there after that: leave the belt it was hit at for another
//!   ([`State::avoid_belt`]) and go back to work.
//!
//! With no chat there is no roster, and the window alone decides. Traits tilt
//! the window ([`window`]): timid bots (low Risk) and content ones (low
//! Greed) stay in longer. **[A]**
//!
//! **What it does not touch**: NPC fire (`defend.rs` drones and the flee on
//! bars), pilots of the bot's own corporation and its fleet boss (the
//! driver never offers them as foes, so an allied dev roster never runs from
//! the owner), and any policy with [`crate::brain::Policy::threat`] off
//! ([`crate::brain::Policy::fast`]).

use crate::brain::{Act, ActKind, GIVE_UP_AFTER, Homing, Memory, Observation, Place};
use crate::park::World;
use eve_marshal::PyValue;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// Guards a call brings, at most (EvEJS `MAX_RESPONDERS`) **[A]**.
pub const MAX_GUARDS: usize = 3;
/// A call holds this long on the board **[A]** (EvEJS `DISTRESS_MINUTES`).
pub const CALL_HOLDS: Duration = Duration::from_secs(10 * 60);
/// `R_eff` at or above which a pilot is a friend and never an aggressor:
/// [`crate::society::FRIEND_AT`].
pub const FRIEND_AT: f64 = crate::society::FRIEND_AT;
/// How often a docked bot looks at Local again while it lies low **[A]**.
pub const LIE_LOW_POLL: Duration = Duration::from_secs(5);
/// Locks are asked for (`GetTargeters`) at most this often **[A]**.
pub const LOCK_POLL: Duration = Duration::from_secs(2);
/// A player's gun effect is believed this long after its last word, when no
/// stop came **[A]**.
pub const FIRE_STALE: Duration = Duration::from_secs(60);

/// Why the bot leaves, weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// A corp mate or a fleet member on the grid is being shot.
    Mate,
    /// A foe's ball appeared in the park with `effects.Uncloak` (CLOAK-2):
    /// he was cloaked beside us. Counts like a lock ([`Cause::Locked`]) for
    /// the flight and the call, with a shorter window.
    Decloak,
    /// A player has a lock on this ship.
    Locked,
    /// A player's gun effect names this ship.
    Shot,
}

impl Cause {
    /// The lie-low window in seconds by cause, `[min, max)` **[A]**
    /// (EvEJS: locked 4-8 min, shot 5-10, mate 3-6).
    pub fn window_secs(self) -> (u64, u64) {
        match self {
            Cause::Decloak => (2 * 60, 4 * 60),
            Cause::Locked => (4 * 60, 8 * 60),
            Cause::Shot => (5 * 60, 10 * 60),
            Cause::Mate => (3 * 60, 6 * 60),
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Cause::Decloak => "decloaked beside it",
            Cause::Locked => "locked",
            Cause::Shot => "shot",
            Cause::Mate => "a corp mate shot",
        }
    }
}

/// One aggressor this turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Foe {
    pub char_id: i64,
    pub cause: Cause,
}

/// What the driver saw this turn (empty by default).
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Pilots locking or shooting this ship (or a corp mate on the grid).
    pub foes: Vec<Foe>,
    /// Characters in Local now; `None` without a chat (or before its first
    /// presences).
    pub local: Option<BTreeSet<i64>>,
    /// The bot's Risk trait, `0 ... 1`.
    pub risk: f64,
    /// The bot's Greed trait, `0 ... 1`.
    pub greed: f64,
    /// The bot's Diligence trait, `0 ... 1` (REACT-JITTER: an alert pilot
    /// thinks for less, [`crate::react::think`]).
    pub diligence: f64,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            foes: Vec::new(),
            local: None,
            risk: 0.5,
            greed: 0.5,
            diligence: 0.5,
        }
    }
}

/// Whether the guard call is out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    /// Not made.
    No,
    /// Made, the driver has not posted it yet (a bot outside a fleet has no
    /// fleet to broadcast to; the hall's board takes it).
    Pending,
    /// Posted or broadcast.
    Sent,
}

/// One alert: from the first sighting to the decision to go back to work.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub cause: Cause,
    /// The aggressors, by character.
    pub foes: BTreeSet<i64>,
    /// The belt the bot was on when it was hit.
    pub belt: Option<i64>,
    pub call: Call,
    pub said: bool,
    /// The corp-mate line was said (CHATTER-3), once per alert.
    pub said_mate: bool,
    /// When it docked, and the window's end from then. In wormhole space,
    /// which has no dock, the window runs from the last sight of a foe.
    pub docked_at: Option<Instant>,
    pub until: Option<Instant>,
    /// The window was extended once.
    pub extended: bool,
}

/// The memory: the alert in force, and the belt to avoid after a switch.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    pub alert: Option<Alert>,
    pub avoid_belt: Option<i64>,
}

/// **The window** (pure): the cause's range drawn at `draw` in `[0, 1)`,
/// scaled by the traits -- `1.3 - 0.6 risk` (timid 1.3x, reckless 0.7x) times
/// `1.1 - 0.2 greed` -- and kept within `0.5x .. 1.5x` of the range **[A]**.
pub fn window(cause: Cause, draw: f64, risk: f64, greed: f64) -> Duration {
    let (lo, hi) = cause.window_secs();
    let base = lo as f64 + (hi - lo) as f64 * draw.clamp(0.0, 1.0);
    let tilt =
        ((1.3 - 0.6 * risk.clamp(0.0, 1.0)) * (1.1 - 0.2 * greed.clamp(0.0, 1.0))).clamp(0.5, 1.5);
    Duration::from_secs_f64(base * tilt)
}

/// **May this pilot be an aggressor?** (pure) `r` is the bot's `R_eff` toward
/// the pilot, when it has relations. A friend (`r >= FRIEND_AT`) never is; a
/// bot is one only when the relations call it wary or worse; without
/// relations a human is one and a bot is not **[A]**.
pub fn is_foe(r: Option<f64>, is_bot: bool) -> bool {
    match (r, is_bot) {
        (Some(r), true) => r <= crate::society::WARY_AT,
        (Some(r), false) => r < FRIEND_AT,
        (None, bot) => !bot,
    }
}

/// How near a decloaking foe must be to count **[A]**. Falsifier: a human
/// round in which bots flee a decloak they could not have known of, or sit on
/// one that landed on them.
pub const DECLOAK_RANGE: f64 = 100_000.0;
/// An `effects.Uncloak` is believed this long **[A]**: the server sends the
/// ball and the effect in one flush.
pub const DECLOAK_FRESH: Duration = Duration::from_secs(10);

/// **Does a decloak count?** (pure) `age` is the time since the
/// `effects.Uncloak` FX named the ball, `distance` the metres to it and
/// `foe` the result of [`is_foe`]: a fleet mate, a friend or an NPC never.
pub fn decloak_cause(age: Duration, distance: f64, foe: bool) -> Option<Cause> {
    (foe && age < DECLOAK_FRESH && distance <= DECLOAK_RANGE).then_some(Cause::Decloak)
}

/// **Whom this pilot calls a foe**: who it is, its relations as they stood
/// when this was made, and the bots of the process.
pub struct Judge {
    pub me: i64,
    pub corp: Option<i64>,
    /// The fleet's boss: never a foe.
    pub boss: Option<i64>,
    /// The members of the bot's fleet ([`note_fleet`]): never foes, and an
    /// attack on one of them is a sign ([`Cause::Mate`]). Empty for a wing
    /// bot, which has its wards ([`Signs::wards`]).
    pub mates: BTreeSet<i64>,
    pub bots: BTreeSet<i64>,
    /// The society's hall, the mind's regard and its Loyalty.
    pub relations: Option<(
        std::sync::Arc<crate::corpmind::Hall>,
        Vec<crate::mind::Regard>,
        f64,
    )>,
}

impl Judge {
    pub fn is_foe(&self, char_id: i64, corp: Option<i64>, alliance: Option<i64>) -> bool {
        let r = self.relations.as_ref().map(|(hall, regard, loyalty)| {
            let who = eve_server::group_contacts::Affiliation {
                character_id: char_id,
                corporation_id: corp.unwrap_or(0),
                alliance_id: alliance,
            };
            hall.lock().r_eff_of(
                self.corp.unwrap_or(0),
                regard,
                *loyalty,
                &who,
                crate::clock::unix_secs(),
            )
        });
        is_foe(r, self.bots.contains(&char_id))
    }

    /// **One of ours**: a fleet member, or a pilot of our own player
    /// corporation. An NPC starter corporation says nothing about who is a
    /// friend.
    fn ours(&self, char_id: i64, corp: Option<i64>) -> bool {
        Some(char_id) == self.boss
            || self.mates.contains(&char_id)
            || (corp.is_some_and(|c| c >= PLAYER_CORPS) && corp == self.corp)
    }

    /// Whether `ball` is the ship of another pilot who is one of ours.
    fn is_mate(&self, world: &World, ball: i64) -> bool {
        world.get(ball).and_then(|b| b.slim).is_some_and(|s| {
            s.char_id
                .is_some_and(|c| c != self.me && self.ours(c, s.corp_id))
        })
    }

    /// Every other pilot in the park who may be a foe: `ball -> (character,
    /// corporation, alliance)`. An NPC, a fleet member and a pilot of our own
    /// player corporation never are (the owner and an allied dev roster share
    /// one, `/bots N allied ...`).
    pub fn strangers(&self, world: &World, ship: i64) -> BTreeMap<i64, Pilot> {
        world
            .balls()
            .filter_map(|b| {
                let s = b.slim?;
                let c = s.char_id?;
                let none = b.ball_id == ship
                    || c == self.me
                    || crate::driver::is_npc(b)
                    || self.ours(c, s.corp_id);
                (!none).then_some((b.ball_id, (c, s.corp_id, s.alliance_id)))
            })
            .collect()
    }
}

/// `(character, corporation, alliance)` as a ship's slim says.
pub type Pilot = (i64, Option<i64>, Option<i64>);

/// The first id of the players' own corporations.
const PLAYER_CORPS: i64 = 98_000_000;

/// The signs of an attack, by ship ball.
pub struct Signs<'a> {
    /// Offensive effects: `shooter -> (target, when last heard)`.
    pub fire: &'a BTreeMap<i64, (i64, Instant)>,
    /// `effects.Uncloak` heard, and when.
    pub decloaked: &'a BTreeMap<i64, Instant>,
    /// The ships with a lock on this one.
    pub lockers: &'a BTreeSet<i64>,
    /// FC-2: the FC's ship and the wing's own, for a wing bot.
    pub wards: Option<&'a BTreeSet<i64>>,
}

/// **Who is attacking `ship`** (or a mate on its grid), by character, each
/// with his worst [`Cause`]: the one test the driver's turn and a script's
/// [`crate::watch::Watch`] share.
pub fn foes(judge: &Judge, world: &World, ship: i64, signs: &Signs<'_>, now: Instant) -> Vec<Foe> {
    let pilots = judge.strangers(world, ship);
    let foe = |ball: &i64| {
        pilots
            .get(ball)
            .filter(|&&(c, corp, al)| judge.is_foe(c, corp, al))
            .map(|p| p.0)
    };
    let mut out: BTreeMap<i64, Cause> = BTreeMap::new();
    let mut add = |c: i64, cause: Cause| {
        let e = out.entry(c).or_insert(cause);
        *e = (*e).max(cause);
    };
    // CLOAK-2: a foe who just decloaked within range.
    let here = world.get(ship).map(|b| b.motion.position);
    for (ball, at) in signs.decloaked {
        if let (Some(c), Some(here), Some(there)) = (foe(ball), here, world.get(*ball)) {
            let d = eve_server::space_state::distance(here, there.motion.position);
            if let Some(cause) = decloak_cause(now.saturating_duration_since(*at), d, true) {
                add(c, cause);
            }
        }
    }
    // Guns on this ship, on a corp or fleet mate's, on a ward's.
    for (shooter, &(target, _)) in signs.fire {
        let Some(c) = foe(shooter) else { continue };
        if target == ship {
            add(c, Cause::Shot);
        } else if judge.is_mate(world, target) || signs.wards.is_some_and(|w| w.contains(&target)) {
            add(c, Cause::Mate);
        }
    }
    for l in signs.lockers {
        if let Some(c) = foe(l) {
            add(c, Cause::Locked);
        }
    }
    out.into_iter()
        .map(|(char_id, cause)| Foe { char_id, cause })
        .collect()
}

/// Another pilot's `OnSpecialFX`, as far as an attack goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fx {
    /// `effects.Uncloak` (`cloak::uncloak`'s effect), our own ship's too.
    Uncloak(i64),
    /// An offensive effect began (a gun, not a mining laser or a remote
    /// repair).
    Fire { shooter: i64, target: i64 },
    /// One ended.
    Ceased(i64),
}

/// **Read `OnSpecialFX(shipID, moduleID, moduleTypeID, targetID, ..., guid,
/// isOffensive, start, ...)`** (`modules.rs::SpecialFx`) **[V]**; `ship` is
/// our own. An NPC's gun reads as [`Fx::Fire`] too: [`foes`] drops it.
pub fn read_fx(args: &[PyValue], ship: Option<i64>) -> Option<Fx> {
    let int = |i: usize| match args.get(i) {
        Some(PyValue::Int(n)) => Some(*n),
        Some(PyValue::Bool(b)) => Some(i64::from(*b)),
        _ => None,
    };
    let who = int(0)?;
    if matches!(args.get(5), Some(PyValue::Bytes(g)) if g.as_slice() == b"effects.Uncloak") {
        return Some(Fx::Uncloak(who));
    }
    if Some(who) == ship || int(6) != Some(1) {
        return None;
    }
    Some(match (int(3), int(7)) {
        (Some(target), Some(1)) => Fx::Fire {
            shooter: who,
            target,
        },
        _ => Fx::Ceased(who),
    })
}

/// **Who is in the fleet**, kept by its pushes: `OnFleetJoin(member)` and
/// `OnFleetLeave(charID)` **[V]** (`fleet/wire.rs`).
pub fn note_fleet(mates: &mut BTreeSet<i64>, event: &str, args: &[PyValue]) {
    match (event, args.first()) {
        ("OnFleetJoin", Some(member)) => {
            mates.extend(crate::fleet::attr_int(member, "charID"));
        }
        ("OnFleetLeave", Some(PyValue::Int(c))) => {
            mates.remove(c);
        }
        ("OnFleetDisbanded", _) => mates.clear(),
        _ => {}
    }
}

/// `OnTarget('otheradd' | 'otherlost', locker)` **[V]** (`targetMgr.py:660`):
/// another ship took or dropped a lock on this one.
pub fn note_lock(lockers: &mut BTreeSet<i64>, args: &[PyValue]) {
    if let (Some(what), Some(PyValue::Int(ship))) =
        (args.first().and_then(crate::text), args.get(1))
    {
        match what.as_str() {
            "otheradd" => {
                lockers.insert(*ship);
            }
            "otherlost" => {
                lockers.remove(ship);
            }
            _ => {}
        }
    }
}

/// **Does this role run from a player?** Every civilian does, and so do the
/// runners of missions, wormhole sites and the Abyss: their ships are fitted
/// for the rats they hunt. The other armed roles have their own rules for a
/// fight.
pub fn runs(role: crate::brain::RoleRef) -> bool {
    role.civilian
        || [
            &crate::missioner::ROLE,
            &crate::wh_raid::ROLE,
            &crate::abyss_run::ROLE,
        ]
        .iter()
        .any(|r| std::ptr::eq(role, *r))
}

/// The aggressors of `foes` that are in Local (pure).
pub fn present(foes: &BTreeSet<i64>, local: &BTreeSet<i64>) -> BTreeSet<i64> {
    foes.intersection(local).copied().collect()
}

/// **The rule** (module header), for both places. `None`: the role decides.
/// Called before the role's own rules (and before a friend's call for help).
pub fn act(m: &mut Memory, o: &Observation) -> Option<Vec<Act>> {
    if !m.policy.threat || !runs(m.policy.role) {
        m.threat.alert = None;
        return None;
    }
    // Its way out is the Abyss gate, and those rules have the turn.
    if crate::abyss_run::at_the_gate(m, o) {
        return None;
    }
    match o.place {
        Place::Docked { .. } => docked(m, o),
        Place::InSpace { bound: true, .. } => in_space(m, o),
        _ => None,
    }
}

/// **Raise the alert** (or add to the one in force): the pilot has taken
/// `foes` in and leaves, whether or not they are still there next turn.
pub fn alarm(m: &mut Memory, foes: &[Foe]) {
    let Some(cause) = foes.iter().map(|f| f.cause).max() else {
        return;
    };
    let belt = m.belt;
    let alert = m.threat.alert.get_or_insert_with(|| Alert {
        cause,
        foes: BTreeSet::new(),
        belt,
        call: Call::No,
        said: false,
        said_mate: false,
        docked_at: None,
        until: None,
        extended: false,
    });
    alert.cause = alert.cause.max(cause);
    alert.foes.extend(foes.iter().map(|f| f.char_id));
}

fn in_space(m: &mut Memory, o: &Observation) -> Option<Vec<Act>> {
    let park = o.park.as_ref()?;
    if !o.threat.foes.is_empty() {
        // REACT-JITTER: the first sight of a new aggressor takes a moment
        // (cut to the low end once he is on us, `brain::under_fire`); the
        // role carries on meanwhile.
        if m.threat.alert.is_none()
            && let Some(first) = o.threat.foes.iter().map(|f| f.char_id).min()
            && m.thinking(crate::react::Class::Threat, first, o).is_some()
        {
            return None;
        }
        alarm(m, &o.threat.foes);
    }
    if quiet_again(m, o) {
        return None;
    }
    let alert = m.threat.alert.as_mut()?;
    let on_me = alert.cause >= Cause::Decloak;
    // CHATTER-3: a corp mate being shot is worth a line too, once.
    if !on_me && !alert.said_mate {
        alert.said_mate = true;
        let line = (o.chat).then(|| say_mate(m, o)).flatten();
        if let Some(line) = line {
            return Some(vec![Act::Say(line)]);
        }
    }
    let alert = m.threat.alert.as_mut()?;
    // The line first: a player types as the alarm sounds. [A]
    if on_me && !alert.said {
        alert.said = true;
        let attacker = alert.foes.iter().next().copied();
        let line = (o.chat).then(|| say(m, o, attacker)).flatten();
        if let Some(line) = line {
            return Some(vec![Act::Say(line)]);
        }
    }
    let alert = m.threat.alert.as_mut()?;
    if on_me && alert.call == Call::No {
        match (o.fleet, o.ship) {
            (Some(_), Some(ship)) => {
                alert.call = Call::Sent;
                return Some(vec![Act::Fleet(crate::fleet::Order::Broadcast {
                    name: crate::fleet::BROADCAST_NEED_BACKUP,
                    item: ship.ship_id,
                    type_id: None,
                })]);
            }
            // The hall's board, posted by the driver after this turn.
            _ => alert.call = Call::Pending,
        }
    }
    if cornered(m, o) {
        stop_running(m);
        return None;
    }
    let alert = m.threat.alert.as_ref()?;
    let why = format!(
        "threat: {} by {} pilot(s) in the park",
        alert.cause.word(),
        alert.foes.len()
    );
    if m.homing.is_none() || m.homing == Some(Homing::Threat) {
        m.homing = Some(Homing::Threat);
        m.home_why = Some((Homing::Threat, why));
    }
    m.claim = None;
    Some(crate::brain::go_home(m, o, park))
}

/// **An alert in wormhole space ends by itself**: there is no dock to lie low
/// at, so its window runs from the last sight of a foe, and then the pilot
/// goes back to work. `true` once it is over.
fn quiet_again(m: &mut Memory, o: &Observation) -> bool {
    let Some(cause) = m.threat.alert.as_ref().map(|a| a.cause) else {
        return false;
    };
    let until = if o.j_space && o.threat.foes.is_empty() {
        match m.threat.alert.as_ref().and_then(|a| a.until) {
            Some(t) => Some(t),
            None => Some(o.now + window(cause, m.draw(), o.threat.risk, o.threat.greed)),
        }
    } else {
        None
    };
    if until.is_some_and(|t| o.now >= t) {
        m.threat.alert = None;
        stop_running(m);
        return true;
    }
    if let Some(alert) = &mut m.threat.alert {
        alert.until = until;
    }
    false
}

/// **No way out of wormhole space now**: held by a scrambler, or every try at
/// the hole has failed. The role then has the turn, guns and all.
fn cornered(m: &Memory, o: &Observation) -> bool {
    let out = if m.policy.role.civilian {
        ActKind::Dive
    } else {
        ActKind::Raid
    };
    o.j_space && (o.scram.scrambled || o.failed(out) >= GIVE_UP_AFTER)
}

/// The alert no longer sends the ship home.
fn stop_running(m: &mut Memory) {
    if m.homing == Some(Homing::Threat) {
        m.homing = None;
    }
}

fn say(m: &mut Memory, o: &Observation, attacker: Option<i64>) -> Option<String> {
    let cx = crate::brain::chatter_ctx(o);
    crate::chatter::under_attack(&mut m.chatter, &cx, attacker)
}

fn say_mate(m: &mut Memory, o: &Observation) -> Option<String> {
    let cx = crate::brain::chatter_ctx(o);
    crate::chatter::mate_attacked(&mut m.chatter, &cx)
}

fn docked(m: &mut Memory, o: &Observation) -> Option<Vec<Act>> {
    let draw = if m.threat.alert.as_ref().is_some_and(|a| a.until.is_none()) {
        m.draw()
    } else {
        0.0
    };
    let alert = m.threat.alert.as_mut()?;
    let until = match alert.until {
        Some(t) => t,
        None => {
            // First look docked: the window starts now.
            let t = o.now + window(alert.cause, draw, o.threat.risk, o.threat.greed);
            alert.docked_at = Some(o.now);
            alert.until = Some(t);
            t
        }
    };
    // The owner's addition: are the aggressors still in Local?
    let still = match &o.threat.local {
        Some(local) => !present(&alert.foes, local).is_empty(),
        None => true,
    };
    if o.threat.local.is_some() && !still {
        return release(m, o, false);
    }
    if o.now < until {
        return Some(vec![Act::Wait(LIE_LOW_POLL.min(until - o.now))]);
    }
    if o.threat.local.is_none() {
        // No roster to look at: the window was all there was.
        return release(m, o, false);
    }
    if !alert.extended {
        alert.extended = true;
        let (lo, hi) = alert.cause.window_secs();
        alert.until = Some(until + Duration::from_secs((lo + hi) / 4));
        return Some(vec![Act::Wait(LIE_LOW_POLL)]);
    }
    release(m, o, true)
}

/// Back to work. `switch`: the aggressors are still there, so the belt where
/// they struck is left alone.
fn release(m: &mut Memory, o: &Observation, switch: bool) -> Option<Vec<Act>> {
    let alert = m.threat.alert.take()?;
    if switch {
        m.threat.avoid_belt = alert.belt;
        m.belt = None;
    }
    // Undock without the policy's dwell: the decision is made.
    m.dwell_until = Some(o.now);
    m.idle_next = false;
    None
}

/// A call on the hall's board (a bot outside a fleet cannot broadcast).
#[derive(Debug, Clone, PartialEq)]
pub struct Distress {
    pub caller: i64,
    pub corp: i64,
    pub system: i64,
    pub at: Instant,
    /// The guards that took it.
    pub taken: Vec<i64>,
}

/// Prune the board and let `guard` take a call of its corp in its system,
/// until [`MAX_GUARDS`] have (pure). The caller's character, if any.
pub fn claim(
    board: &mut Vec<Distress>,
    guard: i64,
    corp: i64,
    system: i64,
    now: Instant,
) -> Option<i64> {
    board.retain(|d| now.saturating_duration_since(d.at) < CALL_HOLDS);
    let d = board.iter_mut().find(|d| {
        d.corp == corp
            && d.system == system
            && d.caller != guard
            && d.taken.len() < MAX_GUARDS
            && !d.taken.contains(&guard)
    })?;
    d.taken.push(guard);
    Some(d.caller)
}

/// Post a call: one per caller at a time.
pub fn post(board: &mut Vec<Distress>, d: Distress) {
    board.retain(|x| x.caller != d.caller);
    board.push(d);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::brain::{self, Ball, FleetView, Hostile, ParkView, Policy, ShipInfo};
    use std::collections::BTreeMap;

    const STATION: i64 = 60_000_001;
    const SHIP: i64 = 100_000_101;
    const BELT: i64 = 100_000_201;
    const ALICE: i64 = 90_000_002;
    const BOB: i64 = 90_000_003;
    const GUARD: i64 = 90_000_004;

    fn ball(id: i64, x: f64) -> Ball {
        Ball {
            id,
            position: [x, 0.0, 0.0],
            radius: 100.0,
        }
    }

    fn playing() -> Memory {
        let mut p = Policy::fast();
        p.threat = true;
        p.dwell = (Duration::from_secs(30), Duration::from_secs(30));
        Memory::new("Miner1", p)
    }

    fn space(foes: Vec<Foe>) -> Observation {
        let mut o = Observation::empty(Instant::now());
        o.place = Place::InSpace {
            system: 30_990_001,
            bound: true,
        };
        o.ship = Some(ShipInfo {
            ship_id: SHIP,
            type_id: Some(brain::MERLIN),
        });
        o.home = Some(STATION);
        o.park = Some(ParkView {
            ego: ball(SHIP, 0.0),
            ego_warping: false,
            rocks: Vec::new(),
            belts: vec![ball(BELT, 5_000.0)],
            station: Some(ball(STATION, 900_000.0)),
            boss: None,
            taken: BTreeMap::new(),
            hostiles: Vec::new(),
            wrecks: Vec::new(),
            ego_tether: None,
        });
        o.threat.foes = foes;
        o
    }

    fn docked(local: Option<&[i64]>) -> Observation {
        let mut o = space(Vec::new());
        o.place = Place::Docked { station: STATION };
        o.park = None;
        o.miner = Some(brain::ModuleInfo {
            item_id: 100_000_102,
            flag_id: 27,
            online: true,
            active: false,
            target: None,
            range: 10_000.0,
        });
        o.threat.local = local.map(|l| l.iter().copied().collect());
        o
    }

    fn lock(c: i64) -> Foe {
        Foe {
            char_id: c,
            cause: Cause::Locked,
        }
    }

    /// Run the brain for one turn and keep the memory.
    fn turn(m: &mut Memory, o: &Observation) -> Vec<Act> {
        let (next, acts) = brain::decide(m, o);
        *m = next;
        acts
    }

    #[test]
    fn a_player_lock_sends_a_miner_home_and_posts_a_guard_call() {
        let mut m = playing();
        let acts = turn(&mut m, &space(vec![lock(ALICE)]));
        assert!(
            matches!(acts[..], [Act::WarpToItem { id: STATION, .. }]),
            "{acts:?}"
        );
        assert_eq!(m.homing, Some(Homing::Threat));
        let a = m.threat.alert.as_ref().expect("an alert");
        assert_eq!(a.cause, Cause::Locked);
        assert_eq!(a.call, Call::Pending);
        assert!(a.foes.contains(&ALICE));
    }

    #[test]
    fn a_foe_who_decloaks_beside_a_miner_sends_it_home_but_a_mate_does_not() {
        // The driver's verdict, then the brain's.
        let fresh = Duration::from_secs(1);
        assert_eq!(decloak_cause(fresh, 5_000.0, true), Some(Cause::Decloak));
        assert_eq!(decloak_cause(fresh, 5_000.0, false), None, "a fleet mate");
        assert_eq!(decloak_cause(fresh, DECLOAK_RANGE * 2.0, true), None);
        assert_eq!(decloak_cause(DECLOAK_FRESH, 5_000.0, true), None, "stale");
        let mut m = playing();
        let acts = turn(
            &mut m,
            &space(vec![Foe {
                char_id: ALICE,
                cause: Cause::Decloak,
            }]),
        );
        assert!(
            matches!(acts[..], [Act::WarpToItem { id: STATION, .. }]),
            "{acts:?}"
        );
        let a = m.threat.alert.as_ref().expect("an alert");
        assert_eq!(a.cause, Cause::Decloak);
        assert_eq!(a.call, Call::Pending, "it counts like a lock");
        let (lo, hi) = Cause::Decloak.window_secs();
        assert!(lo < hi && hi <= Cause::Locked.window_secs().0);
    }

    #[test]
    fn in_a_fleet_the_call_is_the_needbackup_broadcast_first() {
        let mut m = playing();
        let mut o = space(vec![lock(ALICE)]);
        o.fleet = Some(FleetView {
            fleet_id: 7,
            boss: None,
        });
        let acts = turn(&mut m, &o);
        assert!(
            matches!(
                &acts[..],
                [Act::Fleet(crate::fleet::Order::Broadcast { name, item: SHIP, .. })]
                    if *name == crate::fleet::BROADCAST_NEED_BACKUP
            ),
            "{acts:?}"
        );
        // Then it goes.
        let acts = turn(&mut m, &o);
        assert!(matches!(acts[..], [Act::WarpToItem { .. }]), "{acts:?}");
    }

    #[test]
    fn it_says_the_line_when_chat_is_up_and_a_human_is_in_local() {
        let mut m = playing();
        let mut o = space(vec![Foe {
            char_id: ALICE,
            cause: Cause::Shot,
        }]);
        o.chat = true;
        o.talk.local_humans = 1;
        let acts = turn(&mut m, &o);
        assert!(matches!(acts[..], [Act::Say(_)]), "{acts:?}");
        // The next turn is the call and the flight.
        let acts = turn(&mut m, &o);
        assert!(matches!(acts[..], [Act::WarpToItem { .. }]), "{acts:?}");
    }

    const SLEEPER: i64 = BELT + 1;

    /// An armed raider in wormhole space, in a fight with a rat.
    fn raiding(foes: Vec<Foe>) -> (Memory, Observation) {
        let mut m = playing();
        m.policy.role = &crate::wh_raid::ROLE;
        let mut o = space(foes);
        o.j_space = true;
        o.locked = [SLEEPER].into();
        o.lock_range = 20_000.0;
        o.guns = vec![brain::GunInfo {
            item_id: 100_000_103,
            type_id: crate::escort::GUN,
            flag_id: 27,
            online: true,
            active: false,
            target: None,
            rounds: Some(100),
            capacity: 100,
            range: 10_000.0,
            reload: Duration::ZERO,
            kind: brain::GunKind::Weapon,
            reach: 0.0,
        }];
        if let Some(p) = &mut o.park {
            p.station = None;
            p.ego_tether = Some(SLEEPER);
            p.hostiles.push(Hostile {
                ball: ball(SLEEPER, 3_000.0),
                type_id: 1,
                name: "Invented Sleeper".to_owned(),
                shooting: Some(SHIP),
            });
        }
        (m, o)
    }

    const LEAVES: [Act; 1] = [Act::Raid(crate::wh_raid::Op::Out)];

    #[test]
    fn a_raider_with_no_way_out_of_wormhole_space_fights_on() {
        type Set = fn(&mut Observation);
        let cornered: [(&str, Set); 2] = [
            ("scrambled", |o| o.scram.scrambled = true),
            ("out of tries", |o| {
                o.failures.insert(ActKind::Raid, GIVE_UP_AFTER);
            }),
        ];
        for (what, set) in cornered {
            let (mut m, mut o) = raiding(vec![lock(ALICE)]);
            assert_eq!(act(&mut m, &o).as_deref(), Some(&LEAVES[..]), "{what}");
            set(&mut o);
            assert_eq!(act(&mut m, &o), None, "{what}: the role's turn");
            assert_eq!(m.homing, None, "{what}");
            assert!(m.threat.alert.is_some(), "{what}: still on its guard");
            // The whole brain: the guns are on the rat.
            let acts = turn(&mut m, &o);
            let fires = |a: &Act| matches!(a, Act::Fire { target, .. } if *target == SLEEPER);
            assert!(acts.iter().any(fires), "{what}: {acts:?}");
        }
    }

    #[test]
    fn an_alert_in_wormhole_space_ends_when_no_foe_has_been_seen_for_its_window() {
        let (mut m, mut o) = raiding(vec![lock(ALICE)]);
        act(&mut m, &o);
        o.threat.foes.clear();
        assert_eq!(act(&mut m, &o).as_deref(), Some(&LEAVES[..]));
        let until = |m: &Memory| m.threat.alert.as_ref().and_then(|a| a.until);
        let first = until(&m).expect("a window");
        // Seen again: the window starts over.
        o.now += Duration::from_secs(1);
        o.threat.foes = vec![lock(ALICE)];
        act(&mut m, &o);
        assert_eq!(until(&m), None);
        o.threat.foes.clear();
        act(&mut m, &o);
        let end = until(&m).expect("a new window");
        assert!(first > o.now && end > o.now);
        o.now = end;
        assert_eq!(act(&mut m, &o), None);
        assert_eq!((m.threat.alert.as_ref(), m.homing), (None, None));
    }

    #[test]
    fn it_undocks_at_once_when_the_aggressor_has_left_local() {
        let mut m = playing();
        turn(&mut m, &space(vec![lock(ALICE)]));
        // Docked, Alice still in Local: waits.
        let acts = turn(&mut m, &docked(Some(&[ALICE, BOB])));
        assert!(matches!(acts[..], [Act::Wait(_)]), "{acts:?}");
        assert!(m.threat.alert.is_some());
        // Alice gone: the dwell is skipped and it undocks now.
        let acts = turn(&mut m, &docked(Some(&[BOB])));
        assert!(matches!(acts[..], [Act::Undock]), "{acts:?}");
        assert!(m.threat.alert.is_none());
    }

    #[test]
    fn it_waits_while_the_aggressor_stays_then_extends_once_then_switches_belt() {
        let mut m = playing();
        let mut o = space(vec![lock(ALICE)]);
        m.belt = Some(BELT);
        turn(&mut m, &o);
        let t0 = Instant::now();
        let mut d = docked(Some(&[ALICE]));
        d.now = t0;
        let acts = turn(&mut m, &d);
        assert!(matches!(acts[..], [Act::Wait(_)]), "{acts:?}");
        let until = m
            .threat
            .alert
            .as_ref()
            .and_then(|a| a.until)
            .expect("window");
        let (lo, hi) = Cause::Locked.window_secs();
        let len = until - t0;
        assert!(
            len >= Duration::from_secs(lo / 2) && len <= Duration::from_secs(hi * 3 / 2),
            "{len:?}"
        );
        // Window over, still there: one extension.
        d.now = until + Duration::from_secs(1);
        turn(&mut m, &d);
        let a = m.threat.alert.as_ref().expect("still lying low");
        assert!(a.extended);
        let until2 = a.until.expect("extended window");
        assert!(until2 > until);
        // Over again, still there: another belt, and back to work.
        d.now = until2 + Duration::from_secs(1);
        let acts = turn(&mut m, &d);
        assert!(matches!(acts[..], [Act::Undock]), "{acts:?}");
        assert_eq!(m.threat.avoid_belt, Some(BELT));
        assert_eq!(m.belt, None);
        o.threat.foes.clear();
    }

    #[test]
    fn without_a_chat_the_window_alone_decides() {
        let mut m = playing();
        turn(&mut m, &space(vec![lock(ALICE)]));
        let t0 = Instant::now();
        let mut d = docked(None);
        d.now = t0;
        assert!(matches!(turn(&mut m, &d)[..], [Act::Wait(_)]));
        let until = m
            .threat
            .alert
            .as_ref()
            .and_then(|a| a.until)
            .expect("window");
        d.now = until + Duration::from_secs(1);
        assert!(matches!(turn(&mut m, &d)[..], [Act::Undock]));
    }

    #[test]
    fn a_corp_mate_shot_makes_it_say_one_mate_line_and_leave_without_a_call() {
        let mut m = playing();
        let mut o = space(vec![Foe {
            char_id: ALICE,
            cause: Cause::Mate,
        }]);
        o.chat = true;
        o.talk.local_humans = 1;
        let acts = turn(&mut m, &o);
        assert!(matches!(acts[..], [Act::Say(_)]), "{acts:?}");
        let acts = turn(&mut m, &o);
        assert!(matches!(acts[..], [Act::WarpToItem { .. }]), "{acts:?}");
        assert_eq!(m.threat.alert.as_ref().map(|a| a.call), Some(Call::No));
    }

    #[test]
    fn npc_fire_keeps_the_old_path() {
        let mut m = playing();
        let mut o = space(Vec::new());
        o.park.as_mut().expect("a park").hostiles = vec![Hostile {
            ball: ball(100_000_900, 3_000.0),
            type_id: 1,
            name: "Rat".to_owned(),
            shooting: Some(SHIP),
        }];
        assert_eq!(act(&mut m, &o), None);
        assert!(m.threat.alert.is_none());
    }

    #[test]
    fn a_non_civilian_and_a_policy_with_the_sense_off_ignore_it() {
        let o = space(vec![lock(ALICE)]);
        let mut off = Memory::new("Miner2", Policy::fast());
        assert_eq!(act(&mut off, &o), None);
        let mut p = Policy::fast();
        p.threat = true;
        p.role = crate::roles::parse("escort").expect("the escort row");
        let mut escort = Memory::new("Escort1", p);
        assert!(!escort.policy.role.civilian);
        assert_eq!(act(&mut escort, &o), None);
    }

    #[test]
    fn a_dev_roster_bot_runs_from_a_stranger_too() {
        let mut p = Policy::fast();
        p.threat = true;
        p.dev = Some(std::sync::Arc::new(crate::dev::DevBot {
            group: "g".to_owned(),
            ticker: "T".to_owned(),
            skills: crate::dev::Skills::All5,
            skill_ids: None,
            hull: None,
            home: None,
            boss: false,
            hall: std::sync::Arc::default(),
        }));
        let mut m = Memory::new("Dev1", p);
        assert!(act(&mut m, &space(vec![lock(ALICE)])).is_some());
        assert!(m.threat.alert.is_some());
    }

    #[test]
    fn a_friend_is_never_an_aggressor_and_a_stranger_is() {
        assert!(!is_foe(Some(FRIEND_AT), false));
        assert!(!is_foe(Some(9.0), false));
        assert!(is_foe(Some(0.0), false));
        assert!(is_foe(Some(-1.0), false));
        // A bot only when the relations call it wary or worse.
        assert!(!is_foe(Some(0.0), true));
        assert!(is_foe(Some(crate::society::WARY_AT), true));
        // No relations: a human is, a bot is not.
        assert!(is_foe(None, false));
        assert!(!is_foe(None, true));
    }

    #[test]
    fn the_window_follows_the_cause_and_the_traits() {
        let mid = |c, risk, greed| window(c, 0.5, risk, greed);
        assert!(mid(Cause::Shot, 0.5, 0.5) > mid(Cause::Locked, 0.5, 0.5));
        assert!(mid(Cause::Locked, 0.5, 0.5) > mid(Cause::Mate, 0.5, 0.5) / 2);
        assert!(
            mid(Cause::Shot, 0.0, 0.5) > mid(Cause::Shot, 1.0, 0.5),
            "timid sits longer"
        );
        assert!(
            mid(Cause::Shot, 0.5, 0.0) > mid(Cause::Shot, 0.5, 1.0),
            "greedy sits shorter"
        );
        let (lo, hi) = Cause::Shot.window_secs();
        let w = window(Cause::Shot, 1.0, 0.0, 0.0);
        assert!(w <= Duration::from_secs_f64(hi as f64 * 1.5));
        assert!(window(Cause::Shot, 0.0, 1.0, 1.0) >= Duration::from_secs_f64(lo as f64 * 0.5));
    }

    #[test]
    fn the_board_gives_a_call_to_three_armed_corp_mates_of_its_system() {
        let now = Instant::now();
        let mut board = Vec::new();
        post(
            &mut board,
            Distress {
                caller: ALICE,
                corp: 98_000_001,
                system: 30_990_001,
                at: now,
                taken: Vec::new(),
            },
        );
        // Another corp, another system, the caller itself: nothing.
        assert_eq!(claim(&mut board, GUARD, 98_000_002, 30_990_001, now), None);
        assert_eq!(claim(&mut board, GUARD, 98_000_001, 30_990_002, now), None);
        assert_eq!(claim(&mut board, ALICE, 98_000_001, 30_990_001, now), None);
        for g in 0..MAX_GUARDS as i64 {
            assert_eq!(
                claim(&mut board, GUARD + g, 98_000_001, 30_990_001, now),
                Some(ALICE)
            );
        }
        assert_eq!(claim(&mut board, BOB, 98_000_001, 30_990_001, now), None);
        // A call goes stale.
        assert_eq!(
            claim(&mut board, BOB, 98_000_001, 30_990_001, now + CALL_HOLDS),
            None
        );
        assert!(board.is_empty());
    }

    /// A grid as the park holds it: `(ball, pilot, corporation, x)`; ours is
    /// the first. A ship with no pilot is an NPC's.
    pub(crate) fn grid(ships: &[(i64, Option<i64>, i64, f64)]) -> World {
        use eve_server::destiny::{self, Bootstrap, Mode, Park, Physics, Slim};
        let balls = ships
            .iter()
            .map(|&(id, _, corp, x)| destiny::Ball {
                ball_id: id,
                mode: Mode::Stop,
                radius: 40.0,
                position: [x, 0.0, 0.0],
                flags: 0,
                mass: 1.0e6,
                cloak: 0,
                harmonic: -1,
                corporation_id: i32::try_from(corp).unwrap_or(0),
                alliance_id: 0,
                physics: Some(Physics {
                    max_velocity: 300.0,
                    velocity: [0.0; 3],
                    agility: 1.0,
                    speed_fraction: 0.0,
                }),
                formation_id: destiny::NO_FORMATION,
            })
            .collect();
        let slims = ships
            .iter()
            .map(|&(id, pilot, corp, _)| Slim {
                item_id: id,
                type_id: brain::MERLIN,
                owner_id: pilot.unwrap_or(corp),
                char_id: pilot,
                corp_id: Some(corp),
                response_thresholds: None,
            })
            .collect();
        let park = Park {
            current_time: 0,
            balls,
        };
        let mut w = World::default();
        w.apply_update(
            &Bootstrap::new(100, park, ships[0].0, slims, vec![])
                .to_push()
                .1,
            0.0,
        );
        w
    }

    pub(crate) const ME: i64 = 90_000_001;
    pub(crate) const STARTER: i64 = 1_000_045;
    const OURS: i64 = 98_000_001;
    const THEIRS: i64 = 98_000_002;

    pub(crate) fn judge(corp: i64) -> Judge {
        Judge {
            me: ME,
            corp: Some(corp),
            boss: None,
            mates: BTreeSet::new(),
            bots: BTreeSet::new(),
            relations: None,
        }
    }

    #[test]
    fn the_signs_of_an_attack_are_read_by_ship_and_pilot() {
        const A: i64 = SHIP + 1;
        const RAT: i64 = eve_server::npc::MIN_NPC_ID;
        let now = Instant::now();
        let heard = |target| (target, now);
        let none = BTreeMap::new();
        let no_fire = BTreeMap::new();
        // Another's corp, its distance, the signs, what we make of them.
        let cases = [
            ("nothing", STARTER, 5e3, vec![], vec![], vec![], None),
            (
                "a lock",
                STARTER,
                5e3,
                vec![],
                vec![],
                vec![A],
                Some(Cause::Locked),
            ),
            (
                "shots",
                STARTER,
                5e3,
                vec![(A, SHIP)],
                vec![],
                vec![A],
                Some(Cause::Shot),
            ),
            (
                "shots at a third",
                STARTER,
                5e3,
                vec![(A, 7)],
                vec![],
                vec![],
                None,
            ),
            (
                "a decloak beside us",
                STARTER,
                5e3,
                vec![],
                vec![A],
                vec![],
                Some(Cause::Decloak),
            ),
            (
                "a decloak far off",
                STARTER,
                9e7,
                vec![],
                vec![A],
                vec![],
                None,
            ),
            (
                "a corp mate's lock",
                OURS,
                5e3,
                vec![(A, SHIP)],
                vec![],
                vec![A],
                None,
            ),
            (
                "a rat",
                STARTER,
                5e3,
                vec![(RAT, SHIP)],
                vec![],
                vec![RAT],
                None,
            ),
        ];
        for (what, corp, x, fire, cloak, locks, want) in cases {
            let w = grid(&[
                (SHIP, Some(ME), OURS, 0.0),
                (A, Some(ALICE), corp, x),
                (RAT, None, 1_000_125, 3e3),
            ]);
            let fire: BTreeMap<_, _> = fire.into_iter().map(|(s, t)| (s, heard(t))).collect();
            let decloaked: BTreeMap<_, _> = cloak.into_iter().map(|s| (s, now)).collect();
            let signs = Signs {
                fire: &fire,
                decloaked: &decloaked,
                lockers: &locks.into_iter().collect(),
                wards: None,
            };
            let got = foes(&judge(OURS), &w, SHIP, &signs, now);
            let want: Vec<Foe> = want
                .map(|cause| Foe {
                    char_id: ALICE,
                    cause,
                })
                .into_iter()
                .collect();
            assert_eq!(got, want, "{what}");
        }
        // A bot is no foe without a reason, and the fleet's boss never is.
        let w = grid(&[(SHIP, Some(ME), OURS, 0.0), (A, Some(ALICE), THEIRS, 5e3)]);
        let lockers = [A].into();
        let signs = Signs {
            fire: &no_fire,
            decloaked: &none,
            lockers: &lockers,
            wards: None,
        };
        let mut j = judge(OURS);
        j.bots.insert(ALICE);
        assert!(foes(&j, &w, SHIP, &signs, now).is_empty(), "a bot");
        let mut j = judge(OURS);
        assert_eq!(foes(&j, &w, SHIP, &signs, now).len(), 1);
        j.boss = Some(ALICE);
        assert!(foes(&j, &w, SHIP, &signs, now).is_empty(), "the boss");
    }

    #[test]
    fn shots_at_a_corp_mate_or_a_fleet_member_on_the_grid_are_a_sign() {
        const A: i64 = SHIP + 1;
        const B: i64 = SHIP + 2;
        const RAT: i64 = eve_server::npc::MIN_NPC_ID;
        let now = Instant::now();
        let none = BTreeMap::new();
        let mate = |by: i64| vec![(by, Cause::Mate)];
        // Whom the shots hit, whose corp that is, whether it is in our fleet,
        // who shoots, what we make of it.
        for (what, victim, corp, fleet, shooter, want) in [
            ("a corp mate", Some(BOB), OURS, false, A, mate(ALICE)),
            ("a fleet member", Some(BOB), THEIRS, true, A, mate(ALICE)),
            ("a stranger", Some(BOB), THEIRS, false, A, vec![]),
            ("a corp mate's drone", None, OURS, false, A, vec![]),
            ("a corp mate, by a rat", Some(BOB), OURS, false, RAT, vec![]),
        ] {
            let w = grid(&[
                (SHIP, Some(ME), OURS, 0.0),
                (A, Some(ALICE), STARTER, 5e3),
                (B, victim, corp, 6e3),
                (RAT, None, 1_000_125, 3e3),
            ]);
            let mut j = judge(OURS);
            if fleet {
                j.mates.insert(BOB);
            }
            let fire = BTreeMap::from([(shooter, (B, now))]);
            let signs = Signs {
                fire: &fire,
                decloaked: &none,
                lockers: &BTreeSet::new(),
                wards: None,
            };
            let got: Vec<_> = foes(&j, &w, SHIP, &signs, now)
                .into_iter()
                .map(|f| (f.char_id, f.cause))
                .collect();
            assert_eq!(got, want, "{what}");
        }
        // A starter corporation is shared by strangers.
        let w = grid(&[
            (SHIP, Some(ME), STARTER, 0.0),
            (A, Some(ALICE), STARTER, 5e3),
            (B, Some(BOB), STARTER, 6e3),
        ]);
        let fire = BTreeMap::from([(A, (B, now))]);
        let lockers = BTreeSet::from([A]);
        let mut signs = Signs {
            fire: &fire,
            decloaked: &none,
            lockers: &BTreeSet::new(),
            wards: None,
        };
        let mut j = judge(STARTER);
        assert!(foes(&j, &w, SHIP, &signs, now).is_empty(), "a starter corp");
        // A fleet member's lock (a repairer's) is no attack.
        signs.lockers = &lockers;
        assert_eq!(foes(&j, &w, SHIP, &signs, now).len(), 1);
        j.mates.insert(ALICE);
        assert!(
            foes(&j, &w, SHIP, &signs, now).is_empty(),
            "a member's lock"
        );
    }

    #[test]
    fn the_fleets_members_follow_its_pushes() {
        let mut mates = BTreeSet::from([ALICE]);
        let member = PyValue::Dict(vec![(PyValue::Int(BOB), crate::bstr("charID"))]);
        note_fleet(&mut mates, "OnFleetJoin", &[member]);
        assert_eq!(mates, BTreeSet::from([ALICE, BOB]));
        note_fleet(&mut mates, "OnFleetLeave", &[PyValue::Int(ALICE)]);
        assert_eq!(mates, BTreeSet::from([BOB]));
        note_fleet(&mut mates, "OnFleetDisbanded", &[]);
        assert!(mates.is_empty());
    }

    #[test]
    fn a_gun_a_ceasefire_and_an_uncloak_are_read_from_the_effect() {
        let fx = |ship: i64, target: PyValue, guid: &str, offensive: i64, start: i64| {
            vec![
                PyValue::Int(ship),
                PyValue::Int(5),
                PyValue::Int(6),
                target,
                PyValue::None,
                PyValue::Bytes(guid.as_bytes().to_vec()),
                PyValue::Int(offensive),
                PyValue::Int(start),
            ]
        };
        let on = PyValue::Int(SHIP);
        let gun = "effects.ProjectileFired";
        let fire = Fx::Fire {
            shooter: 9,
            target: SHIP,
        };
        for (args, want) in [
            (fx(9, on.clone(), gun, 1, 1), Some(fire)),
            (fx(9, on.clone(), gun, 1, 0), Some(Fx::Ceased(9))),
            (fx(9, on.clone(), "effects.Laser", 0, 1), None),
            (fx(SHIP, PyValue::Int(9), gun, 1, 1), None),
            (
                fx(9, PyValue::None, "effects.Uncloak", 0, 1),
                Some(Fx::Uncloak(9)),
            ),
            (vec![], None),
        ] {
            assert_eq!(read_fx(&args, Some(SHIP)), want);
        }
        let mut lockers = BTreeSet::new();
        let push = |what: &str| vec![crate::bstr(what), PyValue::Int(9)];
        note_lock(&mut lockers, &push("otheradd"));
        assert!(lockers.contains(&9));
        note_lock(&mut lockers, &push("add"));
        note_lock(&mut lockers, &push("otherlost"));
        assert!(lockers.is_empty());
    }

    #[test]
    fn civilians_and_mission_runners_run_and_an_alarm_outlives_the_sighting() {
        for (role, want) in [
            (&crate::ice::ROLE, true),
            (&crate::huffer::ROLE, true),
            (&crate::missioner::ROLE, true),
            (&crate::wh_raid::ROLE, true),
            (&crate::abyss_run::ROLE, true),
            (&crate::hunt::ROLE, false),
        ] {
            assert_eq!(runs(role), want, "{}", role.name);
        }
        // Interrupted by a lock, the ship leaves though the locker is gone.
        let mut m = playing();
        alarm(&mut m, &[]);
        assert!(m.threat.alert.is_none());
        alarm(&mut m, &[lock(ALICE)]);
        let acts = turn(&mut m, &space(Vec::new()));
        assert!(
            matches!(acts[..], [Act::WarpToItem { id: STATION, .. }]),
            "{acts:?}"
        );
        assert_eq!(m.homing, Some(Homing::Threat));
        // In wormhole space a raider's way home is the way out.
        let mut m = playing();
        m.policy.role = &crate::wh_raid::ROLE;
        alarm(&mut m, &[lock(ALICE)]);
        let mut o = space(Vec::new());
        o.j_space = true;
        o.park.as_mut().expect("a park").station = None;
        let acts = turn(&mut m, &o);
        assert_eq!(acts, [Act::Raid(crate::wh_raid::Op::Out)]);
    }
}
