//! Compare two builds on identical public input, without writing page data.
//! Run the candidate with the baseline example binary path followed by URLs.
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Instant;

use adapter_api::mock::MockAdapter;
use adapter_api::{BrowserAdapter, TargetInfo, TargetKind, WaitPredicate};
use adapter_cdp::CdpAdapter;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use state_core::capture::PageCapture;
use state_core::ids::ConnectionEpoch;
use state_engine::session::CaptureSession;
use state_harness::{BrowserSession, ToolServer};

fn capture(url: &str) -> PageCapture {
    let mut adapter = CdpAdapter::launch().expect("launch");
    let target = adapter.open_target("about:blank").unwrap();
    adapter.navigate(target, url).unwrap();
    let _ = adapter
        .wait(&WaitPredicate::NavigationComplete { target })
        .unwrap();
    let mut session = CaptureSession::new(ConnectionEpoch::new(1));
    session.set_target(Some(target));
    session.observe_best_effort(&mut adapter).unwrap().capture
}

fn measure(input: PageCapture) -> Value {
    let epoch = input.connection_epoch;
    let adapter = MockAdapter::new()
        .with_target(TargetInfo {
            target: input.documents[0].target,
            kind: TargetKind::Page,
            url: input.documents[0].url.clone(),
            title: String::new(),
        })
        .with_capture(input);
    let mut server = ToolServer::new(BrowserSession::new(Box::new(adapter), epoch));
    let mut hash = Sha256::new();
    let mut times = Vec::new();
    for (name, args) in [
        ("state_observe", json!({})),
        ("state_find", json!({"name":"17"})),
        ("state_find", json!({"name":"__missing__","action":"click"})),
        ("state_find", json!({"role":"link"})),
        ("state_find", json!({"action":"click"})),
        (
            "state_entities",
            json!({"query":"17","include_fields":true}),
        ),
        ("state_observe", json!({"refresh":false})),
    ] {
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":name,"arguments":args}});
        let start = Instant::now();
        let answer = server.handle(&request).unwrap();
        times.push(start.elapsed().as_micros());
        assert_eq!(answer["result"]["isError"], false, "{name}");
        hash.update(serde_json::to_vec(&answer).unwrap());
    }
    json!({"digest":format!("{:x}",hash.finalize()),"us":times})
}

fn replay(binary: &std::path::Path, data: &[u8]) -> Value {
    use std::io::Write;
    let mut child = Command::new(binary)
        .arg("--replay")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(data).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let baseline = args.next().expect("baseline executable and URLs");
    if baseline == "--replay" {
        let mut bytes = Vec::new();
        std::io::stdin().read_to_end(&mut bytes).unwrap();
        println!("{}", measure(serde_json::from_slice(&bytes).unwrap()));
        return;
    }
    let candidate = std::env::current_exe().unwrap();
    for (index, url) in args.enumerate() {
        let input = capture(&url);
        let count: usize = input.documents.iter().map(|d| d.nodes.len()).sum();
        let data = serde_json::to_vec(&input).unwrap();
        drop(input);
        let mut samples = Vec::new();
        let mut expected = None;
        for binary in [
            std::path::Path::new(&baseline),
            &candidate,
            &candidate,
            std::path::Path::new(&baseline),
        ] {
            let result = replay(binary, &data);
            assert_eq!(
                expected.get_or_insert_with(|| result["digest"].clone()),
                &result["digest"]
            );
            samples.push(result["us"].clone());
        }
        println!(
            "{}",
            json!({"index":index,"nodes":count,"equal":true,"abba_us":samples})
        );
    }
}
