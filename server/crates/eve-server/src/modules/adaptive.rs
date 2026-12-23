//! **The Reactive hardeners and the Emergency Hull Energizer.** Their three
//! effects are Python on the client and carry no `modifierInfo`:
//! `adaptiveArmorHardener`, `adaptiveShieldHardener` (`adaptiveHardener.py`)
//! and `emergencyHullEnergizer` (`emergencyHullEnergizer.py`). The ship's
//! modifiers ([`modifiers`]) are the client's **[V]**.
//!
//! The client leaves the adapting to the server: at each cycle boundary a
//! hardener moves its four resonances toward what its layer took during the
//! cycle ([`shift`]), and the module's own attributes move with them (the
//! module tooltip reads them there **[V]**). A new activation starts from the
//! module's own values again **[A]**: falsified by a live hardener that keeps
//! its spread over a stop.
//!
//! The energizer burns out on activation **[V]**: its damage becomes its hit
//! points at once. It runs its one cycle and goes offline at the end of it
//! **[A]**: falsified by a live energizer that stops the moment it starts.

use super::*;
use crate::damage::{Damage, Layer, attr as res_attr};
use crate::dogma::{Dynamic, ModuleInput, Overrides, effect, op};
use std::sync::Arc;

/// `resistanceShiftAmount`: percent points of resonance a cycle moves.
pub const ATTR_SHIFT: i64 = 1849;

/// `hullEmDamageResonance` and its three siblings, which the energizer
/// carries.
const HULL_EM: i64 = 974;
const HULL_EXPLOSIVE: i64 = 975;
const HULL_KINETIC: i64 = 976;
const HULL_THERMAL: i64 = 977;

/// `(operation, ship attribute, module attribute)`.
type Change = (i64, i64, i64);

const fn same(ids: [i64; 4]) -> [Change; 4] {
    [
        (op::PRE_MUL, ids[0], ids[0]),
        (op::PRE_MUL, ids[1], ids[1]),
        (op::PRE_MUL, ids[2], ids[2]),
        (op::PRE_MUL, ids[3], ids[3]),
    ]
}

const ARMOR: [Change; 4] = same(res_attr::ARMOR_RESONANCE);
const SHIELD: [Change; 4] = same(res_attr::SHIELD_RESONANCE);
/// `HULL_RESONANCE` is em, explosive, kinetic, thermal, as the sources here.
const ENERGIZER: [Change; 4] = [
    (op::POST_MUL, res_attr::HULL_RESONANCE[0], HULL_EM),
    (op::POST_MUL, res_attr::HULL_RESONANCE[1], HULL_EXPLOSIVE),
    (op::POST_MUL, res_attr::HULL_RESONANCE[2], HULL_KINETIC),
    (op::POST_MUL, res_attr::HULL_RESONANCE[3], HULL_THERMAL),
];

/// What one of the three effects changes on the ship, `None` for any other.
pub(crate) fn modifiers(effect_id: i64) -> Option<&'static [Change; 4]> {
    match effect_id {
        effect::ADAPTIVE_ARMOR_HARDENER => Some(&ARMOR),
        effect::ADAPTIVE_SHIELD_HARDENER => Some(&SHIELD),
        effect::EMERGENCY_HULL_ENERGIZER => Some(&ENERGIZER),
        _ => None,
    }
}

/// The layer a hardener learns from, and its four attributes.
fn hardened(effect_id: i64) -> Option<(Layer, [i64; 4])> {
    match effect_id {
        effect::ADAPTIVE_ARMOR_HARDENER => Some((Layer::Armour, res_attr::ARMOR_RESONANCE)),
        effect::ADAPTIVE_SHIELD_HARDENER => Some((Layer::Shield, res_attr::SHIELD_RESONANCE)),
        _ => None,
    }
}

