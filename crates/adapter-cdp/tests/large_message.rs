//! Transport regressions for large WebSocket messages.

use std::net::TcpListener;
use std::thread;

use adapter_cdp::cdp::CdpClient;

/// A large accessibility tree on a big document exceeds tungstenite's 16 MiB
/// default frame limit. The client must accept it instead of reporting a
/// disconnected transport.
#[test]
fn a_message_larger_than_the_default_frame_limit_is_read() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let payload = "x".repeat(20 * 1024 * 1024);
    let event = format!(r#"{{"method":"Test.large","params":{{"data":"{payload}"}}}}"#);
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut socket = tungstenite::accept(stream).expect("handshake");
        socket
            .send(tungstenite::Message::Text(event.into()))
            .expect("send large message");
        // Keep the socket open until the client has read the message.
        std::thread::sleep(std::time::Duration::from_millis(200));
    });

    let mut client =
        CdpClient::connect(&format!("ws://127.0.0.1:{port}/devtools/browser")).expect("connect");
    let received = client
        .next_event(std::time::Duration::from_secs(5))
        .expect("read a 20 MiB message");
    assert_eq!(received.method, "Test.large");
    assert_eq!(
        received.params["data"].as_str().map(str::len),
        Some(payload.len())
    );
    server.join().expect("server");
}
