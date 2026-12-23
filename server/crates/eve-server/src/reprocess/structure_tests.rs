//! Reprocessing in a structure through `reprocessingSvc`. Every id, yield,
//! multiplier and price is invented; the Standup Reprocessing Facility's type,
//! the effects and the attributes are the protocol's, named by their
//! constants.

use super::structure::*;
use super::structure_attrs as at;
use super::{ENTRY_TYPE_REPROCESSING_TAX, fixture, floor_yield, multiplier_for};
use crate::item::{Edit, Slot};
use crate::model::{Character, SandboxConfig};
use crate::owner_groups as og;
use crate::pyutil::dict_get;
use crate::service::{Registry, Request, ServiceError};
use crate::structure::{self, Structure};
use crate::structure_profile::{self as sp, SETTING_REPROCESSING_TAX};
use crate::structure_services as ss;
use eve_marshal::PyValue;

const BOSS: i64 = 7;
const GUEST: i64 = 8;
const CORP: i64 = 11;
const GUEST_CORP: i64 = 12;
const SID: i64 = 9_502_100;
const HULL: i64 = 9_502_001;

const HIGH: i64 = 30_009_001;
const LOW: i64 = 30_009_002;
const NULL: i64 = 30_009_003;

const RIG_ORE: i64 = 9_503_001;
const RIG_MOON: i64 = 9_503_002;
const RIG_ICE: i64 = 9_503_003;
const RIG_ORE_BETTER: i64 = 9_503_004;

const BASE_NORMAL: f64 = 0.40;
const BASE_MOON: f64 = 0.41;
const BASE_ICE: f64 = 0.42;
const BASE_OTHER: f64 = 0.30;
const HULL_PERCENT: f64 = 10.0;
const RIG_YIELD: f64 = 0.60;
const RIG_YIELD_BETTER: f64 = 0.65;
const SEC_HIGH: f64 = 1.0;
const SEC_LOW: f64 = 1.1;
const SEC_NULL: f64 = 1.2;
const GUEST_PERCENT: f64 = 4.0;
const BALANCE: f64 = 1_000_000.0;
const UNITS: i64 = 1_000;

fn output() -> i64 {
    crate::item::SPAWNABLE
        .iter()
        .find(|t| !t.singleton)
        .expect("SPAWNABLE has a stackable type")
        .type_id
}

fn rig_row(id: i64, effect: i64, own: f64) -> String {
    format!(
        "type\t{id}\t9504002\t{}\t1\t1\t5.0\t0.0\t0.0\t1.0\t0\t{EFFECT_RIG_SECURITY},{effect}\t{}={own};{}={SEC_HIGH};{}={SEC_LOW};{}={SEC_NULL}\tInvented Rig {id}\n",
        ss::CATEGORY_STRUCTURE_MODULE,
        at::REFINING_YIELD_MULTIPLIER,
        at::HI_SEC_MODIFIER,
        at::LOW_SEC_MODIFIER,
        at::NULL_SEC_MODIFIER,
    )
}

fn universe() -> crate::celestial::Universe {
    let row = |id: i64, sec: f64| {
        format!("{id}\t19990001\t29000001\t\t\t{sec}\t\t0\t0\t0\t0\t0\t0\t\t0\t\t\tFixture {id}")
    };
    crate::celestial::Universe::parse(
        &[row(HIGH, 0.9), row(LOW, 0.3), row(NULL, -0.5)],
        &["19990001\t\t\t\t\tFixture region".to_owned()],
        &["29000001\t19990001\t\t\t\tFixture constellation".to_owned()],
    )
    .expect("the invented rows parse")
}

