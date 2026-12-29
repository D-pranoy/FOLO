//! Starting a node in a test on a port nothing else can take.
#![allow(dead_code)]

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use folo_node::cli::RunArgs;
use tokio::task::JoinHandle;

/// Answers the photosensitivity warning in a home whose node hasn't run yet, without the flash
/// limiter: its light output isn't held then (ADR-0049).
pub fn answer_the_warning(home: &Path) {
    let answer = r#"{"state": "answered", "limiter": false, "answered_at": 1766600000}"#;
    std::fs::write(home.join("flash-warning.json"), answer).unwrap();
}

/// Arguments for a node on a free port, and the port. The port stays bound from here until the
/// node has ended, so no other test or process gets it in between.
pub fn on_a_port_of_its_own() -> (RunArgs, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let args = RunArgs {
        port: Some(port.to_string()),
        listener: Some(Arc::new(listener)),
        ..RunArgs::default()
    };
    (args, port)
}

/// Waits until the node answers a request, and says so at once when it ended instead. The port
/// takes connections before the node serves it, so connecting alone tells nothing.
pub async fn answers(port: u16, node: &mut JoinHandle<u8>) {
    let answered = tokio::task::spawn_blocking(move || {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        let host = format!("Host: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
        stream.write_all(format!("GET /api/v1/zones HTTP/1.1\r\n{host}").as_bytes())?;
        stream.read_exact(&mut [0; 12])
    });
    tokio::select! {
        ended = node => panic!("the node ended before it answered: exit status {ended:?}"),
        answer = answered => answer.unwrap().expect("the node answers"),
    }
}
