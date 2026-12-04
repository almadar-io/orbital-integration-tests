//! P-058 W19: the host twin scenarios (`fixtures/host-twins/*.twin.json`) played on the Rust host through its public
//! entry (`Host`: register, `mount_init`, `dispatch_mount`, `dispatch`, `tick_pass_ran`, a viewer's live stream), on a
//! memory store with the scenario's clock, under a one-slot picking schedule that runs free. Each step's expect is
//! compared exactly; a difference is a host defect (CLAUDE.md rule 8), never the scenario's.

use orbital_core::runtime::kernel::schedule::Schedule;
use orbital_core::runtime::DispatchClock;
use orbital_core::{Calendar, Value};
use orbital_shell_rust::host::run::{mount_init_ran, ProtocolSide, RUN_ENTITY};
use orbital_shell_rust::host::store::DriverAdapter;
use orbital_shell_rust::host::{Host, HostConfig, HostError, ProcessEventResult};
use serde_json::{json, Map, Value as Json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BOUND: Duration = Duration::from_secs(30);

fn twins() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/host-twins")
}

fn json_of(value: &Value) -> Json {
    orbital_core::json_value::value_to_json(value)
}

/// What a step's outcomes report as every host reports them: outcomes with their owner, emits, renders and states.
fn reported(host: &Host, outcomes: &[(String, ProcessEventResult)]) -> (Json, Json, Json, Json) {
    use orbital_core::effects::Effect;
    let owners = host.kernel().outcome_owners(outcomes);
    let (mut moved, mut emitted, mut rendered, mut states) = (Vec::new(), Vec::new(), Vec::new(), Map::new());
    for ((trait_name, result), (owner, crossing)) in outcomes.iter().zip(owners) {
        moved.push(json!({ "trait": trait_name, "event": result.event, "from": result.previous_state, "to": result.new_state,
            "fired": result.executed, "owner": owner, "crossing": crossing }));
        states.insert(trait_name.clone(), json!(result.new_state));
        for effect in &result.effect_results {
            match &effect.effect {
                Effect::Emit { event, payload } => emitted.push(json!({ "event": event, "payload": json_of(payload) })),
                Effect::RenderUi { slot, content } => rendered.push(json!({ "slot": slot, "trait": trait_name, "content": json_of(content) })),
                _ => {}
            }
        }
    }
    (Json::Array(moved), Json::Array(emitted), Json::Array(rendered), Json::Object(states))
}

fn refusal_of(error: &HostError) -> Json {
    let refusal = error.refusal();
    json!({ "code": refusal.code, "status": refusal.status })
}

struct Played {
    host: Arc<Host>,
    schedule: Arc<Schedule>,
    seen: usize,
    now: Arc<AtomicU64>,
    live: HashMap<String, orbital_core::runtime::kernel::LiveStream>,
}

impl Played {
    /// The entries the schedule recorded since the last step, as the twin spells them (a turn's units and parking are
    /// the schedule's own measure, not a step's expectation).
    fn schedule_since(&mut self) -> Json {
        let recorded = self.schedule.recorded();
        let fresh = recorded[self.seen..].iter().map(|entry| {
            let mut spelled = serde_json::to_value(entry).unwrap();
            let fields = spelled.as_object_mut().unwrap();
            fields.remove("units");
            fields.remove("parked");
            spelled
        });
        let fresh: Vec<Json> = fresh.collect();
        self.seen = recorded.len();
        Json::Array(fresh)
    }