/// `module_yields` is the module row's attribute text.
fn content(module_yields: &str) -> crate::content::Content {
    let mut c = crate::content::Content::fixture();
    let mut rows = crate::typedata::FIXTURE.to_owned();
    rows.push_str(&format!(
        "type\t{HULL}\t9501001\t65\t1\t1\t10.0\t0.0\t1000.0\t20000.0\t0\t{EFFECT_HULL_BONUS}\t{}=100.0;{}=100.0;{}=2.0;{}={HULL_PERCENT}\tInvented Refinery\n",
        ss::ATTR_CPU_OUTPUT,
        ss::ATTR_POWER_OUTPUT,
        ss::ATTR_SERVICE_SLOTS,
        at::STR_REFINING_YIELD_BONUS,
    ));
    rows.push_str(&format!(
        "type\t{}\t9504001\t{}\t1\t1\t5.0\t0.0\t0.0\t1.0\t0\t{}\t{}=10.0;{}=10.0;{module_yields}\tInvented Facility\n",
        ss::TYPE_STANDUP_REPROCESSING_FACILITY,
        ss::CATEGORY_STRUCTURE_MODULE,
        ss::EFFECT_SERVICE_SLOT,
        ss::ATTR_CPU,
        ss::ATTR_POWER,
    ));
    rows.push_str(&rig_row(RIG_ORE, EFFECT_RIG_ORE, RIG_YIELD));
    rows.push_str(&rig_row(RIG_MOON, EFFECT_RIG_MOON, RIG_YIELD));
    rows.push_str(&rig_row(RIG_ICE, EFFECT_RIG_ICE, RIG_YIELD));
    rows.push_str(&rig_row(RIG_ORE_BETTER, EFFECT_RIG_ORE, RIG_YIELD_BETTER));
    let table = crate::typedata::Table::parse(&rows).expect("rows parse");
    c.insert("typedata", crate::typedata::Installed::build(table));
    c.insert("universe", universe());
    c.insert("reprocess", super::fixture_with_output(output()));
    c
}

fn yields() -> String {
    format!(
        "{}={BASE_NORMAL};{}={BASE_MOON};{}={BASE_ICE};{}={BASE_OTHER}",
        at::REFINING_YIELD_NORMAL_ORE,
        at::REFINING_YIELD_MOON_ORE,
        at::REFINING_YIELD_ICE,
        at::REFINING_YIELD_MULTIPLIER,
    )
}

/// BOSS of the owner corporation and GUEST of another, both docked in the
/// corporation's structure in `system`, which has its facility fitted and
/// online; the profile grants GUEST reprocessing at [`GUEST_PERCENT`].
fn world_with(system: i64, module_yields: &str) -> Registry {
    let ch = |id: i64, corp: i64| Character {
        character_id: id,
        corporation_id: corp,
        solar_system_id: Some(system),
        station_id: Some(SID),
        ship_id: 1_000 + id,
        ship_type_id: crate::service::TYPE_CAPSULE,
        balance: BALANCE,
        ..Character::default()
    };
    let mut reg = Registry::new(SandboxConfig {
        characters: vec![ch(BOSS, CORP), ch(GUEST, GUEST_CORP)],
        ..SandboxConfig::default()
    })
    .with_content(std::sync::Arc::new(content(module_yields)));
    enrol(&mut reg);
    let profile = sp::ensure_default(&mut reg, CORP);
    let env = structure::Env::new(crate::pyutil::filetime_now());
    let mut s = Structure::anchored(
        SID, HULL, CORP, system, [0.0; 3], 0.0, "Invented", profile, &env,
    );
    s.set_state(structure::State::ShieldVulnerable, &env);
    structure::put(reg.deltas_mut(), &s);
    let said = ss::gm_fit(
        &mut reg,
        BOSS,
        SID,
        ss::TYPE_STANDUP_REPROCESSING_FACILITY,
        crate::pyutil::filetime_now(),
    );
    assert!(said.contains("online"), "{said}");
    grant(&mut reg, &[(GUEST_CORP, GUEST_PERCENT)]);
    let _ = reg.take_pending();
    reg
}

fn world() -> Registry {
    world_with(HIGH, &yields())
}

fn enrol(reg: &mut Registry) {
    reg.corporations_mut()
        .enrol_for_test(BOSS, CORP, crate::corp_roles::CORP_ROLE_DIRECTOR);
    reg.corporations_mut().enrol_for_test(GUEST, GUEST_CORP, 0);
}

