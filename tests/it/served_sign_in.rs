//! Sign-in end to end on a served program (docs/Almadar_Orbital_Core.md §11): `orb serve` runs the
//! `fixtures/sign_in/sign-in-e2e.lolo` program, whose bearer verifier reads its OIDC key set from a local plain-HTTP key
//! server, so the first sign-in finds the key cache cold. A signed-in ticket mint must leave its keep-alive connection
//! usable (G-CROSS-607), the ticket must open the live stream, and a dispatch must run as the verified viewer.
//!
//! `SIGN_IN_E2E_ORB`  the `orb` binary to serve with (unset: the test is skipped)
//! `SIGN_IN_E2E_KEEP` set: each run keeps its scratch folder, with the whole serve.log, and prints its path

use base64::Engine;
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const KEY_PORT: u16 = 47613;
const FIXTURE: &str = "fixtures/sign_in/sign-in-e2e.lolo";
pub(super) const ISSUER: &str = "http://127.0.0.1:47613/issuer";
pub(super) const AUDIENCE: &str = "sign-in-e2e";
pub(super) const SUBJECT: &str = "u-ada";
const BOOT_BUDGET: Duration = Duration::from_secs(600);
const ANSWER_BUDGET: Duration = Duration::from_secs(20);

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn signing_key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32].into()).expect("a fixed P-256 scalar")
}

fn jwk() -> Json {
    let point = signing_key().verifying_key().to_encoded_point(false);
    json!({ "kty": "EC", "crv": "P-256", "kid": "k1", "alg": "ES256", "use": "sig",
        "x": b64(point.x().expect("x")), "y": b64(point.y().expect("y")) })
}

pub(super) fn token() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_secs();
    let head = b64(json!({ "alg": "ES256", "typ": "JWT", "kid": "k1" }).to_string().as_bytes());
    let body = b64(json!({ "iss": ISSUER, "aud": AUDIENCE, "sub": SUBJECT, "email": "ada@example.com", "name": "Ada",
        "iat": now, "exp": now + 3600, "auth_time": now }).to_string().as_bytes());
    let signed = format!("{head}.{body}");
    let signature: Signature = signing_key().sign(signed.as_bytes());
    format!("{signed}.{}", b64(&signature.to_bytes()))
}

/// The local key server: every request is answered with the key set; `fetches` counts them.
pub(super) fn serve_keys(port: u16, fetches: Arc<AtomicUsize>) {
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("the key server port is free");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).map(|n| n == 1).unwrap_or(false) {
                head.push(byte[0]);
            }
            fetches.fetch_add(1, Ordering::SeqCst);
            let body = json!({ "keys": [jwk()] }).to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncache-control: public, max-age=300\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
}

pub(super) fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().expect("the monorepo root")
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0)).expect("a free port").local_addr().expect("its address").port()
}

pub(super) struct Served {
    child: Child,
    pub(super) port: u16,
    _dir: PathBuf,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if std::thread::panicking() {
            if let Ok(log) = std::fs::read_to_string(self._dir.join("serve.log")) {
                eprintln!("--- orb serve log ({}) ---", self._dir.display());
                for line in log.lines().filter(|l| l.contains("ERROR") || l.contains("WARN") || l.contains("IDENTITY") || l.contains("refused")) {
                    eprintln!("{line}");
                }
            }
        }
        if std::env::var_os("SIGN_IN_E2E_KEEP").is_some() {
            eprintln!("--- kept {} (serve.log is the whole log) ---", self._dir.display());
            return;
        }
        let _ = std::fs::remove_dir_all(&self._dir);
    }
}

