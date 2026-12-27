//! P-058 W19: the host twin scenarios (`fixtures/host-twins/*.twin.json`) played on the Rust host through its public
//! entry (`Host`: register, `mount_init`, `dispatch_mount`, `dispatch`, the kernel's due ticks, a viewer's live stream), on a
//! memory store with the scenario's clock, under a one-slot picking schedule that runs free, and on the embedded server
//! (`EmbeddedServer`: start, next, wake, live streams) the wasm, node and os hosts carry. Each step's expect is compared
//! exactly by one function for every host; a difference is a host defect (CLAUDE.md rule 8), never the scenario's.

use orbital_core::effects::response::{EventRequest, EventResponse};
use orbital_core::embed::host_port::{HostPort, PortIn, PortOut};
use orbital_core::embed::{EmbeddedServer, ServerProgress, ServerRefusal};
use orbital_core::runtime::kernel::schedule::{RecordedEntry, RecordedMessage, Schedule};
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
    for ((trait_name, result), step) in outcomes.iter().zip(owners) {
        moved.push(json!({ "trait": trait_name, "event": result.event, "from": result.previous_state, "to": result.new_state,
            "fired": result.executed, "owner": step.owner.as_str(), "crossing": step.crossing }));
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

/// The entries `recorded` gained since `seen`, as the twin spells them (a turn's units and parking are the schedule's
/// own measure, not a step's expectation).
fn fresh_entries(recorded: Vec<RecordedEntry>, seen: &mut usize) -> Json {
    let fresh: Vec<Json> = recorded[*seen..]
        .iter()
        .map(|entry| {
            let mut spelled = serde_json::to_value(entry).unwrap();
            let fields = spelled.as_object_mut().unwrap();
            fields.remove("units");
            fields.remove("parked");
            spelled
        })
        .collect();
    *seen = recorded.len();
    Json::Array(fresh)
}

/// What a step reports on every host: outcomes, emits, renders and states, with the refusal it ended in, the instant
/// the host's clock wakes next and the schedule entries it recorded.
struct Reported {
    moved: Json,
    emitted: Json,
    rendered: Json,
    states: Json,
}

fn actual_of(step: &Json, refusal: Option<Json>, reported: Reported, next_wake_at: impl FnOnce() -> Option<u64>, schedule: Json) -> Map<String, Json> {
    let mut actual = Map::new();
    if let Some(refusal) = refusal {
        actual.insert("refusal".into(), refusal);
    }
    actual.insert("outcomes".into(), reported.moved);
    actual.insert("emitted".into(), reported.emitted);
    actual.insert("rendered".into(), reported.rendered);
    if step["expect"].get("states").is_some() || !reported.states.as_object().unwrap().is_empty() {
        actual.insert("states".into(), reported.states);
    }
    if step["expect"].get("nextWakeAt").is_some() {
        actual.insert("nextWakeAt".into(), json!(next_wake_at()));
    }
    actual.insert("schedule".into(), schedule);
    actual
}

/// What the ticks the kernel's clock has due at `at` moved, each fired as the program's message and waited for.
fn ticked(host: &Host, at: u64) -> Vec<(String, ProcessEventResult)> {
    let posted: Vec<_> = host
        .kernel()
        .due_ticks_at(at, || Calendar::at(at as i64))
        .into_iter()
        .filter_map(|due| host.kernel().post_fired_tick(&due.trait_name, &due.tick, None).1)
        .collect();
    posted.into_iter().flat_map(|reply| reply.wait().expect("the due tick runs")).collect()
}

/// One host playing a twin's steps: what each step did, spelled as the step's expect keys.
trait TwinHost {
    fn step(&mut self, step: &Json) -> Map<String, Json>;
}

struct Played {
    host: Arc<Host>,
    schedule: Arc<Schedule>,
    seen: usize,
    now: Arc<AtomicU64>,
    live: HashMap<String, orbital_core::runtime::kernel::LiveStream>,
}

impl Played {
    fn schedule_since(&mut self) -> Json {
        fresh_entries(self.schedule.recorded(), &mut self.seen)
    }

    fn step_ran(&mut self, step: &Json) -> Map<String, Json> {
        let viewer = step["viewer"].as_str();
        let outcomes: Result<Vec<(String, ProcessEventResult)>, HostError> = match step["do"].as_str().unwrap() {
            "boot" => {
                let booted = mount_init_ran(&self.host, ProtocolSide::Server);
                let start = self.now.load(Ordering::SeqCst);
                assert!(ticked(&self.host, start).is_empty(), "the tick timer's first pass only captures the clock");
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
                Ok(ticked(&self.host, at))
            }
            "endSession" => {
                let viewer = viewer.expect("an end names its viewer");
                drop(self.live.remove(viewer).expect("the viewer's live stream is open"));
                let deadline = Instant::now() + BOUND;
                let ended = |played: &Self| played.schedule.recorded()[played.seen..].iter().any(|e| e.message() == RecordedMessage::EndSession && e.key() == Some(viewer));
                while !self.host.kernel().session_ended(viewer) || !ended(self) {
                    assert!(Instant::now() < deadline, "{viewer}'s session never ended");
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(Vec::new())
            }
            other => panic!("no runner for step `{other}`"),
        };
        let (refusal, outcomes) = match outcomes {
            Ok(outcomes) => (None, outcomes),
            Err(error) => {
                eprintln!("{} refused: {error}", step["do"]);
                (Some(refusal_of(&error)), Vec::new())
            }
        };
        let (moved, emitted, rendered, states) = reported(&self.host, &outcomes);
        let now = self.now.load(Ordering::SeqCst);
        let schedule = self.schedule_since();
        let kernel = self.host.kernel();
        actual_of(step, refusal, Reported { moved, emitted, rendered, states }, || kernel.next_wake_in_ms(now).map(|ms| now + ms), schedule)
    }
}

impl TwinHost for Played {
    fn step(&mut self, step: &Json) -> Map<String, Json> {
        self.step_ran(step)
    }
}

fn twin(file: &str) -> Json {
    serde_json::from_str(&std::fs::read_to_string(twins().join(file)).unwrap()).unwrap()
}

/// `twin`'s steps played on `host`: each step's differences from its expect, by step index. The one comparison every
/// host's runner goes through.
fn compare(label: &str, twin: &Json, host: &mut dyn TwinHost) -> Vec<String> {
    let mut differences = Vec::new();
    for (index, step) in twin["steps"].as_array().unwrap().iter().enumerate() {
        let actual = host.step(step);
        let expect = step["expect"].as_object().unwrap();
        for key in expect.keys().chain(actual.keys()).collect::<std::collections::BTreeSet<_>>() {
            if expect.get(key) != actual.get(key) {
                differences.push(format!(
                    "{}/{index}/{label} {} `{key}`: expected {} got {}",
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

fn scenario_clock(twin: &Json) -> (Arc<AtomicU64>, DispatchClock) {
    let now = Arc::new(AtomicU64::new(twin["clock"]["start"].as_u64().unwrap()));
    let clock: DispatchClock = {
        let now = Arc::clone(&now);
        Arc::new(move || now.load(Ordering::SeqCst) as f64)
    };
    (now, clock)
}

fn program_of(twin: &Json) -> orbital_core::OrbitalSchema {
    let source = std::fs::read_to_string(twins().join(twin["program"].as_str().unwrap())).unwrap();
    orbital_lolo::parse_and_lower_str(&source).expect("the twin program lowers")
}

/// `twin`'s steps played on the Rust host.
fn play(twin: &Json) -> Vec<String> {
    let schema = program_of(twin);
    let (now, clock) = scenario_clock(twin);
    let host = Host::with_persistence(Arc::new(DriverAdapter::memory()), HostConfig { clock: Some(clock), ..HostConfig::default() }).shared();
    let schedule = Schedule::new();
    schedule.pick_runnables();
    schedule.run_free();
    host.kernel().follow_schedule(schedule.clone(), "program");
    host.register_schema(schema).expect("the twin program registers");
    let mut played = Played { host, schedule, seen: 0, now, live: HashMap::new() };
    compare("rust", twin, &mut played)
}

struct ServerPlayed {
    port: HostPort,
    seen: usize,
    now: Arc<AtomicU64>,
    live: HashMap<String, u64>,
}

impl ServerPlayed {
    fn server(&self) -> &EmbeddedServer {
        self.port.server()
    }

    /// The boot mounts, posted through the host port as an in-process host starts.
    fn boot(&mut self, now_ms: u64) -> Vec<Result<EventResponse, ServerRefusal>> {
        self.port.post(PortIn::Boot { side: ProtocolSide::Server, entity_id: None }, now_ms);
        std::iter::from_fn(|| self.port.take())
            .filter_map(|out| match out {
                PortOut::Reply { result, .. } => Some(result),
                PortOut::Asks { requests, .. } => panic!("the twin program asks the host for {requests:?}"),
                PortOut::Relayed { .. } | PortOut::NextWake { .. } => None,
            })
            .collect()
    }

    /// The answer of a request the server took: a queued one is taken from [`EmbeddedServer::next`] under its ticket.
    fn answered(&self, progress: Result<ServerProgress, ServerRefusal>) -> Result<EventResponse, ServerRefusal> {
        match progress? {
            ServerProgress::Done(response) => Ok(response),
            ServerProgress::Await { requests, .. } => panic!("the twin program asks the host for {requests:?}"),
            ServerProgress::Queued { ticket } => {
                let deadline = Instant::now() + BOUND;
                loop {
                    match self.server().next() {
                        Some((answered, progress)) if answered == ticket => return self.answered(progress),
                        Some(_) => {}
                        None => {
                            assert!(Instant::now() < deadline, "queued request {ticket} was never answered");
                            std::thread::sleep(Duration::from_millis(2));
                        }
                    }
                }
            }
        }
    }

    fn start(&self, orbital: &str, request: EventRequest) -> Result<EventResponse, ServerRefusal> {
        self.answered(self.server().start(orbital, request))
    }

    fn orbital_of(&self, trait_name: &str) -> String {
        self.server().kernel().orbital_of_trait(trait_name).unwrap_or_else(|| panic!("no orbital declares {trait_name}"))
    }
}

/// What the responses of one step report, as the hops and effects the kernel stamped on them.
fn reported_responses(responses: &[EventResponse]) -> Reported {
    use orbital_core::effects::ClientEffect;
    let (mut moved, mut emitted, mut rendered, mut states) = (Vec::new(), Vec::new(), Vec::new(), Map::new());
    for response in responses {
        for hop in response.transitions.iter().flatten() {
            moved.push(json!({ "trait": hop.trait_name, "event": hop.event, "from": hop.from, "to": hop.to,
                "fired": true, "owner": hop.owner, "crossing": hop.crossing }));
            states.insert(hop.trait_name.clone(), json!(hop.to));
        }
        for event in &response.emitted_events {
            emitted.push(json!({ "event": event.event, "payload": event.payload.as_ref().map_or(Json::Null, json_of) }));
        }
        for effect in response.client_effects_by_trait.iter().flatten() {
            if let ClientEffect::RenderUi { slot, config } = &effect.effect {
                rendered.push(json!({ "slot": slot, "trait": effect.trait_name, "content": config.as_ref().map_or(Json::Null, json_of) }));
            }
        }
    }
    Reported { moved: Json::Array(moved), emitted: Json::Array(emitted), rendered: Json::Array(rendered), states: Json::Object(states) }
}

impl TwinHost for ServerPlayed {
    fn step(&mut self, step: &Json) -> Map<String, Json> {
        let viewer = step["viewer"].as_str();
        let answers: Vec<Result<EventResponse, ServerRefusal>> = match step["do"].as_str().unwrap() {
            "boot" => {
                let start = self.now.load(Ordering::SeqCst);
                let booted = self.boot(start);
                assert!(self.server().tick_pass(start).is_empty(), "the tick timer's first pass only captures the clock");
                booted
            }
            "mount" => {
                let viewer = viewer.expect("a mount names its viewer");
                let route = step["route"].as_str().expect("a mount names its route");
                let stream = self.server().open_live_stream(viewer, None).expect("the viewer opens its live stream");
                self.live.insert(viewer.to_string(), stream);
                let seeds = self.server().kernel().host_turn(Some(viewer)).route_mounts(route);
                let first = seeds.first().expect("the route mounts a trait");
                let orbital = self.orbital_of(&first.r#trait);
                let request = EventRequest {
                    event: first.event.as_str().to_string(),
                    mount: Some(seeds),
                    route: Some(route.to_string()),
                    client_id: Some(viewer.to_string()),
                    payload: Some(Value::object(orbital_core::ValueMap::new())),
                    ..Default::default()
                };
                vec![self.start(&orbital, request)]
            }
            "dispatch" => {
                let trait_name = step["trait"].as_str().unwrap();
                let request = EventRequest {
                    event: step["event"].as_str().unwrap().to_string(),
                    payload: Some(serde_json::from_value(step["payload"].clone()).unwrap()),
                    target_trait: Some(trait_name.to_string()),
                    client_id: viewer.map(str::to_string),
                    ..Default::default()
                };
                vec![self.start(&self.orbital_of(trait_name), request)]
            }
            "wake" => {
                let at = step["at"].as_u64().expect("a wake names its instant");
                self.now.store(at, Ordering::SeqCst);
                let mut ran = Vec::new();
                for (orbital, requests) in self.server().drive_due(at).requests {
                    for request in requests {
                        ran.push(self.start(&orbital, request));
                    }
                }
                ran
            }
            "endSession" => {
                let viewer = viewer.expect("an end names its viewer");
                assert!(self.port.server().close_live_stream(self.live.remove(viewer).expect("the viewer's live stream is open")));
                let deadline = Instant::now() + BOUND;
                let ended = |played: &Self| played.server().recorded_schedule()[played.seen..].iter().any(|e| e.message() == RecordedMessage::EndSession && e.key() == Some(viewer));
                while !self.server().kernel().session_ended(viewer) || !ended(self) {
                    assert!(Instant::now() < deadline, "{viewer}'s session never ended");
                    std::thread::sleep(Duration::from_millis(2));
                }
                Vec::new()
            }
            other => panic!("no runner for step `{other}`"),
        };
        let mut refusal = None;
        let mut responses = Vec::new();
        for answer in answers {
            match answer {
                Ok(response) => responses.push(response),
                Err(error) => {
                    eprintln!("{} refused: {error}", step["do"]);
                    refusal = Some(json!({ "code": error.code, "status": error.status }));
                }
            }
        }
        let now = self.now.load(Ordering::SeqCst);
        let server = self.port.server();
        let schedule = fresh_entries(server.recorded_schedule(), &mut self.seen);
        actual_of(step, refusal, reported_responses(&responses), || server.next_wake_in_ms(now).map(|ms| now + ms), schedule)
    }
}

/// `twin`'s steps played on the embedded server.
fn play_server(twin: &Json) -> Vec<String> {
    let (now, clock) = scenario_clock(twin);
    let server = EmbeddedServer::with_clock(program_of(twin), clock, orbital_core::runtime::config::HostScheduler::CallingThread).expect("the twin program registers");
    let schedule = Schedule::new();
    schedule.pick_runnables();
    schedule.run_free();
    server.kernel().follow_schedule(schedule, "program");
    let mut played = ServerPlayed { port: HostPort::new(server), seen: 0, now, live: HashMap::new() };
    compare("server", twin, &mut played)
}

#[test]
fn the_process_model_twin_plays_on_the_rust_host_as_recorded() {
    let differences = play(&twin("process-model.twin.json"));
    assert!(differences.is_empty(), "the Rust host differs from the twin:\n{}", differences.join("\n"));
}

#[test]
fn the_process_model_twin_plays_on_the_embedded_server_as_recorded() {
    let differences = play_server(&twin("process-model.twin.json"));
    assert!(differences.is_empty(), "the embedded server differs from the twin:\n{}", differences.join("\n"));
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