/// **One cycle's adaptation.** `res` and `felt` are in the order em,
/// explosive, kinetic, thermal; `step` is in resonance (0.06 is six points).
///
/// The types that gave up resistance have their resonance raised by up to
/// `step`, never above 1, and what they gave is shared by the others, so the
/// sum of the resonances stays. One type felt: the three others give and that
/// one gets it all. Else the two felt least give (a tie goes to the one listed
/// first) and the two felt most get half each. Nothing felt: no change.
///
/// **[A]** all of it: the client has no body for the rule. Falsified by a
/// recorded cycle-by-cycle resonance of a live hardener under one or two damage
/// types that differs.
pub fn shift(res: [f64; 4], felt: [f64; 4], step: f64) -> [f64; 4] {
    let hit = felt.iter().filter(|f| **f > 0.0).count();
    if hit == 0 || step.is_nan() || step <= 0.0 {
        return res;
    }
    let mut order = [0usize, 1, 2, 3];
    // Stable: equal amounts keep the listed order.
    order.sort_by(|a, b| felt[*a].total_cmp(&felt[*b]));
    let (donors, receivers) = order.split_at(if hit == 1 { 3 } else { 2 });
    let mut out = res;
    let mut give = [0.0; 4];
    for &d in donors {
        give[d] = step.min(1.0 - res[d]).max(0.0);
    }
    let offered: f64 = give.iter().sum();
    // No receiver goes below 0.
    let room = receivers
        .iter()
        .map(|&r| res[r].max(0.0))
        .fold(f64::INFINITY, f64::min)
        * receivers.len() as f64;
    let moved = offered.min(room);
    if moved <= 0.0 {
        return res;
    }
    for &d in donors {
        out[d] += give[d] * (moved / offered);
    }
    for &r in receivers {
        out[r] -= moved / receivers.len() as f64;
    }
    out
}

/// One running hardener.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hardener {
    character_id: i64,
    ship_id: i64,
    attrs: [i64; 4],
    /// The base resonances it has shifted to (before any modifier on the
    /// module itself, such as overload).
    res: [f64; 4],
    /// The module's values as its pilot's client was last told them.
    shown: [f64; 4],
}

/// One running energizer: `(pilot, ship)`.
type Worn = (i64, i64);

/// What [`Modules`] keeps for the running ones. Not persisted, as the running
/// effects are not.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Tracked {
    hardeners: BTreeMap<i64, Hardener>,
    energizers: BTreeMap<i64, Worn>,
}

impl Tracked {
    pub(super) fn forget(&mut self, module_id: i64) {
        self.hardeners.remove(&module_id);
        self.energizers.remove(&module_id);
    }
}

/// Put the shifted resonances of the running hardeners among `modules` into
/// `dynamic` (ascending by module id), over a mutated module's roll.
pub(crate) fn merge(w: &Registry, modules: &[ModuleInput], dynamic: &mut Dynamic) {
    let held = w.modules();
    if held.adaptive.hardeners.is_empty() {
        return;
    }
    for m in modules {
        let Some(h) = held.adaptive.hardeners.get(&m.item_id) else {
            continue;
        };
        if held.running(m.item_id).is_none() {
            continue;
        }
        let mut values: Vec<(i64, f64)> = h.attrs.into_iter().zip(h.res).collect();
        match dynamic.binary_search_by_key(&m.item_id, |&(id, _)| id) {
            Ok(i) => {
                // `Overrides::new` keeps the first of two: the shifted one.
                values.extend(dynamic[i].1.0.iter().copied());
                dynamic[i].1 = Arc::new(Overrides::new(values));
            }
            Err(i) => dynamic.insert(i, (m.item_id, Arc::new(Overrides::new(values)))),
        }
    }
}

/// The module's four values as the sheet has them, else `fallback`.
fn shown(w: &Registry, ship_id: i64, module_id: i64, h: [i64; 4], fallback: [f64; 4]) -> [f64; 4] {
    let sheet = crate::dogma::sheet(w, ship_id);
    std::array::from_fn(|i| {
        sheet
            .as_ref()
            .and_then(|s| s.module(module_id, h[i]))
            .unwrap_or(fallback[i])
    })
}

/// One module attribute of the unshifted module: its own roll, else the
/// type's, else 1.
fn base(w: &Registry, r: &Running, attribute: i64) -> f64 {
    own_attribute(w, r.module_id, r.type_id, attribute)
        .or_else(|| module_type(w, r.type_id).and_then(|t| t.attribute(attribute)))
        .unwrap_or(1.0)
}

fn felt(w: &mut Registry, ship_id: i64, layer: Layer) -> Damage {
    w.combat_mut()
        .ship_mut(ship_id)
        .map_or(Damage::ZERO, |s| s.take_felt(layer))
}

