//! **The AIR tutorial's entry and hull clean-up, with the module installed.**
//!
//! A library test runs on the core-only plan, which has neither the
//! tutorial's world slot nor its `airnpe` delta kind, so it cannot reach
//! `on_character_created`'s mark or any write to the tutorial's row. This
//! binary is its own process and installs `air_npe::MODULE` first, so the
//! calls below are the server's own: character creation, the selection that
//! follows it, and the logoff that clears what the tutorial made.
//!
//! **Every id here is invented**; the node graphs are one empty graph.

use std::sync::{Arc, Once};

use eve_server::air_npe::{
    self, ACTIVE, Graphs, KIND, on_character_created, on_character_selected, on_logoff, stored,
};
use eve_server::node_graph::data::Library;
use eve_server::service::Registry;

const PILOT: i64 = 90_205_001;
const OTHER: i64 = 90_205_002;
const PILOT_SHIP: i64 = 100_205_001;
const OTHER_SHIP: i64 = 100_205_002;
/// An invented hull type: anything but the capsule.
const HULL: i64 = 990_205_001;

/// Fix the process's plan to the core and the tutorial, once, before
/// anything reads it.
fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        eve_server::module::install(&[&air_npe::MODULE]).expect("air_npe installs");
    });
}

/// A world with `--air-npe` on, node graphs loaded, and two pilots who have
/// done nothing yet.
fn world() -> Registry {
    install();
    let lib = Library::parse(
        "#graph_id\tname\ttags\tparent\n990001\tg\tserver\t-\n",
        "#graph_id\tnode\ttype\tatom\tparams\tatom_params\tedges\n",
        "#type_id\tname\tin_ports\tout_ports\tdefaults\toutputs\n",
        "#atom_id\tname\tatom_type\tdefaults\toutputs\n",
    )
    .unwrap();
    let mut content = eve_server::content::Content::fixture();
    content.insert("nodegraphs", Graphs(Some(Arc::new(lib))));
    let pilot = |character_id, ship_id| eve_server::model::Character {
        character_id,
        name: "a pilot".to_owned(),
        ship_id,
        ..eve_server::model::Character::default()
    };
    let mut config = eve_server::model::SandboxConfig {
        characters: vec![pilot(PILOT, PILOT_SHIP), pilot(OTHER, OTHER_SHIP)],
        ..eve_server::model::SandboxConfig::default()
    };
    config.rules.air_npe = true;
    let reg = Registry::new(config).with_content(Arc::new(content));
    assert!(
        air_npe::enabled(&reg, Some(PILOT)),
        "the tutorial is offered"
    );
    reg
}

/// The tutorial rows in the world.
fn rows(reg: &Registry) -> usize {
    reg.deltas().of(KIND).len()
}

/// The ship and system of `c`'s log-off spot row, as written: the fixture
/// world has no void system, so `logoff_spot::get` would read it as inert.
fn spot(reg: &Registry, c: i64) -> Option<(String, String)> {
    let row = reg
        .deltas()
        .of(eve_server::logoff_spot::KIND)
        .get(&vec![c.to_string()])?;
    Some((row.first()?.clone(), row.get(1)?.clone()))
}

/// **Creation, then the first selection, starts the tutorial; nothing else
/// does.** `CreateCharacterWithDoll` marks the character and its
/// `SelectCharacterID(skipTutorial=False)` spends the mark: the run is active
/// and the log-off spot is in the void system. A second selection finds no
/// mark and changes nothing. A character not created on this run asking the
/// same gets no row and is not moved.
#[test]
fn only_the_first_selection_after_creation_starts_the_tutorial() {
    let mut reg = world();

    on_character_created(&mut reg, PILOT);
    on_character_selected(&mut reg, PILOT, Some(false));
    assert_eq!(stored(&reg, PILOT), Some((ACTIVE, None)), "the run is on");
    assert_eq!(
        spot(&reg, PILOT),
        Some((PILOT_SHIP.to_string(), air_npe::VOID_SYSTEM.to_string())),
        "logs in to the void pocket"
    );
    assert_eq!(rows(&reg), 1);

    on_character_selected(&mut reg, PILOT, Some(false));
    assert_eq!(
        stored(&reg, PILOT),
        Some((ACTIVE, None)),
        "a second selection"
    );
    assert_eq!(rows(&reg), 1, "still one run");

    on_character_selected(&mut reg, OTHER, Some(false));
    assert_eq!(stored(&reg, OTHER), None, "not created here: no tutorial");
    assert_eq!(spot(&reg, OTHER), None, "not moved");
    assert_eq!(rows(&reg), 1);
}

/// **The clean-up takes the empty hulls the tutorial made.** An active
/// run's row records a hull the run made, left pilotless in the pocket; an
/// unrecorded pilotless hull sits beside it. Logging off clears the recorded
/// one and empties the row's hull column; the other stays.
#[test]
fn logging_off_clears_an_empty_hull_the_tutorial_made() {
    const MADE: i64 = 100_205_101;
    const NOT_MADE: i64 = 100_205_102;
    let mut reg = world();
    on_character_created(&mut reg, PILOT);
    on_character_selected(&mut reg, PILOT, Some(false));
    assert_eq!(stored(&reg, PILOT), Some((ACTIVE, None)));
    // The row as `hulls_for_ship_objects` leaves it: state, checkpoint, and
    // the made hulls' ids.
    reg.deltas_mut().put(
        KIND,
        vec![PILOT.to_string()],
        vec![ACTIVE.to_string(), String::new(), MADE.to_string()],
    );
    for ship_id in [MADE, NOT_MADE] {
        eve_server::pilotless::abandon(
            &mut reg,
            eve_server::pilotless::Abandoned {
                ship_id,
                type_id: HULL,
                owner_id: PILOT,
                corp_id: PILOT,
                alliance_id: None,
                system: air_npe::VOID_SYSTEM,
                abandoned_at: 0,
            },
            eve_server::space_state::Motion::arrived([0.0; 3], [0.0; 3]),
        );
        assert!(eve_server::pilotless::is_pilotless(&reg, ship_id));
    }

    on_logoff(&mut reg, PILOT);

    assert!(
        !eve_server::pilotless::is_pilotless(&reg, MADE),
        "the tutorial's hull is cleared"
    );
    let row = reg
        .deltas()
        .of(KIND)
        .get(&vec![PILOT.to_string()])
        .cloned()
        .expect("the row stays");
    assert_eq!(
        row.get(2).map(String::as_str),
        Some(""),
        "no hulls recorded"
    );
    assert!(
        eve_server::pilotless::is_pilotless(&reg, NOT_MADE),
        "not the tutorial's: kept"
    );
}
