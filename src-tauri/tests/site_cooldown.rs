//! Isolated process: the production-wide gate must not leak into unrelated tests.
use ehviewer_windows11_lib::client::{client, cooldown, diag, err::EhError};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

#[tokio::test]
async fn ban_stops_requests_without_saving_response_content() {
    let dir = std::env::temp_dir().join(format!("ehv-ban-site-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("site.json");
    cooldown::init(path.clone(), |_| {});
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut header = [0; 4096];
        assert!(socket.read(&mut header).unwrap() > 0);
        let body = "This IP address has been temporarily banned due to an excessive request rate. The ban expires in 3 hours and 54 minutes";
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
        listener
    });
    let pending = tokio::spawn(async {
        cooldown::interruptible(std::future::pending::<Result<(), EhError>>()).await
    });
    assert!(matches!(
        client::get_text(&url, None).await,
        Err(EhError::Banned(Some(14040)))
    ));
    let listener = server.join().unwrap();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(1), pending)
            .await
            .unwrap()
            .unwrap(),
        Err(EhError::Cooling)
    ));
    assert!(matches!(
        client::get_text(&url, None).await,
        Err(EhError::Cooling)
    ));
    assert!(matches!(
        client::get_bytes(&url, None).await,
        Err(EhError::Cooling)
    ));
    assert!(matches!(
        client::post_json(&url, &serde_json::json!({})).await,
        Err(EhError::Cooling)
    ));
    assert!(matches!(
        client::get_bytes_with_progress(&url, None, |_, _| {}).await,
        Err(EhError::Cooling)
    ));
    let report = diag::run().await;
    assert!(!report.ok && report.steps.len() == 1);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(saved["until"].is_u64() && saved["estimated"] == false);
    assert!(saved.as_object().unwrap().values().all(|v| !v.is_string()));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
