//! G-ORBITAL-ROUTER-001, P-058 step 11 W13: a cross-unit emit routed into a unit whose kernel runs on scheduler threads is a
//! message of that unit's program process; the twin of `orbital-router`'s calling-thread tests.

use orbital_core::runtime::kernel::TurnSteps;

use orbital_core::runtime::os_host::completion::KernelCompletionSink;
use orbital_core::runtime::os_host::OsHandles;
use orbital_core::runtime::resumable::{BlockingHost, DispatchError, DispatchOutcomes, IoAnswer, IoReply, IoRequest, Progress};
use orbital_core::runtime::{EntitySource, InMemoryEntityCache, KernelConfig, RuntimeKernel};
use orbital_core::{OrbitalSchema, RuntimeEnvironment, Value};
use orbital_router::{KernelInstance, Router};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

use orbital_core::runtime::kernel::Answering;
use orbital_core::runtime::os_host::completion::CompletionAnswerer;
use orbital_core::runtime::resumable::LaterDone;

struct Answers<F>(F);

impl<F: Fn(&Answering, &IoRequest) -> IoAnswer + Send + Sync> CompletionAnswerer for Answers<F> {
    fn answer(&self, ask: &Answering, request: &IoRequest) -> IoAnswer {
        (self.0)(ask, request)
    }

    fn start_later(&self, _: &RuntimeKernel, ask: &Answering, request: &IoRequest, done: LaterDone) {
        done(self.answer(ask, request));
    }
}

pub(crate) fn answers<F: Fn(&Answering, &IoRequest) -> IoAnswer + Send + Sync + 'static>(answer: F) -> Arc<dyn CompletionAnswerer> {
    Arc::new(Answers(answer))
}

fn program() -> OrbitalSchema {
    serde_json::from_value(json!({
        "name": "placed",
        "typeContractVersion": 1,
        "deployment": { "api": ["Src"], "web": ["Dst"] },
        "orbitals": [
            { "name": "Src", "entity": { "name": "Item", "fields": [{ "name": "id", "type": "string" }] }, "traits": [{
                "name": "Sender",
                "stateMachine": {
                    "states": [{ "name": "idle", "isInitial": true }],
                    "transitions": [{ "from": "idle", "to": "idle", "event": "GO", "effects": [["emit", "PING", { "n": 1 }]] }]
                }
            }] },
            { "name": "Dst", "entity": { "name": "Thing", "fields": [{ "name": "id", "type": "string" }] }, "traits": [{
                "name": "Receiver",
                "listens": [{ "event": "PING", "triggers": "GOT", "source": { "kind": "orbital", "orbital": "Src", "trait": "Sender" } }],
                "stateMachine": {
                    "states": [{ "name": "idle", "isInitial": true }, { "name": "got" }],
                    "transitions": [{ "from": "idle", "to": "got", "event": "GOT" }]
                }
            }] }
        ]
    }))
    .unwrap()
}

fn kernel(unit: &str) -> (Arc<RuntimeKernel>, Arc<dyn EntitySource>) {
    let store: Arc<dyn EntitySource> = Arc::new(InMemoryEntityCache::new());
    let kernel = RuntimeKernel::new(RuntimeEnvironment::Server, store.clone(), KernelConfig { unit: Some(unit.to_string()), ..KernelConfig::default() });
    kernel.register_schema(program()).unwrap();
    (kernel, store)
}

/// `web` served by scheduler threads: its owners' mailboxes run there. The handles keep the sink.
fn threaded(kernel: &Arc<RuntimeKernel>, store: Arc<dyn EntitySource>) -> Arc<OsHandles> {
    let handles = Arc::new(OsHandles::default());
    let sink = Arc::new(KernelCompletionSink::new(
        kernel.clone(),
        answers(move |_: &_, request: &IoRequest| BlockingHost { source: store.as_ref(), service: None, substrate: None }.answer(request)),
        Arc::new(|_: &_, _: &str, _: &Value, _: Option<&str>, _: Result<DispatchOutcomes, DispatchError>| {}),
    ));
    handles.completions.set_sink(sink);
    handles
}

fn go(api: &RuntimeKernel, store: &Arc<dyn EntitySource>, router: &Router) {
    let mut progress = api.program_turn().start_dispatch("Sender", None, "GO", Value::Null, None, None).unwrap();
    while let Progress::Await { continuation, requests } = progress {
        let replies = requests
            .iter()
            .map(|pending| IoReply {
                id: pending.id,
                answer: match &pending.request {
                    IoRequest::Deliver { envelope, .. } => IoAnswer::Deliver(router.route(envelope.clone())),
                    other => BlockingHost { source: store.as_ref(), service: None, substrate: None }.answer(other),
                },
            })
            .collect();
        progress = api.resume(continuation, replies).unwrap();
    }
}

fn state_of(web: &RuntimeKernel) -> String {
    web.program_turn().snapshot_trait("Receiver", None).state
}

#[test]
fn a_routed_envelope_runs_on_the_receivers_program_process_on_scheduler_threads() {
    let (api, api_store) = kernel("api");
    let (web, web_store) = kernel("web");
    let _sink = threaded(&web, web_store);
    let router = Router::default();
    router.register(Arc::new(KernelInstance::new("api", api.clone()))).unwrap();
    router.register(Arc::new(KernelInstance::new("web", web.clone()))).unwrap();
    go(&api, &api_store, &router);
    let until = Instant::now() + Duration::from_secs(10);
    while state_of(&web) != "got" && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(state_of(&web), "got", "the envelope ran on web's program process");
}

#[test]
fn control_a_unit_the_router_does_not_know_refuses_the_envelope() {
    let (api, api_store) = kernel("api");
    let router = Router::default();
    router.register(Arc::new(KernelInstance::new("api", api.clone()))).unwrap();
    go(&api, &api_store, &router);
    assert!(router.lost().is_empty(), "the refusal went back to the sender's ask, nothing was lost");
}
