use tunnelx_ipc::{Command, decode, read_frame};
#[test]
fn strict_version_and_method() {
    let valid =
        r#"{"id":42,"jsonrpc":"2.0","method":"tunnel.start","params":{"api_version":1,"id":"db"}}"#;
    let (id, cmd) = decode(valid.as_bytes()).unwrap();
    assert_eq!(id, 42);
    assert_eq!(cmd, Command::Start("db".into()));
    for (from, to, code) in [
        ("2.0", "1.0", -32600),
        ("version\":1", "version\":2", -32001),
        ("tunnel.start", "server.exec", -32601),
        ("db", "", -32602),
    ] {
        assert_eq!(
            decode(valid.replace(from, to).as_bytes())
                .unwrap_err()
                .error
                .code,
            code
        );
    }
}
#[tokio::test]
async fn frame_requires_newline_and_is_bounded() {
    assert!(read_frame(&b"{}"[..]).await.is_err());
    assert!(read_frame(&vec![b' '; 70000][..]).await.is_err());
    assert_eq!(read_frame(&b"{}\n"[..]).await.unwrap(), b"{}\n");
}

#[tokio::test]
#[cfg(unix)]
async fn refuses_live_or_insecure_socket_and_recovers_stale_socket() {
    use std::{
        fs,
        os::unix::{
            fs::{DirBuilderExt, PermissionsExt},
            net::UnixListener,
        },
    };
    use tunnelx_ipc::Server;
    let dir = std::env::temp_dir().join(format!("tunnelx-ipc-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let path = dir.join("test.sock");
    let live = UnixListener::bind(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(Server::bind(path.clone()).is_err());
    assert!(path.exists());
    drop(live);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(Server::bind(path.clone()).is_err());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let server = Server::bind(path.clone()).unwrap();
    drop(server);
    assert!(!path.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn same_user_pipe_exchanges_and_excludes_other_instances() {
    use tunnelx_ipc::{Server, Snapshot, call, read_request, respond};
    let name = std::path::PathBuf::from(format!("integration-{}", std::process::id()));
    let mut server = Server::bind(name.clone()).unwrap();
    assert!(Server::bind(name.clone()).is_err());
    for _ in 0..2 {
        let (result, ()) = tokio::join!(call(&name, Command::Status), async {
            let mut stream = server.accept().await.unwrap();
            let (id, command) = decode(&read_request(&mut stream).await.unwrap()).unwrap();
            assert_eq!(command, Command::Status);
            respond(&mut stream, Ok((id, Ok(Snapshot::new(vec![])))))
                .await
                .unwrap();
        });
        assert!(result.unwrap().tunnels.is_empty());
    }
    assert!(Server::bind("../invalid".into()).is_err());
}
