//! **Reprocessing in an Upwell structure**: the yields of the structure's
//! service module, rigs and hull, the gate that says who may use them, and
//! the tax that goes to the owner corporation.
//!
//! # The numbers are the types' own dogma rows **[V]** (`typedata` modifiers)
//!
//! - The reprocessing module carries the base yields: 2444 normal ores, 2445
//!   moon ores, 2448 ice, and 717 for everything else.
//! - A rig with effect 6674 / 6675 / 6678 **pre-assigns** its own 717 over the
//!   module's 2444 / 2445 / 2448 (operator -1): it replaces the base.
//! - A rig with effect 6673 has its 717 multiplied by `securityModifier`,
//!   which the server takes from the rig's 2355, 2356 or 2357.
//! - A hull with effect 6989 raises the module's three ore yields by its 2722
//!   percent (operator 6). It does not touch the module's 717.
//!
//! # [A]s (falsifier in each)
//!
//! - Two rigs of one class: the larger yield counts. Falsifier: a quote in a
//!   structure with two.
//! - Wormhole, Pochven and void space take the null security multiplier, a
//!   system the server has no row for the high one. Falsifier: a wormhole
//!   quote.
//! - Moon ore and ice are told apart by the item's group, every other
//!   asteroid is normal ore, and anything else takes the module's 717.
//!   Falsifier: a quote whose ore rig changes another item's yield.
//! - The service ignores a module whose yields the type data does not give:
//!   it refuses, so that nothing is consumed for no output.

use super::{Facility, structure_attrs as at};
use crate::celestial::Band;
use crate::compression::StructureRefusal;
use crate::service::Registry;
use crate::structure::Structure;
use crate::structure_profile::{SERVICE_REPROCESSING, SETTING_REPROCESSING_TAX};
use crate::typedata::TypeRow;

/// `groupIce` **[V]** (`inventorycommon/const`).
pub const GROUP_ICE: i64 = 465;
/// The group of the ancient compressed ice types **[V-data]** (the bundle's
/// typedata).
pub const GROUP_ANCIENT_COMPRESSED_ICE: i64 = 903;

/// `structureReprocessingRigSecurityModification` **[V]**.
pub const EFFECT_RIG_SECURITY: i64 = 6673;
/// `structureRigAsteroidOreYield` **[V]**.
pub const EFFECT_RIG_ORE: i64 = 6674;
/// `structureRigMoonOreYield` **[V]**.
pub const EFFECT_RIG_MOON: i64 = 6675;
/// `structureRigIceYield` **[V]**.
pub const EFFECT_RIG_ICE: i64 = 6678;
/// `refineryRefiningYieldBonus` **[V]**.
pub const EFFECT_HULL_BONUS: i64 = 6989;

/// Which of the module's yields an input refines at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OreClass {
    Normal,
    Moon,
    Ice,
    /// Everything that is not an asteroid: the module's 717.
    Other,
}

impl OreClass {
    /// The class of an item. A compressed ore keeps its ore's group.
    pub fn of(group_id: i64, category_id: i64) -> Self {
        if group_id == crate::moon::GROUP_UBIQUITOUS
            || (crate::moon::GROUP_COMMON..=crate::moon::GROUP_EXCEPTIONAL).contains(&group_id)
        {
            OreClass::Moon
        } else if group_id == GROUP_ICE || group_id == GROUP_ANCIENT_COMPRESSED_ICE {
            OreClass::Ice
        } else if category_id == crate::typedata::CATEGORY_ASTEROID {
            OreClass::Normal
        } else {
            OreClass::Other
        }
    }
}

/// The three ore classes in the order [`Facility::ores`] holds them, each with
/// the module attribute and the rig effect that names it.
const ORE_CLASSES: [(i64, i64); 3] = [
    (at::REFINING_YIELD_NORMAL_ORE, EFFECT_RIG_ORE),
    (at::REFINING_YIELD_MOON_ORE, EFFECT_RIG_MOON),
    (at::REFINING_YIELD_ICE, EFFECT_RIG_ICE),
];