/// `r` has just started.
pub(super) fn start(w: &mut Registry, r: &Running, now: i64) {
    if r.effect.effect_id == effect::EMERGENCY_HULL_ENERGIZER {
        w.modules_mut()
            .adaptive
            .energizers
            .insert(r.module_id, (r.character_id, r.ship_id));
        crate::overheat::wear_out(w, r.module_id, now);
        return;
    }
    let Some((layer, attrs)) = hardened(r.effect.effect_id) else {
        return;
    };
    // What the layer took before the module ran does not count.
    let _ = felt(w, r.ship_id, layer);
    let res = attrs.map(|a| base(w, r, a));
    let row = Hardener {
        character_id: r.character_id,
        ship_id: r.ship_id,
        attrs,
        res,
        shown: res,
    };
    w.modules_mut().adaptive.hardeners.insert(r.module_id, row);
    // With the row in place the sheet reads these base values, so this is
    // what the module shows.
    let now_shown = shown(w, r.ship_id, r.module_id, attrs, res);
    if let Some(h) = w.modules_mut().adaptive.hardeners.get_mut(&r.module_id) {
        h.shown = now_shown;
    }
}

fn changes(h: &Hardener, module_id: i64, new: [f64; 4], at: i64, out: &mut Vec<ModulePush>) {
    for (i, value) in new.into_iter().enumerate() {
        if (value - h.shown[i]).abs() <= 1e-9 {
            continue;
        }
        out.push(ModulePush::Attribute(AttributeChange {
            to: vec![h.character_id],
            owner_id: h.character_id,
            item_id: module_id,
            attribute_id: h.attrs[i],
            time: at,
            new_value: value,
            old_value: h.shown[i],
        }));
    }
}

/// `r`'s next cycle has started at `at`: a hardener adapts to what its layer
/// took during the one that ended. The ship's resonances are told by the
/// caller, from `defended`.
pub(super) fn cycle(
    w: &mut Registry,
    r: &Running,
    at: i64,
    defended: &mut BTreeMap<(i64, i64), Vec<(i64, f64)>>,
    out: &mut Vec<ModulePush>,
) {
    let Some((layer, _)) = hardened(r.effect.effect_id) else {
        return;
    };
    let Some(mut h) = w.modules().adaptive.hardeners.get(&r.module_id).copied() else {
        return;
    };
    let took = felt(w, r.ship_id, layer);
    let step = crate::dogma::module_attribute(w, r.ship_id, r.module_id, ATTR_SHIFT)
        .unwrap_or_else(|| base(w, r, ATTR_SHIFT))
        / 100.0;
    let next = shift(
        h.res,
        [took.em, took.explosive, took.kinetic, took.thermal],
        step,
    );
    if next == h.res {
        return;
    }
    note_defense(w, defended, r);
    h.res = next;
    w.modules_mut().adaptive.hardeners.insert(r.module_id, h);
    let new = shown(w, r.ship_id, r.module_id, h.attrs, next);
    changes(&h, r.module_id, new, at, out);
    h.shown = new;
    w.modules_mut().adaptive.hardeners.insert(r.module_id, h);
}

/// Whether `character_id` is in space in `ship_id`.
fn flies(w: &Registry, character_id: i64, ship_id: i64) -> bool {
    w.roster()
        .get(character_id)
        .is_some_and(|p| p.ship_id == ship_id)
}

/// Every hardener and energizer that no longer runs, however it ended: a
/// hardener's module gets its own values back, an energizer goes offline.
pub(super) fn sweep(w: &mut Registry, now: i64, via: Via) {
    let t = &w.modules().adaptive;
    if t.hardeners.is_empty() && t.energizers.is_empty() {
        return;
    }
    let ended: Vec<(i64, Hardener)> = t
        .hardeners
        .iter()
        .filter(|(m, _)| w.modules().running(**m).is_none())
        .map(|(m, h)| (*m, *h))
        .collect();
    let spent: Vec<(i64, Worn)> = t
        .energizers
        .iter()
        .filter(|(m, _)| w.modules().running(**m).is_none())
        .map(|(m, e)| (*m, *e))
        .collect();
    let mut out = Vec::new();
    for (module_id, h) in ended {
        w.modules_mut().adaptive.hardeners.remove(&module_id);
        if !flies(w, h.character_id, h.ship_id) {
            continue;
        }
        let own = h.attrs.map(|a| {
            w.item(module_id)
                .and_then(|i| {
                    own_attribute(w, module_id, i.type_id, a)
                        .or_else(|| module_type(w, i.type_id).and_then(|t| t.attribute(a)))
                })
                .unwrap_or(1.0)
        });
        let new = shown(w, h.ship_id, module_id, h.attrs, own);
        changes(&h, module_id, new, now, &mut out);
    }
    send(w, via, out);
    for (module_id, (pilot, ship)) in spent {
        w.modules_mut().adaptive.energizers.remove(&module_id);
        let told = flies(w, pilot, ship);
        crate::overheat::burn_out_used(w, pilot, ship, module_id, told, now, via);
    }
}
