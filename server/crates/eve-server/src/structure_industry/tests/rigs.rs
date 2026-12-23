//! What fitted rigs do to a job and to the facility row. Every id, value and
//! filter is invented.

use super::*;
use crate::reprocess::structure_attrs as at;

const RIG: i64 = 9_506_001;
/// A rig whose filter names a group the fixture's product is not in.
const RIG_ELSEWHERE: i64 = 9_506_002;
/// A rig that names the attribute the hull has its own material bonus in.
const RIG_ON_HULL: i64 = 9_506_003;
const EFFECT_ON_HULL: i64 = 9_507_004;
const RIG_SIZE: f64 = 2.0;
const EFFECT_MATERIAL: i64 = 9_507_001;
const EFFECT_SECURITY: i64 = 9_507_002;
const EFFECT_ELSEWHERE: i64 = 9_507_003;
const ATTR_STR_MATERIAL: i64 = 9_508_001;
const ATTR_STR_TIME: i64 = 9_508_002;
const ATTR_STR_COST: i64 = 9_508_003;
const ATTR_STR_ELSEWHERE: i64 = 9_508_004;
const ATTR_BONUS: i64 = 9_508_010;
/// The fixture product's category, and a group nothing is in.
const PRODUCT_CATEGORY: i64 = 7;
const OTHER_GROUP: i64 = 9_509_001;
const FILTER_PRODUCT: i64 = 9_510_001;
const FILTER_OTHER: i64 = 9_510_002;
/// The rig's percent and its factors in high and null security.
const PERCENT: f64 = -20.0;
const HIGH: f64 = 1.0;
const NULL: f64 = 2.0;
/// An invented null-security system of `Universe::fixture`.
const NULL_SYSTEM: i64 = 39_000_003;

pub(super) fn rows() -> String {
    let mut out = String::new();
    for (effect, dsts) in [
        (
            EFFECT_MATERIAL,
            &[ATTR_STR_MATERIAL, ATTR_STR_TIME, ATTR_STR_COST][..],
        ),
        (EFFECT_ELSEWHERE, &[ATTR_STR_ELSEWHERE][..]),
        (EFFECT_ON_HULL, &[ATTR_MATERIAL][..]),
    ] {
        out.push_str(&format!(
            "effect\t{effect}\t0\t0\t0\t0\t0\t0\t0\tinvented{effect}\t\n"
        ));
        for dst in dsts {
            out.push_str(&format!(
                "modifier\t{effect}\tstructureID\tItemModifier\t{dst}\t{ATTR_BONUS}\t6\t\t\n"
            ));
        }
    }
    out.push_str(&format!(
        "effect\t{EFFECT_SECURITY}\t0\t0\t0\t0\t0\t0\t0\tinventedSecurity\t\n\
         modifier\t{EFFECT_SECURITY}\titemID\tItemModifier\t{ATTR_BONUS}\t{ATTR_SECURITY_MODIFIER}\t4\t\t\n"
    ));
    for attr in [
        ATTR_STR_MATERIAL,
        ATTR_STR_TIME,
        ATTR_STR_COST,
        ATTR_STR_ELSEWHERE,
    ] {
        out.push_str(&format!("attribute\t{attr}\t1.0\tinvented{attr}\n"));
    }
    for (rig, effect) in [
        (RIG, EFFECT_MATERIAL),
        (RIG_ELSEWHERE, EFFECT_ELSEWHERE),
        (RIG_ON_HULL, EFFECT_ON_HULL),
    ] {
        out.push_str(&format!(
            "type\t{rig}\t{GROUP_MODULE}\t{}\t1\t1\t5.0\t0.0\t0.0\t1.0\t0\t{},{effect},{EFFECT_SECURITY}\t{ATTR_BONUS}={PERCENT:.1};{}={HIGH:.1};{}={NULL:.1};{}={NULL:.1};{ATTR_SECURITY_MODIFIER}=1.0;{}={RIG_SIZE:.1}\tInvented Rig {rig}\n",
            ss::CATEGORY_STRUCTURE_MODULE,
            crate::rigs::EFFECT_RIG_SLOT,
            at::HI_SEC_MODIFIER,
            at::LOW_SEC_MODIFIER,
            at::NULL_SEC_MODIFIER,
            crate::rigs::ATTR_RIG_SIZE,
        ));
    }
    out
}