/// The structure `actor` is docked in as a refinery: its yields and the rate
/// it charges them. Refused with the gate's own key when it runs no
/// reprocessing service or its profile does not grant it
/// ([`crate::compression::structure_gate`]).
pub fn facility(reg: &Registry, actor: i64) -> Result<Facility, StructureRefusal> {
    const GONE: StructureRefusal = StructureRefusal::ServiceUnavailable;
    let sid = crate::compression::structure_gate(reg, actor)?;
    let s = crate::structure::get(reg.deltas(), sid).ok_or(GONE)?;
    let types = reg
        .content()
        .try_get::<crate::typedata::Installed>()
        .ok_or(GONE)?
        .table();
    let module = crate::structure_services::fitted(reg, &s)
        .into_iter()
        .find(|f| {
            f.online
                && crate::structure_services::module_services(
                    crate::structure_services::MODULE_SERVICES,
                    f.type_id,
                )
                .contains(&SERVICE_REPROCESSING)
        })
        .and_then(|f| types.get(f.type_id))
        .ok_or(GONE)?;
    let yield_of = |attr: i64| {
        module
            .attribute(attr)
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or(GONE)
    };

    let rigs: Vec<&TypeRow> = reg
        .store()
        .contents_of(sid)
        .filter(|i| {
            crate::structure_bays::RIG_SLOTS.contains(&i.flag_id)
                && i.owner_id == s.owner_corp
                && i.singleton
        })
        .filter_map(|i| types.get(i.type_id))
        .collect();
    let security = security_attribute(reg, &s);
    let hull = types
        .get(s.type_id)
        .filter(|h| h.has_effect(EFFECT_HULL_BONUS))
        .and_then(|h| h.attribute(at::STR_REFINING_YIELD_BONUS))
        .map_or(1.0, |percent| 1.0 + percent / 100.0);

    let mut ores = [0.0; 3];
    for (out, (attr, effect)) in ores.iter_mut().zip(ORE_CLASSES) {
        let rigged = rigs
            .iter()
            .filter(|r| r.has_effect(effect))
            .filter_map(|r| {
                let own = r.attribute(at::REFINING_YIELD_MULTIPLIER)?;
                let scale = if r.has_effect(EFFECT_RIG_SECURITY) {
                    r.attribute(security).unwrap_or(1.0)
                } else {
                    1.0
                };
                Some(own * scale)
            })
            .reduce(f64::max);
        let base = match rigged {
            Some(v) => v,
            None => yield_of(attr)?,
        };
        *out = base * hull;
    }

    let tax = crate::structure_industry::rate_for(reg, &s, actor, Some(SETTING_REPROCESSING_TAX))
        // A pilot the service admits who holds no rate pays nothing **[A]**
        // (falsifier: the owner wants such a pilot refused).
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    Ok(Facility {
        efficiency: yield_of(at::REFINING_YIELD_MULTIPLIER)?,
        tax,
        ores: Some(ores),
    })
}

/// The rig attribute that scales it where `s` is.
fn security_attribute(reg: &Registry, s: &Structure) -> i64 {
    let Some(u) = reg.content().try_get::<crate::celestial::Universe>() else {
        return at::HI_SEC_MODIFIER;
    };
    if crate::pochven::is_pochven(u, s.system) {
        return at::NULL_SEC_MODIFIER;
    }
    match u.band(s.system) {
        None | Some(Band::High) => at::HI_SEC_MODIFIER,
        Some(Band::Low) => at::LOW_SEC_MODIFIER,
        Some(Band::Null | Band::Wormhole | Band::Void) => at::NULL_SEC_MODIFIER,
    }
}

/// Move the tax of a reprocess from `actor` into the Master Wallet of the
/// corporation that owns the structure `sid`: a debit in the pilot's journal
/// and a credit in the corporation's. The credit is mirrored for the economy
/// ledger, which counts the debit (a system ref), so the pair moves no money
/// into or out of the world. The caller has checked the balance covers it.
pub fn pay_tax(reg: &mut Registry, actor: i64, sid: i64, tax: f64) {
    if tax <= 0.0 {
        return;
    }
    let Some(corp) = crate::structure::get(reg.deltas(), sid).map(|s| s.owner_corp) else {
        return;
    };
    let entry = super::ENTRY_TYPE_REPROCESSING_TAX;
    reg.charge(actor, tax, entry, corp, sid);
    crate::service::corp_wallet::transfer(
        reg,
        corp,
        crate::corp_wallet::MASTER_KEY,
        tax,
        entry,
        (actor, corp),
        sid,
        true,
    );
}