/// Serves the program `place` names, from a scratch folder `place` may first put files in.
pub(super) fn serve(orb: &str, label: &str, place: impl FnOnce(&Path) -> PathBuf) -> Served {
    let dir = std::env::temp_dir().join(format!("sign-in-e2e-{}-{label}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("data/rows")).expect("a scratch folder");
    std::os::unix::fs::symlink(workspace_root().join("node_modules"), dir.join("node_modules")).expect("the workspace packages");
    let fixture = place(&dir);
    let port = free_port();
    let child = Command::new(orb)
        .args(["serve", fixture.to_str().expect("a utf-8 path")])
        .current_dir(&dir)
        .env("PORT", port.to_string())
        .env("AUTH_PROVIDER", "oidc")
        .env("OIDC_ISSUER_URL", ISSUER)
        .env("OIDC_AUDIENCE", AUDIENCE)
        .env("CORS_ORIGIN", format!("http://127.0.0.1:{port}"))
        .env("ORB_HANDED_OFF", "1")
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(dir.join("serve.log")).expect("a log file"))
        .spawn()
        .expect("orb serve starts");
    let served = Served { child, port, _dir: dir };
    let started = Instant::now();
    while started.elapsed() < BOOT_BUDGET {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            if write!(stream, "GET /api/health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n").is_ok() {
                let mut status = String::new();
                if BufReader::new(&stream).read_line(&mut status).is_ok() && status.contains(" 200 ") {
                    return served;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("orb serve did not answer /api/health within {BOOT_BUDGET:?}");
}

/// One request on `stream`, keep-alive; answers the status and the body. Fails when no answer comes in time.
fn request(stream: &mut TcpStream, method: &str, path: &str, bearer: Option<&str>, body: &str) -> (u16, String) {
    request_within(ANSWER_BUDGET, stream, method, path, bearer, body)
}

pub(super) fn request_within(budget: Duration, stream: &mut TcpStream, method: &str, path: &str, bearer: Option<&str>, body: &str) -> (u16, String) {
    stream.set_read_timeout(Some(budget)).expect("a read timeout");
    let auth = bearer.map(|t| format!("authorization: Bearer {t}\r\n")).unwrap_or_default();
    write!(stream, "{method} {path} HTTP/1.1\r\nhost: x\r\n{auth}content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len())
        .expect("the request is sent");
    let mut reader = BufReader::new(stream.try_clone().expect("a reader"));
    let mut status = String::new();
    reader.read_line(&mut status).unwrap_or_else(|e| panic!("no answer to {method} {path}: {e}"));
    let code: u16 = status.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or_else(|| panic!("no status line for {method} {path}: {status:?}"));
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("a header line");
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).expect("the body");
    (code, String::from_utf8_lossy(&body).to_string())
}

fn who(port: u16, client: &str, bearer: Option<&str>) -> String {
    let mut mounting = TcpStream::connect(("127.0.0.1", port)).expect("a connection");
    let mount = json!({ "event": "$MOUNT", "clientId": client, "mount": [], "payload": {} }).to_string();
    let (code, answer) = request(&mut mounting, "POST", "/api/orbitals/Whoami/events", bearer, &mount);
    assert_eq!(code, 200, "the mount that sets the session up: {answer}");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("a connection");
    let body = json!({ "event": "WHO_AM_I", "targetTrait": "Asker", "clientId": client, "payload": {} }).to_string();
    let (code, answer) = request(&mut stream, "POST", "/api/orbitals/Whoami/events", bearer, &body);
    assert_eq!(code, 200, "{answer}");
    let answer: Json = orbital_core::json_value::from_json_str(&answer).expect("an EventResponse");
    answer["emittedEvents"].as_array().into_iter().flatten()
        .find(|e| e["event"] == "ANSWERED")
        .and_then(|e| e["payload"]["who"].as_str().map(str::to_string))
        .unwrap_or_else(|| panic!("no ANSWERED in {answer}"))
}

#[test]
fn a_cold_key_cache_sign_in_binds_the_viewer_and_keeps_its_connection_and_stream() {
    let Ok(orb) = std::env::var("SIGN_IN_E2E_ORB") else {
        eprintln!("SIGN_IN_E2E_ORB unset: skipped");
        return;
    };
    let fetches = Arc::new(AtomicUsize::new(0));
    serve_keys(KEY_PORT, Arc::clone(&fetches));
    let served = serve(&orb, "cold", |_| fixture(FIXTURE));
    let bearer = token();

    let mut kept = TcpStream::connect(("127.0.0.1", served.port)).expect("a connection");
    let (code, minted) = request(&mut kept, "POST", "/api/events/ticket?clientId=tab-1", Some(&bearer), "");
    assert_eq!(code, 200, "the signed-in mint answers: {minted}");
    assert!(fetches.load(Ordering::SeqCst) >= 1, "the key cache started cold, so the key set was fetched");
    let ticket = orbital_core::json_value::from_json_str::<Json>(&minted).expect("a ticket body")["ticket"].as_str().expect("a ticket").to_string();

    let (code, _) = request(&mut kept, "GET", "/api/health", None, "");
    assert_eq!(code, 200, "the mint's keep-alive connection answers its next request (G-CROSS-607)");

    let mut stream = TcpStream::connect(("127.0.0.1", served.port)).expect("a stream connection");
    stream.set_read_timeout(Some(ANSWER_BUDGET)).expect("a read timeout");
    write!(stream, "GET /api/events?clientId=tab-1&ticket={ticket} HTTP/1.1\r\nhost: x\r\naccept: text/event-stream\r\n\r\n").expect("the stream request");
    let mut status = String::new();
    BufReader::new(&stream).read_line(&mut status).expect("the stream answers");
    assert!(status.contains(" 200 "), "the ticket opens the live stream: {status:?}");

    assert_eq!(who(served.port, "tab-1", Some(&bearer)), SUBJECT, "a dispatch runs as the verified viewer");
    let before = fetches.load(Ordering::SeqCst);
    assert_eq!(who(served.port, "tab-2", Some(&bearer)), SUBJECT, "a second tab signs in too");
    assert_eq!(fetches.load(Ordering::SeqCst), before, "one key cache for the program: a new tab fetches nothing");
}

#[test]
fn control_a_request_with_no_bearer_runs_as_the_anonymous_viewer() {
    let Ok(orb) = std::env::var("SIGN_IN_E2E_ORB") else {
        eprintln!("SIGN_IN_E2E_ORB unset: skipped");
        return;
    };
    let served = serve(&orb, "anonymous", |_| fixture(FIXTURE));
    assert_eq!(who(served.port, "tab-3", None), "anonymous");
}

/// The key server the shared-answer tests share.
fn shared_keys() {
    static SERVED: std::sync::Once = std::sync::Once::new();
    SERVED.call_once(|| serve_keys(47615, Arc::new(AtomicUsize::new(0))));
}

/// What one tab hears of `asks` asks of the shared desk, in order: `view <n>`, or everything the step did when no view came.
fn asked_desk(port: u16, client: &str, bearer: Option<&str>, saving: bool, asks: usize) -> Vec<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("a connection");
    let mount = json!({ "event": "$MOUNT", "clientId": client, "mount": [{ "trait": "Tab", "event": "INIT" }], "route": "/", "payload": {} }).to_string();
    let (code, answer) = request(&mut stream, "POST", "/api/orbitals/Page/events", bearer, &mount);
    assert_eq!(code, 200, "the page mounts: {answer}");
    (0..asks)
        .map(|_| {
            let body = json!({ "event": "TICK", "targetTrait": "Tab", "clientId": client, "payload": { "saving": saving } }).to_string();
            let (code, answer) = request(&mut stream, "POST", "/api/orbitals/Page/events", bearer, &body);
            let told: Json = orbital_core::json_value::from_json_str(&answer).unwrap_or(Json::Null);
            let seen: Vec<String> = told["emittedEvents"].as_array().into_iter().flatten().map(|e| format!("{} {}", e["event"].as_str().unwrap_or("?"), e["payload"])).collect();
            match seen.iter().any(|e| e.starts_with("VIEW ")) {
                true => "view".to_string(),
                false => format!("{code} {seen:?} {}", answer.chars().take(600).collect::<String>()),
            }
        })
        .collect()
}

/// A tab names itself with a drawn value and asks a boot trait; the answer names the tab and must step the asking
/// session's own instance, whether or not the answering step also saves a row.
#[test]
fn a_shared_traits_answer_comes_back_to_the_tab_that_asked() {
    let Ok(orb) = std::env::var("SIGN_IN_E2E_ORB") else {
        eprintln!("SIGN_IN_E2E_ORB unset: skipped");
        return;
    };
    shared_keys();
    let served = serve(&orb, "shared-answer", |_| fixture("fixtures/sign_in/shared-answer-e2e.lolo"));
    let bearer = token();
    let mut wrong = Vec::new();
    for (who, bearer) in [("anonymous", None), ("signed in", Some(bearer.as_str()))] {
        for saving in [false, true] {
            let heard = asked_desk(served.port, &format!("{}-{saving}", who.replace(' ', "-")), bearer, saving, 3);
            if heard != ["view", "view", "view"] {
                wrong.push(format!("{who}, saving {saving}:\n  {}", heard.join("\n  ")));
            }
        }
    }
    assert!(wrong.is_empty(), "every ask is answered to its own tab:\n{}", wrong.join("\n"));
}

/// The served host, told of no program: `orb serve` runs its own and holds the circuit state, as a page it serves knows.
struct OwnHost(orbital_core::client::http::SyncServerBridge);

impl orbital_core::client::bridge::ServerBridge for OwnHost {
    fn register(&self, _: &orbital_core::OrbitalSchema) -> Result<orbital_core::client::bridge::HostTopology, orbital_core::client::http::BridgeError> {
        Ok(orbital_core::client::bridge::HostTopology::HoldsCircuitState)
    }

    fn send_event_with_options(&self, orbital: &str, event: &str, entity_id: Option<&str>, trait_name: Option<&str>, payload: orbital_core::Value) -> Result<orbital_core::effects::response::EventResponse, orbital_core::client::http::BridgeError> {
        self.0.send_event_with_options(orbital, event, entity_id, trait_name, payload)
    }

    fn send_request(&self, orbital: &str, request: &orbital_core::effects::response::EventRequest) -> Result<orbital_core::effects::response::EventResponse, orbital_core::client::http::BridgeError> {
        let answer = self.0.send_request(orbital, request);
        if std::env::var("PROBE_OUT").is_ok() {
            let asked = serde_json::to_value(request).expect("json");
            let told = answer.as_ref().ok().map(|a| serde_json::to_value(a).expect("json"));
            let names: Vec<String> = told.as_ref().and_then(|t| t["emittedEvents"].as_array().cloned()).into_iter().flatten().map(|e| format!("{}<{}", e["event"], e["source"]["trait"])).collect();
            if asked["event"] == "TAB_TICK" {
                std::fs::write(format!("{}/raw-tick.json", std::env::var("PROBE_OUT").expect("out")), json!({ "asked": asked, "told": told }).to_string()).expect("written");
            }
            println!("RAW asked {} mount {} traits {} already {} => {names:?} {:?}", asked["event"], asked["mount"], asked["traits"], asked["alreadyDelivered"], answer.as_ref().err());
        }
        answer
    }
}

/// The browser kernel of `program` driven against the server at `base`: what `Face`-like trait `shown` holds after `sent`.
fn browser_after(program: orbital_core::OrbitalSchema, base: &str, bearer: Option<&str>, open: Option<&str>, sent: &[(&str, &str, Json)], shown: &str) -> (Json, Vec<String>) {
    use orbital_core::client::client_kernel::{ClientIn, PortDriver};
    let bridge = orbital_core::client::http::SyncServerBridge::new(base);
    bridge.set_bearer(bearer.map(str::to_string));
    let client = PortDriver::new(program, format!("browser-{shown}-{}", bearer.is_some()), Some(Arc::new(OwnHost(bridge))), None).unwrap_or_else(|e| panic!("load: {e}"));
    let mut said = Vec::new();
    if let Some(path) = open {
        client.post(ClientIn::Navigate { path: path.into(), params: None, crumb: None, replace: None });
        said.extend(client.run_blocking(0).iter().map(|out| format!("open {out:?}").chars().take(700).collect::<String>()));
    }
    for (trait_name, event, payload) in sent {
        let payload = serde_json::from_value(payload.clone()).expect("a payload");
        client.post(ClientIn::Dispatch { trait_name: (*trait_name).into(), entity_id: None, event: (*event).into(), payload: Some(payload) });
        said.extend(client.run_blocking(10).iter().map(|out| format!("{event} {out:?}").chars().take(2500).collect::<String>()));
    }
    (serde_json::to_value(&client.port().kernel().snapshot_trait(shown, None).entity).expect("a row"), said)
}

/// The program `source` as a browser runs it: resolved by `orb`, then its client half.
fn browser_program(orb: &str, source: &Path, served: &Served) -> String {
    let resolved = served._dir.join("app.orb");
    let made = Command::new(orb)
        .args(["resolve", source.to_str().expect("a utf-8 path"), "--output", resolved.to_str().expect("a utf-8 path")])
        .current_dir(&served._dir)
        .env("ORB_HANDED_OFF", "1")
        .output()
        .expect("orb resolve starts");
    assert!(made.status.success(), "the program resolves: {}", String::from_utf8_lossy(&made.stderr));
    let whole = orbital_core::json_value::program_from_json(&std::fs::read(&resolved).expect("app.orb")).unwrap_or_else(|e| panic!("parse: {e}"));
    orbital_shell_typescript::client_program_orb(&whole).unwrap_or_else(|e| panic!("client program: {e}"))
}

/// The same answer in the browser: the page's own kernel sends the tick, and the page's trait takes what the tab emits.
#[test]
fn a_shared_traits_answer_reaches_the_page_in_the_browser() {
    let Ok(orb) = std::env::var("SIGN_IN_E2E_ORB") else {
        eprintln!("SIGN_IN_E2E_ORB unset: skipped");
        return;
    };
    let source = fixture("fixtures/sign_in/shared-answer-e2e.lolo");
    let served = serve(&orb, "shared-browser", |_| source.clone());
    let text = browser_program(&orb, &source, &served);
    let program = || orbital_core::json_value::program_from_json(text.as_bytes()).unwrap_or_else(|e| panic!("parse: {e}"));
    let base = format!("http://127.0.0.1:{}", served.port);
    for saving in [false, true] {
        let ask = ("Clock", "START", json!({ "saving": saving }));
        let (shown, said) = browser_after(program(), &base, None, Some("/"), &[ask.clone(), ask], "Face");
        assert!(shown["asks"].as_f64().is_some_and(|n| n >= 1.0), "saving {saving}: the page shows the answer: {shown}\n{}", said.join("\n"));
    }
}

/// A signed-in page that asks while it opens is told the news on every start of the browser's kernel, though the tab's own
/// server half never says the same news twice: each start opens the page anew under the tab's one client id (EXEC-SEED-8).
#[test]
fn a_signed_in_page_is_told_again_each_time_the_browsers_kernel_starts() {
    use orbital_core::client::client_kernel::{ClientIn, PortDriver};
    use orbital_core::runtime::kernel::page_circuit::HostCredential;
    let Ok(orb) = std::env::var("SIGN_IN_E2E_ORB") else {
        eprintln!("SIGN_IN_E2E_ORB unset: skipped");
        return;
    };
    shared_keys();
    let source = fixture("fixtures/sign_in/shared-answer-e2e.lolo");
    let served = serve(&orb, "shared-restart", |_| source.clone());
    let text = browser_program(&orb, &source, &served);
    let mut wrong = Vec::new();
    for (path, held) in [("/", false), ("/", true), ("/private", true)] {
        for start in ["first start", "second start"] {
            let bridge = orbital_core::client::http::SyncServerBridge::new(format!("http://127.0.0.1:{}", served.port));
            bridge.set_bearer(held.then(token));
            let program = orbital_core::json_value::program_from_json(text.as_bytes()).unwrap_or_else(|e| panic!("parse: {e}"));
            let client = PortDriver::new(program, format!("restart-{held}-{}", path.len()), Some(Arc::new(OwnHost(bridge))), None).unwrap_or_else(|e| panic!("load: {e}"));
            let mut said = Vec::new();
            let mut post = |input| {
                client.post(input);
                said.extend(client.run_blocking(0).iter().map(|out| format!("{out:?}").chars().take(1500).collect::<String>()));
            };
            if held {
                post(ClientIn::Credential { credential: HostCredential::Restoring, subject: None });
            }
            post(ClientIn::Navigate { path: path.into(), params: None, crumb: None, replace: None });
            if held {
                post(ClientIn::Credential { credential: HostCredential::Held, subject: Some(SUBJECT.into()) });
            }
            let news = serde_json::to_value(&client.port().kernel().snapshot_trait("Face", None).entity).expect("a row")["news"].clone();
            if news != "all is well" {
                wrong.push(format!("{path}, signed in {held}, {start}: {news}\n    {}", said.join("\n    ")));
            }
        }
    }
    assert!(wrong.is_empty(), "the page shows the news:\n{}", wrong.join("\n"));
}

#[test]
fn probe_review_page() {
    use orbital_core::client::client_kernel::{ClientIn, PortDriver};
    use orbital_core::runtime::kernel::page_circuit::HostCredential;
    let (Ok(file), Ok(base)) = (std::env::var("PROBE_PROGRAM"), std::env::var("PROBE_BASE")) else { return };
    let text = std::fs::read(file).expect("the program");
    let stamp = chrono::Utc::now().timestamp_millis();
    for start in 0..2 {
        let bridge = orbital_core::client::http::SyncServerBridge::new(&base);
        bridge.set_bearer(std::env::var("PROBE_BEARER").ok());
        let program = orbital_core::json_value::program_from_json(&text).unwrap_or_else(|e| panic!("parse: {e}"));
        let client = PortDriver::new(program, format!("probe-{stamp}"), Some(Arc::new(OwnHost(bridge))), None).unwrap_or_else(|e| panic!("load: {e}"));
        let show = |what: &str, outs: Vec<orbital_core::client::client_kernel::ClientOut>| {
            for out in outs {
                let text = format!("{out:?}");
                let told: Vec<&str> = ["TAB_VIEW", "TAB_TICK", "CHANGE_TOLD", "WHO_DRAWN", "REVIEW_OPEN", "AGENT_PRESENCE"].into_iter().filter(|n| text.contains(n)).collect();
                if let orbital_core::client::client_kernel::ClientOut::Folded { response, .. } = &out {
                    let json = serde_json::to_value(response).expect("json");
                    if told.contains(&"TAB_VIEW") {
                        for e in json["emittedEvents"].as_array().into_iter().flatten() {
                            println!("EMIT {start} {} source {} external {} rest {:?}", e["event"], e["source"], e["external"], e.as_object().map(|o| o.keys().collect::<Vec<_>>()));
                        }
                        std::fs::write(format!("{}/answer-{start}.json", std::env::var("PROBE_OUT").expect("out")), json.to_string()).expect("written");
                    }
                }
                println!("PROBE {start} {what}: {} {told:?}", text.chars().take(330).collect::<String>());
            }
            let row = serde_json::to_value(&client.port().kernel().snapshot_trait("ReviewWorkspace", None).entity).expect("a row");
            println!("PROBE {start} {what} => stage {} viewAt {}", row["view"]["stage"], row["viewAt"]);
        };
        client.post(ClientIn::Credential { credential: HostCredential::Restoring, subject: None });
        client.post(ClientIn::Navigate { path: "/review/review-fixture/test".into(), params: None, crumb: None, replace: None });
        show("open", client.run_blocking(0));
        client.post(ClientIn::Credential { credential: HostCredential::Held, subject: Some("probe".into()) });
        show("held", client.run_blocking(1));
        for t in [2_000, 31_000] {
            show("later", client.run_blocking(t));
        }
    }
}