/// Replace the profile's rows with a reprocessing row per `(corp, percent)`.
fn grant(reg: &mut Registry, rows: &[(i64, f64)]) {
    let pid = sp::ensure_default(reg, CORP);
    let mut settings = Vec::new();
    for (i, (corp, value)) in rows.iter().enumerate() {
        let group =
            og::create_for(reg, CORP, &format!("ore {i}"), "", &[(*corp, og::MEMBER)]).group_id;
        settings.push((SETTING_REPROCESSING_TAX, group, *value));
    }
    sp::save_settings(reg.deltas_mut(), pid, &settings);
}

fn rig(reg: &mut Registry, type_id: i64, slot: usize) {
    let flag = *crate::structure_bays::RIG_SLOTS.start() + slot as i64;
    reg.apply_items(&[Edit::CreateAssembled {
        type_id,
        to: Slot::new(CORP, SID, flag),
    }])
    .expect("the rig is created");
}

/// A stack in `owner`'s structure hangar, of an invented type with the given
/// group and category.
fn seed(reg: &mut Registry, type_id: i64, owner: i64, group_id: i64, category_id: i64) -> i64 {
    let mut snap = reg.to_snapshot();
    let id = snap
        .items
        .iter()
        .map(|i| i.item_id)
        .max()
        .unwrap_or(crate::item::MIN_PLAYER_ITEM)
        .max(snap.next_item_id)
        + 1;
    snap.items.push(crate::item::Item {
        item_id: id,
        type_id,
        owner_id: owner,
        location_id: SID,
        flag_id: crate::model::FLAG_HANGAR,
        quantity: UNITS,
        group_id,
        category_id,
        singleton: false,
    });
    snap.next_item_id = id + 1;
    reg.apply_snapshot(snap);
    // The snapshot's load reconciles characters against its own corporation
    // records, which the test's enrolment is not part of.
    for (who, corp) in [(BOSS, CORP), (GUEST, GUEST_CORP)] {
        reg.character_mut(who).expect("character").corporation_id = corp;
    }
    enrol(reg);
    id
}

fn ore(reg: &mut Registry, owner: i64, group_id: i64) -> i64 {
    seed(
        reg,
        fixture::ORE,
        owner,
        group_id,
        crate::typedata::CATEGORY_ASTEROID,
    )
}

const PLAIN_GROUP: i64 = 9_505_001;

fn call(reg: &mut Registry, who: i64, method: &str, id: i64) -> Result<PyValue, ServiceError> {
    let ids = PyValue::List(vec![PyValue::Int(id)]);
    let args = match method {
        "GetQuotes" => vec![ids, PyValue::Int(0)],
        _ => vec![
            ids,
            PyValue::Int(0),
            PyValue::Int(0),
            PyValue::None,
            PyValue::None,
        ],
    };
    reg.dispatch(&Request {
        service: "reprocessingSvc",
        method,
        args: &args,
        kwargs: &[],
        bind_params: None,
        actor: Some(who),
    })
}

/// What `GetQuotes` says for one item.
struct Quoted {
    tax: f64,
    efficiency: f64,
    received: i64,
    isk: f64,
}

fn attr<'a>(v: &'a PyValue, key: &[u8]) -> &'a PyValue {
    match v {
        PyValue::Instance { state, .. } => dict_get(state, key),
        other => dict_get(other, key),
    }
    .expect("the attribute")
}

fn real(v: &PyValue) -> f64 {
    match v {
        PyValue::Real(r) => *r,
        other => panic!("not a float: {other:?}"),
    }
}

