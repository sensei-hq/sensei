//! F1 reds: `sensei --daemon-url` / `SENSEI_DAEMON_URL` must address a
//! non-default port. Each test spins a stub daemon on an ephemeral port, runs
//! `sensei models status` through the override, and asserts the stub's marker
//! model prints — which only happens when the CLI reads the stub's 200 body.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

const MARKER: &str = "daemon-url-proof";

fn stub_daemon() -> (u16, std::thread::JoinHandle<()>) {
    // One body for every path: `/health` reads its version (the CLI's own, so
    // no mismatch), the provision status reads its models.
    let body = format!(
        r#"{{"version":"{}","models":[{{"id":"{MARKER}","phase":{{"phase":"ready"}}}}]}}"#,
        env!("CARGO_PKG_VERSION")
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("stub bind");
    let port = listener.local_addr().expect("stub addr").port();
    let handle = std::thread::spawn(move || {
        // Nonblocking accept with an idle deadline: serve every connection
        // the client opens, then exit — no lingering thread past the join (N1).
        listener.set_nonblocking(true).expect("stub nonblocking");
        let mut idle_since = std::time::Instant::now();
        loop {
            let mut stream = match listener.accept() {
                Ok((stream, _)) => {
                    idle_since = std::time::Instant::now();
                    stream
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if idle_since.elapsed() > Duration::from_secs(5) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                Err(_) => return,
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut head = vec![0u8; 4096];
            let mut read = 0;
            while read < head.len() {
                match stream.read(&mut head[read..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        read += n;
                        if head[..read].windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (port, handle)
}

fn run_probe(configure: &dyn Fn(&mut Command)) -> String {
    let bin = env!("CARGO_BIN_EXE_sensei");
    let mut cmd = Command::new(bin);
    cmd.env_remove("SENSEI_DAEMON_URL");
    configure(&mut cmd);
    let output = cmd.output().expect("run sensei models status");
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn cli_flag_override_reaches_ephemeral_port() {
    let (port, stub) = stub_daemon();
    let target = format!("127.0.0.1:{port}");
    let out = run_probe(&|cmd| {
        cmd.arg("--daemon-url").arg(&target).args(["models", "status"]);
    });
    assert!(out.contains(MARKER), "flag override did not reach the stub daemon: {out}");
    stub.join().expect("stub join");
}

#[test]
fn cli_env_override_reaches_ephemeral_port() {
    let (port, stub) = stub_daemon();
    let target = format!("http://127.0.0.1:{port}");
    let out = run_probe(&|cmd| {
        cmd.env("SENSEI_DAEMON_URL", &target).args(["models", "status"]);
    });
    assert!(out.contains(MARKER), "env override did not reach the stub daemon: {out}");
    stub.join().expect("stub join");
}