    fn step(&mut self, step: &Json) -> Map<String, Json> {
        let viewer = step["viewer"].as_str();
        let mut actual = Map::new();
        let outcomes: Result<Vec<(String, ProcessEventResult)>, HostError> = match step["do"].as_str().unwrap() {
            "boot" => {
                let booted = mount_init_ran(&self.host, ProtocolSide::Server);
                let start = self.now.load(Ordering::SeqCst);
                assert!(self.host.tick_pass_ran(start, Calendar::at(start as i64)).is_empty(), "the tick timer's first pass only captures the clock");
                booted
            }
            "mount" => {
                let viewer = viewer.expect("a mount names its viewer");
                let route = step["route"].as_str().expect("a mount names its route");
                let stream = self.host.kernel().open_live_stream(viewer, None).expect("the viewer opens its live stream");
                self.live.insert(viewer.to_string(), stream);
                let seeds = self.host.kernel().host_turn(Some(viewer)).route_mounts(route);
                self.host.dispatch_mount(Some(viewer), Some(route), &seeds, RUN_ENTITY, Value::Null)
            }
            "dispatch" => {
                let payload: Value = serde_json::from_value(step["payload"].clone()).unwrap();
                self.host.dispatch(viewer, step["trait"].as_str().unwrap(), "", step["event"].as_str().unwrap(), payload)
            }
            "wake" => {
                let at = step["at"].as_u64().expect("a wake names its instant");
                self.now.store(at, Ordering::SeqCst);
                Ok(self.host.tick_pass_ran(at, Calendar::at(at as i64)).into_iter().flat_map(|(_, outcomes)| outcomes).collect())
            }
            "endSession" => {
                let viewer = viewer.expect("an end names its viewer");
                drop(self.live.remove(viewer).expect("the viewer's live stream is open"));
                let deadline = Instant::now() + BOUND;
                let ended = |played: &Self| played.schedule.recorded()[played.seen..].iter().any(|e| e.message == "end-session" && e.key.as_deref() == Some(viewer));
                while !self.host.kernel().session_ended(viewer) || !ended(self) {
                    assert!(Instant::now() < deadline, "{viewer}'s session never ended");
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(Vec::new())
            }
            other => panic!("no runner for step `{other}`"),
        };
        let outcomes = match outcomes {
            Ok(outcomes) => outcomes,
            Err(error) => {
                eprintln!("{} refused: {error}", step["do"]);
                actual.insert("refusal".into(), refusal_of(&error));
                Vec::new()
            }
        };
        let (moved, emitted, rendered, states) = reported(&self.host, &outcomes);
        actual.insert("outcomes".into(), moved);
        actual.insert("emitted".into(), emitted);
        actual.insert("rendered".into(), rendered);
        if step["expect"].get("states").is_some() || !states.as_object().unwrap().is_empty() {
            actual.insert("states".into(), states);
        }
        if step["expect"].get("nextWakeAt").is_some() {
            let now = self.now.load(Ordering::SeqCst);
            actual.insert("nextWakeAt".into(), json!(self.host.kernel().next_wake_in_ms(now).map(|ms| now + ms)));
        }
        actual.insert("schedule".into(), self.schedule_since());
        actual
    }
}

fn twin(file: &str) -> Json {
    serde_json::from_str(&std::fs::read_to_string(twins().join(file)).unwrap()).unwrap()
}

/// `twin`'s steps played on the Rust host: each step's differences from its expect, by step index.
fn play(twin: &Json) -> Vec<String> {
    let source = std::fs::read_to_string(twins().join(twin["program"].as_str().unwrap())).unwrap();
    let schema = orbital_lolo::parse_and_lower_str(&source).expect("the twin program lowers");
    let now = Arc::new(AtomicU64::new(twin["clock"]["start"].as_u64().unwrap()));
    let clock: DispatchClock = {
        let now = Arc::clone(&now);
        Arc::new(move || now.load(Ordering::SeqCst) as f64)
    };
    let host = Host::with_persistence(Arc::new(DriverAdapter::memory()), HostConfig { clock: Some(clock), ..HostConfig::default() }).shared();
    let schedule = Schedule::new();
    schedule.pick_runnables();
    schedule.run_free();
    host.kernel().follow_schedule(schedule.clone(), "program");
    host.register_schema(schema).expect("the twin program registers");
    let mut played = Played { host, schedule, seen: 0, now, live: HashMap::new() };
    let mut differences = Vec::new();
    for (index, step) in twin["steps"].as_array().unwrap().iter().enumerate() {
        let actual = played.step(step);
        let expect = step["expect"].as_object().unwrap();
        for key in expect.keys().chain(actual.keys()).collect::<std::collections::BTreeSet<_>>() {
            if expect.get(key) != actual.get(key) {
                differences.push(format!(
                    "{}/{index}/rust {} `{key}`: expected {} got {}",
                    twin["id"].as_str().unwrap(),
                    step["do"].as_str().unwrap(),
                    expect.get(key).map_or("nothing".to_string(), Json::to_string),
                    actual.get(key).map_or("nothing".to_string(), Json::to_string)
                ));
            }
        }
    }
    differences
}

#[test]
fn the_process_model_twin_plays_on_the_rust_host_as_recorded() {
    let differences = play(&twin("process-model.twin.json"));
    assert!(differences.is_empty(), "the Rust host differs from the twin:\n{}", differences.join("\n"));
}

// Control: a twin expecting v2's count to reach 3 where the host reaches 2 is reported, naming the step and the key.
#[test]
fn control_a_twin_expecting_what_the_host_did_not_do_names_the_step() {
    let mut scenario = twin("process-model.twin.json");
    scenario["steps"][10]["expect"]["emitted"][0]["payload"]["n"] = json!(3);
    let differences = play(&scenario);
    assert_eq!(differences.len(), 1, "{differences:?}");
    assert!(differences[0].starts_with("process-model/10/rust dispatch `emitted`"), "{differences:?}");
}