pub(super) fn sources(table: &mut industry::Table) {
    let kinds = [
        (industry::ModKind::Material, ATTR_STR_MATERIAL),
        (industry::ModKind::Time, ATTR_STR_TIME),
        (industry::ModKind::Cost, ATTR_STR_COST),
    ];
    table.modifier_sources.insert(
        RIG,
        kinds
            .iter()
            .map(|(kind, attr)| source(MANUFACTURING, *kind, *attr, FILTER_PRODUCT))
            .collect(),
    );
    table.modifier_sources.insert(
        RIG_ELSEWHERE,
        vec![source(
            MANUFACTURING,
            industry::ModKind::Material,
            ATTR_STR_ELSEWHERE,
            FILTER_OTHER,
        )],
    );
    table.modifier_sources.insert(
        RIG_ON_HULL,
        vec![source(
            MANUFACTURING,
            industry::ModKind::Material,
            ATTR_MATERIAL,
            FILTER_PRODUCT,
        )],
    );
    table
        .target_filters
        .insert(FILTER_PRODUCT, (vec![PRODUCT_CATEGORY], vec![]));
    table
        .target_filters
        .insert(FILTER_OTHER, (vec![], vec![OTHER_GROUP]));
}

/// A rig of `type_id` in the structure's rig slot `flag`.
fn put_rig(reg: &mut Registry, type_id: i64, flag: i64) -> i64 {
    reg.apply_items(&[Edit::CreateAssembled {
        type_id,
        to: Slot::new(CORP, SID, flag),
    }])
    .expect("a rig")
    .iter()
    .find_map(|c| match c {
        crate::item::Change::Created { item_id, .. } => Some(*item_id),
        _ => None,
    })
    .expect("its id")
}

