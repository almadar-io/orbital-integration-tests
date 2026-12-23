//! A connected agent's calls end to end on a hosted app (G-STD-773): `orb serve` runs `agent-host-e2e.lolo`, the central
//! host's own wiring, over an apps folder holding `signed-in-mcp-e2e.lolo` (std-http-server and std-agent-mcp). A signed-in
//! `tools/call` is signed in by std-app-route, then goes through the hook, the protocol, the bridge, the tool loop and the
//! desk, and its answer comes back as the hook's answer. A directly served hook has no caller, so only a hosted app shows this.
//!
//! `SIGN_IN_E2E_ORB`  the `orb` binary to serve with (unset: the test is skipped)

use super::served_sign_in::{fixture, request_within, serve, serve_keys, token, Served, AUDIENCE, ISSUER, SUBJECT};
use serde_json::{json, Value as Json};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Once};
use std::time::Duration;

const KEY_PORT: u16 = 47614;
const HOST: &str = "fixtures/signed_in_mcp/agent-host-e2e.lolo";
const AGENT: &str = "fixtures/signed_in_mcp/signed-in-mcp-e2e.lolo";
const CHAIN: &str = "fixtures/signed_in_mcp/hook-chain-e2e.lolo";
/// The first request also waits for the host to open the app.
const OPEN_BUDGET: Duration = Duration::from_secs(120);
const CALL_BUDGET: Duration = Duration::from_secs(30);

/// The key server both tests share.
fn keys() {
    static SERVED: Once = Once::new();
    SERVED.call_once(|| serve_keys(KEY_PORT, Arc::new(AtomicUsize::new(0))));
}

/// Puts the app's release in `dir`'s apps folder and answers the host program that serves that folder.
fn hosted(orb: &str, app: &str, dir: &Path) -> PathBuf {
    let dir = dir.canonicalize().expect("the scratch folder");
    let release = dir.join("apps/agent/current");
    std::fs::create_dir_all(&release).expect("a release folder");
    std::fs::write(release.join("app.env"), format!("AUTH_PROVIDER=oidc\nOIDC_ISSUER_URL={ISSUER}\nOIDC_AUDIENCE={AUDIENCE}\n")).expect("app.env");
    let resolved = Command::new(orb)
        .args(["resolve", fixture(app).to_str().expect("a utf-8 path"), "--output", release.join("app.orb").to_str().expect("a utf-8 path")])
        .current_dir(&dir)
        .env("ORB_HANDED_OFF", "1")
        .output()
        .expect("orb resolve starts");
    assert!(resolved.status.success(), "the app resolves: {}", String::from_utf8_lossy(&resolved.stderr));
    let host = dir.join("agent-host-e2e.lolo");
    let source = std::fs::read_to_string(fixture(HOST)).expect("the host fixture");
    std::fs::write(&host, source.replace("/srv/orb/apps", dir.join("apps").to_str().expect("a utf-8 path"))).expect("the host program");
    host
}

/// One JSON-RPC request posted to the hosted app's agent endpoint: its HTTP status and its answer's text.
fn post(served: &Served, budget: Duration, bearer: Option<&str>, id: u64, method: &str, params: Json) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", served.port)).expect("a connection");
    let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
    request_within(budget, &mut stream, "POST", "/apps/agent/api/hooks/mcp", bearer, &body)
}

fn answered(id: u64, (status, body): (u16, String)) -> Json {
    assert_eq!(status, 200, "request {id} is answered: {body}");
    let answer: Json = orbital_core::json_value::from_json_str(&body).unwrap_or_else(|e| panic!("request {id}: {e}: {body}"));
    assert_eq!(answer["id"], json!(id), "the answer is this request's own: {body}");
    answer
}

#[test]
fn a_signed_in_agents_tool_calls_are_each_answered_through_the_whole_chain() {
    let Ok(orb) = std::env::var("SIGN_IN_E2E_ORB") else {
        eprintln!("SIGN_IN_E2E_ORB unset: skipped");
        return;
    };
    keys();
    let served = serve(&orb, "mcp", |dir| hosted(&orb, AGENT, dir));
    let bearer = token();

    // Control: the same endpoint answers a caller nobody signed in, and refuses it the tools.
    let refused = answered(1, post(&served, OPEN_BUDGET, None, 1, "tools/list", json!({}))).to_string();
    assert!(refused.contains("anonymous"), "an anonymous caller is refused by role: {refused}");

    let listed = answered(2, post(&served, CALL_BUDGET, Some(&bearer), 2, "tools/list", json!({})));
    let tool = listed["result"]["tools"].as_array().into_iter().flatten()
        .filter_map(|tool| tool["name"].as_str())
        .find(|name| name.ends_with("NEXT_REQUEST"))
        .unwrap_or_else(|| panic!("the desk's tool is offered to a reviewer: {listed}"))
        .to_string();

    // The first call makes the person's wait key (an effect answered later); the next ones answer inside the desk's step.
    for id in 3..6 {
        let called = answered(id, post(&served, CALL_BUDGET, Some(&bearer), id, "tools/call", json!({ "name": tool, "arguments": {} })));
        assert!(called["result"].to_string().contains("There is no work"), "the desk's answer reaches the agent: {called}");
    }
}

/// The same loss without the agent programs: a hook whose answer waits for a keyed `program/dispatch` asked in its own step
/// (`direct`), in the step an earlier answer runs (`nested`), and answered by that dispatch's own report (`settled`).
#[test]
fn a_hook_answered_through_a_keyed_dispatch_is_answered_hosted_or_not() {
    let Ok(orb) = std::env::var("SIGN_IN_E2E_ORB") else {
        eprintln!("SIGN_IN_E2E_ORB unset: skipped");
        return;
    };
    keys();
    let served = serve(&orb, "hooks", |dir| hosted(&orb, CHAIN, dir));
    // Control: the same app served by itself, whose hook door names no caller.
    let alone = serve(&orb, "hooks-alone", |_| fixture(CHAIN));
    let bearer = token();
    let ask = |port: u16, path: &str, bearer: Option<&str>| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("a connection");
        request_within(OPEN_BUDGET, &mut stream, "POST", path, bearer, "")
    };
    let mut wrong = Vec::new();
    let (hosted_at, alone_at) = ((served.port, "/apps/agent/api/hooks"), (alone.port, "/api/hooks"));
    for (caller, (port, door), bearer, id) in [("served alone", alone_at, None, "anonymous"), ("hosted, anonymous", hosted_at, None, "anonymous"), ("hosted, signed in", hosted_at, Some(bearer.as_str()), SUBJECT)] {
        for (hook, expected) in [("direct", id), ("nested", id), ("settled", "sent")] {
            let (status, body) = ask(port, &format!("{door}/{hook}"), bearer);
            if (status, body.as_str()) != (200, expected) {
                wrong.push(format!("{caller}, {hook}: {status} {body}, not 200 {expected}"));
            }
        }
    }
    assert!(wrong.is_empty(), "every hook is answered as its caller:\n{}", wrong.join("\n"));
}
