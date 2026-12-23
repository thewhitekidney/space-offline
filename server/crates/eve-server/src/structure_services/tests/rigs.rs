//! Structure rigs: fitting, the refusals, and removal, through the client's
//! calls. Every id is invented.

use super::*;
use crate::rigs::{ATTR_CALIBRATION, ATTR_RIG_SIZE, ATTR_UPGRADE_COST, EFFECT_RIG_SLOT};
use crate::typedata::attr::RIG_SLOTS;

const RIG: i64 = 9_406_001;
const RIG_WRONG_SIZE: i64 = 9_406_002;
const RIG_HEAVY: i64 = 9_406_003;
const RIG_FLAG: i64 = 92;

fn rig_row(id: i64, size: i64, cost: f64) -> String {
    format!(
        "type\t{id}\t{GROUP_MODULE}\t{CATEGORY_STRUCTURE_MODULE}\t1\t1\t5.0\t0.0\t0.0\t1.0\t0\t{EFFECT_RIG_SLOT}\t{ATTR_RIG_SIZE}={size}.0;{ATTR_UPGRADE_COST}={cost:.1}\tInvented Rig {id}\n"
    )
}

/// The invented hull with three rig slots, size 2 and 100 calibration.
fn rig_world() -> Registry {
    let mut c = content(false);
    let mut rows = crate::typedata::FIXTURE.to_owned();
    rows.push_str(&format!(
        "type\t{HULL}\t{HULL_GROUP}\t65\t1\t1\t10.0\t0.0\t1000.0\t20000.0\t0\t\t{RIG_SLOTS}=3.0;{ATTR_CALIBRATION}=100.0;{ATTR_RIG_SIZE}=2.0\tInvented Hull\n"
    ));
    rows.push_str(&rig_row(RIG, 2, 25.0));
    rows.push_str(&rig_row(RIG_WRONG_SIZE, 3, 1.0));
    rows.push_str(&rig_row(RIG_HEAVY, 2, 80.0));
    let table = crate::typedata::Table::parse(&rows).expect("rows parse");
    c.insert("typedata", crate::typedata::Installed::build(table));
    let mut reg = world_with(c);
    dock(&mut reg, BOSS);
    take_control(&mut reg, BOSS);
    let _ = reg.take_pending();
    reg
}

fn add(reg: &mut Registry, item: i64, flag: i64) -> Result<PyValue, ServiceError> {
    let bound = PyValue::Tuple(vec![PyValue::Int(SID), PyValue::None]);
    call(
        reg,
        BOSS,
        "invbroker::inventory",
        "Add",
        &[PyValue::Int(item), PyValue::Int(SID)],
        Some(&bound),
        &crate::pyutil::pypairs(vec![("flag", PyValue::Int(flag))]),
    )
}

fn destroy_fitting(reg: &mut Registry, who: i64, item: i64) -> Result<PyValue, ServiceError> {
    let bound = PyValue::Tuple(vec![PyValue::Int(SID), PyValue::None]);
    call(
        reg,
        who,
        "invbroker::inventory",
        "DestroyFitting",
        &[PyValue::Int(item)],
        Some(&bound),
        &[],
    )
}

fn units(reg: &Registry, type_id: i64) -> usize {
    reg.store()
        .items()
        .iter()
        .filter(|i| i.type_id == type_id)
        .count()
}

#[test]
fn a_rig_fits_a_rig_slot_and_removing_it_destroys_it() {
    let mut reg = rig_world();
    let item = grant(&mut reg, BOSS, RIG);
    add(&mut reg, item, RIG_FLAG).expect("fitted");
    let i = reg.item(item).unwrap();
    assert_eq!(
        (i.location_id, i.flag_id, i.singleton),
        (SID, RIG_FLAG, true)
    );
    assert_eq!(i.owner_id, CORP);
    // The structure's dogma lists it, and it is listed for the fitting window.
    assert_eq!(info_entries(&reg, SID).len(), 1);
    // It never goes back to a hangar.
    assert!(add(&mut reg, item, crate::model::FLAG_HANGAR).is_err());
    assert_eq!(reg.item(item).unwrap().flag_id, RIG_FLAG);
    destroy_fitting(&mut reg, BOSS, item).expect("destroyed");
    assert!(reg.item(item).is_none());
    assert_eq!(units(&reg, RIG), 0);
}

#[test]
fn the_autofit_takes_the_next_slot_and_a_fourth_rig_is_refused() {
    let mut reg = rig_world();
    let items: Vec<i64> = (0..4).map(|_| grant(&mut reg, BOSS, RIG)).collect();
    for item in &items[..3] {
        add(&mut reg, *item, crate::fitting::FLAG_AUTOFIT).expect("fitted");
    }
    let flags: Vec<i64> = items[..3]
        .iter()
        .map(|i| reg.item(*i).unwrap().flag_id)
        .collect();
    assert_eq!(flags, [92, 93, 94]);
    assert_eq!(
        key(&add(&mut reg, items[3], crate::fitting::FLAG_AUTOFIT)),
        "NoFreeShipSlots"
    );
    assert_eq!(reg.item(items[3]).unwrap().owner_id, BOSS);
    assert_eq!(units(&reg, RIG), 4);
}

#[test]
fn a_rig_of_another_size_or_over_the_calibration_is_refused() {
    let mut reg = rig_world();
    let wrong = grant(&mut reg, BOSS, RIG_WRONG_SIZE);
    assert_eq!(
        key(&add(&mut reg, wrong, RIG_FLAG)),
        "CannotFitRigWrongSize"
    );
    let heavy = grant(&mut reg, BOSS, RIG_HEAVY);
    let light = grant(&mut reg, BOSS, RIG);
    add(&mut reg, light, RIG_FLAG).expect("fitted");
    assert_eq!(
        key(&add(&mut reg, heavy, RIG_FLAG + 1)),
        "NotEnoughUpgradeCapacity"
    );
    for item in [wrong, heavy] {
        let i = reg.item(item).unwrap();
        assert_eq!((i.owner_id, i.flag_id), (BOSS, crate::model::FLAG_HANGAR));
    }
}

#[test]
fn a_rig_needs_the_right_to_fit_and_to_remove() {
    let mut reg = rig_world();
    let item = grant(&mut reg, BOSS, RIG);
    add(&mut reg, item, RIG_FLAG).expect("fitted");
    // A corporation member with no role, at the controls.
    take_control_released(&mut reg);
    dock(&mut reg, PAL);
    take_control(&mut reg, PAL);
    assert_eq!(
        key(&destroy_fitting(&mut reg, PAL, item)),
        "CrpAccessDenied"
    );
    let spare = grant(&mut reg, PAL, RIG);
    assert_eq!(key(&fit(&mut reg, PAL, SID, spare, 93)), "CrpAccessDenied");
    // Not at the controls at all.
    assert!(destroy_fitting(&mut reg, BOSS, item).is_err());
    assert_eq!(reg.item(item).unwrap().flag_id, RIG_FLAG);
    assert_eq!(units(&reg, RIG), 2);
}

#[test]
fn an_unanchor_destroys_the_rigs() {
    let mut reg = rig_world();
    let item = grant(&mut reg, BOSS, RIG);
    add(&mut reg, item, RIG_FLAG).expect("fitted");
    crate::structure_bays::destroy_rigs(&mut reg, SID);
    assert_eq!(units(&reg, RIG), 0);
}