fn multipliers(reg: &Registry, product: Option<(i64, i64)>) -> (f64, f64, f64) {
    facility_of(reg, BOSS)
        .expect("facility")
        .multipliers(MANUFACTURING, product)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn material(i: &industry::Install) -> i64 {
    i.materials
        .iter()
        .find(|m| m.type_id == TRITANIUM)
        .map(|m| m.quantity)
        .expect("tritanium")
}

#[test]
fn a_rig_changes_the_jobs_it_names_on_top_of_the_hull() {
    let mut reg = world();
    fit_the_plant(&mut reg);
    let product = Some((PRODUCT_CATEGORY, 1));
    let hull = multipliers(&reg, product);
    let before = plan_for(&mut reg, BOSS, 1, MANUFACTURING).expect("installs");
    put_rig(&mut reg, RIG, 92);
    put_rig(&mut reg, RIG_ELSEWHERE, 93);
    let rig = 1.0 + PERCENT * HIGH / 100.0;
    let with = multipliers(&reg, product);
    assert!(close(with.0, hull.0 * rig), "{with:?}");
    assert!(
        close(with.1, hull.1 * rig),
        "the other group's rig adds nothing"
    );
    assert!(close(with.2, hull.2 * rig), "{with:?}");
    // A product outside the filter has the hull's terms alone.
    assert_eq!(multipliers(&reg, Some((PRODUCT_CATEGORY + 1, 1))), hull);
    let after = plan_for(&mut reg, BOSS, 1, MANUFACTURING).expect("installs");
    assert!(after.job.time_in_seconds < before.job.time_in_seconds);
    assert!(material(&after) < material(&before));
    assert!(after.cost.cost < before.cost.cost);
}

#[test]
fn the_security_band_scales_a_rigs_bonus() {
    let mut reg = world();
    fit_the_plant(&mut reg);
    put_rig(&mut reg, RIG, 92);
    let s = structure::get(reg.deltas(), SID).expect("the structure");
    let amount = |reg: &Registry, system: i64| {
        let mut s = s.clone();
        s.system = system;
        rig_terms(reg, &s).first().expect("a term").amount
    };
    assert!(close(amount(&reg, SYSTEM), 1.0 + PERCENT * HIGH / 100.0));
    assert!(close(
        amount(&reg, NULL_SYSTEM),
        1.0 + PERCENT * NULL / 100.0
    ));
}

#[test]
fn the_row_carries_the_rigs_tuples_and_a_removed_rig_leaves_jobs_alone() {
    let mut reg = world();
    fit_the_plant(&mut reg);
    let rig = put_rig(&mut reg, RIG, 92);
    let id = install_job(&mut reg);
    let job = *reg
        .jobs()
        .all()
        .iter()
        .find(|j| j.job_id == id)
        .expect("job");
    let row = row_of(&mut reg, BOSS);
    let activities = crate::pyutil::dict_get(&row, b"activities")
        .cloned()
        .expect("key");
    let kv = activities.dict_as_kv().expect("a dict");
    let PyValue::Tuple(six) = kv[0].1 else {
        panic!("a 6-tuple")
    };
    let expected = PyValue::Tuple(vec![
        PyValue::Real(1.0 + PERCENT * HIGH / 100.0),
        PyValue::Int(PRODUCT_CATEGORY),
        PyValue::None,
        PyValue::None,
        PyValue::Int(11),
    ]);
    for list in &six[..3] {
        let PyValue::List(rows) = list else {
            panic!("a list")
        };
        assert!(rows.contains(&expected), "{rows:?}");
    }
    reg.apply_items(&[Edit::Destroy { item_id: rig }])
        .expect("destroyed");
    assert!(
        facility_of(&reg, BOSS)
            .expect("facility")
            .structure
            .unwrap()
            .rigs
            .is_empty()
    );
    let kept = *reg
        .jobs()
        .all()
        .iter()
        .find(|j| j.job_id == id)
        .expect("job");
    assert_eq!(kept, job);
}

#[test]
fn a_rig_on_the_hulls_own_attribute_does_not_count_the_hull_twice() {
    let mut reg = world();
    fit_the_plant(&mut reg);
    let product = Some((PRODUCT_CATEGORY, 1));
    let hull = multipliers(&reg, product);
    put_rig(&mut reg, RIG_ON_HULL, 92);
    let with = multipliers(&reg, product);
    assert!(
        close(with.1, hull.1 * (1.0 + PERCENT * HIGH / 100.0)),
        "{with:?}"
    );
    assert_eq!((with.0, with.2), (hull.0, hull.2));
}

/// One `invbroker` call of BOSS's on the structure's inventory.
fn inventory(reg: &mut Registry, method: &str, args: &[PyValue], flag: Option<i64>) {
    let bound = PyValue::Tuple(vec![PyValue::Int(SID), PyValue::None]);
    let kwargs = flag.map_or_else(Vec::new, |f| {
        crate::pyutil::pypairs(vec![("flag", PyValue::Int(f))])
    });
    reg.dispatch(&Request {
        service: "invbroker::inventory",
        method,
        args,
        kwargs: &kwargs,
        bind_params: Some(&bound),
        actor: Some(BOSS),
    })
    .expect("answered");
}

#[test]
fn a_rig_fitted_by_the_client_changes_new_jobs_until_it_is_destroyed() {
    let mut reg = world();
    fit_the_plant(&mut reg);
    at_the_controls(&mut reg);
    let product = Some((PRODUCT_CATEGORY, 1));
    let hull = multipliers(&reg, product);
    let before = plan_for(&mut reg, BOSS, 1, MANUFACTURING).expect("installs");
    let item = reg
        .apply_items(&[Edit::Create {
            type_id: RIG,
            quantity: 1,
            to: Slot::new(BOSS, SID, crate::model::FLAG_HANGAR),
        }])
        .expect("a rig")
        .iter()
        .find_map(|c| match c {
            crate::item::Change::Created { item_id, .. } => Some(*item_id),
            _ => None,
        })
        .expect("its id");
    let args = [PyValue::Int(item), PyValue::Int(SID)];
    inventory(&mut reg, "Add", &args, Some(92));
    assert_eq!(reg.item(item).expect("fitted").flag_id, 92);
    let with = plan_for(&mut reg, BOSS, 1, MANUFACTURING).expect("installs");
    assert!(with.job.time_in_seconds < before.job.time_in_seconds);
    assert!(material(&with) < material(&before));
    assert!(with.cost.cost < before.cost.cost);
    inventory(&mut reg, "DestroyFitting", &args[..1], None);
    assert!(reg.item(item).is_none());
    assert_eq!(multipliers(&reg, product), hull);
    let after = plan_for(&mut reg, BOSS, 1, MANUFACTURING).expect("installs");
    assert_eq!(after.job.time_in_seconds, before.job.time_in_seconds);
    assert_eq!(material(&after), material(&before));
    assert_eq!(after.cost.cost, before.cost.cost);
}