fn quoted(reg: &mut Registry, who: i64, id: i64) -> Quoted {
    let answer = call(reg, who, "GetQuotes", id).expect("quotes");
    let PyValue::Tuple(t) = answer else {
        panic!("not a tuple: {answer:?}");
    };
    let PyValue::Dict(quotes) = &t[2] else {
        panic!("no quotes: {t:?}");
    };
    let quote = &quotes.first().expect("one quote").0;
    let PyValue::List(lines) = attr(quote, b"recoverables") else {
        panic!("no recoverables");
    };
    let PyValue::Int(received) = attr(&lines[0], b"client") else {
        panic!("no quantity");
    };
    let type_id = reg.store().get(id).expect("the stack").type_id;
    let PyValue::Dict(efficiencies) = &t[1] else {
        panic!("no efficiencies");
    };
    let efficiency = efficiencies
        .iter()
        .find(|(_, k)| *k == PyValue::Int(type_id))
        .map(|(v, _)| real(v))
        .expect("the type's efficiency");
    assert_eq!(efficiency, real(attr(quote, b"efficiency")));
    Quoted {
        tax: real(&t[0]),
        efficiency,
        received: *received,
        isk: real(attr(quote, b"totalISKCost")),
    }
}

/// The yield before skills, times the pilot's own multiplier for the type.
fn with_skills(reg: &Registry, who: i64, type_id: i64, facility: f64) -> f64 {
    let t = reg.content().get::<super::Table>();
    (facility * multiplier_for(t, type_id, reg.skills_for(Some(who)), &[])).min(1.0)
}

fn hulled(base: f64) -> f64 {
    base * (1.0 + HULL_PERCENT / 100.0)
}

fn assert_yield(reg: &mut Registry, id: i64, facility: f64) {
    let type_id = reg.store().get(id).expect("the stack").type_id;
    let want = with_skills(reg, BOSS, type_id, facility);
    let got = quoted(reg, BOSS, id).efficiency;
    assert!((got - want).abs() < 1e-9, "{got} is not {want}");
}

fn balance(reg: &Registry, who: i64) -> f64 {
    reg.character(who).expect("character").balance
}

fn held(reg: &Registry, owner: i64, type_id: i64) -> i64 {
    reg.store()
        .contents_of(SID)
        .filter(|i| i.owner_id == owner && i.type_id == type_id)
        .map(|i| i.quantity)
        .sum()
}

fn tax_rows(reg: &Registry) -> Vec<(i64, f64)> {
    reg.journal()
        .entries()
        .iter()
        .filter(|e| e.entry_type_id == ENTRY_TYPE_REPROCESSING_TAX)
        .map(|e| (e.wallet(), e.amount))
        .collect()
}

fn raised_key(e: &ServiceError) -> String {
    ss::error_key(e)
}

/// The refusal both calls raise, with the stack, the wallet and the journals
/// left alone.
fn assert_refused(reg: &mut Registry, who: i64, id: i64, key: &str) {
    for method in ["GetQuotes", "Reprocess"] {
        let e = call(reg, who, method, id).expect_err("refused");
        assert_eq!(raised_key(&e), key, "{method}");
    }
    assert_eq!(reg.store().get(id).expect("the ore stays").quantity, UNITS);
    assert_eq!(held(reg, who, output()), 0);
    assert_eq!(balance(reg, who), BALANCE);
    assert!(tax_rows(reg).is_empty());
    assert_eq!(crate::corp_wallet::total(reg.deltas(), CORP), 0);
}

#[test]
fn the_module_gives_the_base_yields_and_the_hull_raises_the_ore_ones() {
    let mut reg = world();
    for (group, base) in [
        (PLAIN_GROUP, BASE_NORMAL),
        (crate::moon::GROUP_UBIQUITOUS, BASE_MOON),
        (crate::moon::GROUP_EXCEPTIONAL, BASE_MOON),
        (GROUP_ICE, BASE_ICE),
        (GROUP_ANCIENT_COMPRESSED_ICE, BASE_ICE),
    ] {
        let id = ore(&mut reg, BOSS, group);
        assert_yield(&mut reg, id, hulled(base));
    }
    // A module has no ore class: the module's own number, with no hull bonus.
    let id = seed(&mut reg, fixture::MODULE, BOSS, PLAIN_GROUP, 7);
    assert_yield(&mut reg, id, BASE_OTHER);
}

