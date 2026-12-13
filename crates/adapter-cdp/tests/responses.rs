//! Transport contract at the point where a response releases its result.

use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use adapter_cdp::cdp::{CdpClient, CdpError};
use serde_json::{Value, json};
use tungstenite::Message;

#[test]
fn only_matching_successful_responses_deliver_results() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut ws = tungstenite::accept(stream).expect("handshake");
        for reply in [
            json!({"id":1,"result":{"nodes":[{"name":"λ","children":[null,1]}]}}),
            json!({"id":2}),
            json!({"id":3,"result":null}),
            json!({"id":4,"error":{"code":-1,"message":"blocked"},"result":"ignore"}),
            json!({"id":99,"result":"wrong request"}),
        ] {
            let request = ws.read().expect("command").into_text().expect("text");
            let command: Value = serde_json::from_str(&request).expect("JSON");
            if command["id"] == 1 || command["id"] == 4 {
                let event = json!({"method":"DOM.updated","sessionId":"tab","params":{"seq":command["id"]}});
                ws.send(Message::text(event.to_string())).expect("event");
            }
            ws.send(Message::text(reply.to_string())).expect("reply");
        }
    });

    let mut client = CdpClient::connect(&format!("ws://{addr}")).expect("connect");
    let mut call = || client.call_with_timeout("Test.read", json!({}), Duration::from_secs(5));
    assert_eq!(
        call().expect("nested result"),
        json!({"nodes":[{"name":"λ","children":[null,1]}]})
    );
    assert_eq!(call().expect("missing result"), Value::Null);
    assert_eq!(call().expect("explicit null"), Value::Null);
    assert!(matches!(call(), Err(CdpError::Protocol { method, message })
        if method == "Test.read" && message == "blocked (code -1)"));
    assert!(matches!(call(), Err(CdpError::InvalidResponse(message))
        if message.contains("expected response id 5") && message.contains("99")));
    let events = client.take_events();
    assert_eq!(events.len(), 2);
    for (event, seq) in events.iter().zip([1, 4]) {
        assert_eq!(event.method, "DOM.updated");
        assert_eq!(event.session_id.as_deref(), Some("tab"));
        assert_eq!(event.params, json!({"seq":seq}));
    }
    server.join().expect("server");
}