#[test]
fn a_rig_replaces_the_base_of_its_class_in_each_band() {
    let groups = [
        (RIG_ORE, PLAIN_GROUP),
        (RIG_MOON, crate::moon::GROUP_COMMON),
        (RIG_ICE, GROUP_ICE),
    ];
    let bases = [BASE_NORMAL, BASE_MOON, BASE_ICE];
    for (system, security) in [(HIGH, SEC_HIGH), (LOW, SEC_LOW), (NULL, SEC_NULL)] {
        for (rigged, (rig_type, _)) in groups.iter().enumerate() {
            let mut reg = world_with(system, &yields());
            rig(&mut reg, *rig_type, 0);
            for (class, (_, group)) in groups.iter().enumerate() {
                let id = ore(&mut reg, BOSS, *group);
                let base = if class == rigged {
                    RIG_YIELD * security
                } else {
                    bases[class]
                };
                assert_yield(&mut reg, id, hulled(base));
            }
        }
    }
}

/// Two rigs of one class: the slot order does not change the yield.
#[test]
fn two_rigs_of_a_class_yield_the_same_in_either_slot_order() {
    let mut seen = Vec::new();
    for order in [[RIG_ORE, RIG_ORE_BETTER], [RIG_ORE_BETTER, RIG_ORE]] {
        let mut reg = world();
        for (slot, type_id) in order.into_iter().enumerate() {
            rig(&mut reg, type_id, slot);
        }
        let id = ore(&mut reg, BOSS, PLAIN_GROUP);
        seen.push(quoted(&mut reg, BOSS, id).efficiency);
    }
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn a_member_pays_nothing_and_gets_what_was_quoted() {
    let mut reg = world();
    let id = ore(&mut reg, BOSS, PLAIN_GROUP);
    let q = quoted(&mut reg, BOSS, id);
    assert_eq!((q.tax, q.isk), (0.0, 0.0));
    call(&mut reg, BOSS, "Reprocess", id).expect("refines");
    assert!(reg.store().get(id).is_none(), "the stack is consumed");
    assert_eq!(held(&reg, BOSS, output()), q.received);
    assert_eq!(balance(&reg, BOSS), BALANCE);
    assert!(tax_rows(&reg).is_empty());
    assert_eq!(crate::corp_wallet::total(reg.deltas(), CORP), 0);
}

#[test]
fn a_guests_tax_reaches_the_owner_corporation_and_both_journals_agree() {
    let mut reg = world();
    let id = ore(&mut reg, GUEST, PLAIN_GROUP);
    let q = quoted(&mut reg, GUEST, id);
    assert!((q.tax - GUEST_PERCENT / 100.0).abs() < 1e-12);
    let per_portion = reg
        .content()
        .get::<super::Table>()
        .materials(fixture::ORE)
        .to_vec();
    let portions = UNITS
        / reg
            .content()
            .get::<super::Table>()
            .portion_size(fixture::ORE);
    assert_eq!(
        q.received,
        floor_yield(per_portion[0].1 * portions, q.efficiency)
    );
    assert!(q.isk > 0.0, "the fixture output is priced");

    call(&mut reg, GUEST, "Reprocess", id).expect("refines");
    assert!(reg.store().get(id).is_none());
    assert_eq!(held(&reg, GUEST, output()), q.received);
    let paid = BALANCE - balance(&reg, GUEST);
    assert!((paid - q.isk).abs() < 1e-6, "{paid} is not {}", q.isk);
    let cents = crate::corp_wallet::to_cents(q.isk);
    assert_eq!(crate::corp_wallet::total(reg.deltas(), CORP), cents);
    let corp_rows: Vec<(i64, i64, i64, i64)> = crate::corp_wallet::all_rows(reg.deltas(), CORP)
        .iter()
        .map(|r| (r.ref_type, r.owner1, r.owner2, r.amount))
        .collect();
    assert_eq!(
        corp_rows,
        vec![(ENTRY_TYPE_REPROCESSING_TAX, GUEST, CORP, cents)]
    );
    // The pilot's debit and the corporation's mirror, which cancel for the
    // economy ledger.
    assert_eq!(tax_rows(&reg), vec![(GUEST, -q.isk), (CORP, q.isk)]);
    let sum = crate::econ_ledger::summarize(reg.journal().entries());
    assert_eq!(sum.faucet, sum.sink);
}

#[test]
fn a_guest_who_cannot_pay_keeps_the_ore() {
    let mut reg = world();
    let id = ore(&mut reg, GUEST, PLAIN_GROUP);
    reg.character_mut(GUEST).expect("guest").balance = 0.0;
    let e = call(&mut reg, GUEST, "Reprocess", id).expect_err("refused");
    assert_eq!(raised_key(&e), "NotEnoughMoney");
    assert_eq!(reg.store().get(id).expect("the ore stays").quantity, UNITS);
    assert_eq!(held(&reg, GUEST, output()), 0);
    assert!(tax_rows(&reg).is_empty());
    assert_eq!(crate::corp_wallet::total(reg.deltas(), CORP), 0);
}

#[test]
fn a_pilot_the_profile_does_not_grant_is_refused() {
    let mut reg = world();
    grant(&mut reg, &[]);
    let id = ore(&mut reg, GUEST, PLAIN_GROUP);
    assert_refused(&mut reg, GUEST, id, "StructureReprocessingDenied");
    // The owner corporation still uses its own service.
    let own = ore(&mut reg, BOSS, PLAIN_GROUP);
    call(&mut reg, BOSS, "Reprocess", own).expect("refines");
}

#[test]
fn an_offline_facility_refuses_and_consumes_nothing() {
    let mut reg = world();
    let id = ore(&mut reg, BOSS, PLAIN_GROUP);
    let s = structure::get(reg.deltas(), SID).expect("the structure");
    let module = ss::fitted(&reg, &s)[0].item_id;
    reg.deltas_mut()
        .del(ss::KIND, &[SID.to_string(), module.to_string()]);
    assert_refused(&mut reg, BOSS, id, "StructureServiceUnavailable");
}

/// Type data that gives the facility no yields must not turn ore into
/// nothing.
#[test]
fn a_facility_with_no_yields_in_the_type_data_refuses() {
    let mut reg = world_with(HIGH, "");
    let id = ore(&mut reg, BOSS, PLAIN_GROUP);
    assert_refused(&mut reg, BOSS, id, "StructureServiceUnavailable");
}

/// In a structure the output goes to the pilot's hangar there, and a place
/// that is not theirs is refused with nothing consumed.
#[test]
fn a_structures_output_goes_to_the_hangar_and_nowhere_foreign() {
    let mut reg = world();
    let id = ore(&mut reg, GUEST, PLAIN_GROUP);
    let to = |output: i64| {
        vec![
            PyValue::List(vec![PyValue::Int(id)]),
            PyValue::Int(SID),
            PyValue::Int(BOSS),
            PyValue::Int(output),
            PyValue::Int(crate::model::FLAG_HANGAR),
        ]
    };
    let mineral = output();
    let mut refine = |place: i64| {
        let args = to(place);
        let result = reg.dispatch(&Request {
            service: "reprocessingSvc",
            method: "Reprocess",
            args: &args,
            kwargs: &[],
            bind_params: None,
            actor: Some(GUEST),
        });
        let kept = reg.store().get(id).map(|i| i.quantity);
        (
            result,
            kept,
            held(&reg, GUEST, mineral),
            balance(&reg, GUEST),
        )
    };
    let (result, kept, made, wallet) = refine(SID + 1);
    assert_eq!(raised_key(&result.expect_err("refused")), "CrpAccessDenied");
    assert_eq!((kept, made, wallet), (Some(UNITS), 0, BALANCE));
    let (result, kept, made, _) = refine(SID);
    result.expect("refines");
    assert_eq!(kept, None);
    assert!(made > 0);
}
