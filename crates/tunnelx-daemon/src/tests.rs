use super::*;
#[test]
fn bounded_backoff_and_exhaustion() {
    for jitter in [0, 250, u32::MAX] {
        assert!((1000..=1250).contains(&backoff(0, jitter).as_millis()));
        assert!((2000..=2250).contains(&backoff(1, jitter).as_millis()));
        assert!(backoff(u32::MAX, jitter) <= Duration::from_secs(60));
    }
    assert!(can_retry(&ForwardError::Timeout, true, Some(1), 0));
    assert!(!can_retry(&ForwardError::Timeout, true, Some(1), 1));
    assert!(!can_retry(&ForwardError::Timeout, false, None, 0));
    for error in [
        ForwardError::Conflict,
        SshError::Mismatch.into(),
        SshError::Auth.into(),
        SshError::Denied.into(),
    ] {
        assert!(!can_retry(&error, true, None, 0));
    }
}
#[tokio::test]
async fn independent_lifecycle() {
    let config = tunnelx_config::parse(
        r#"
version=1
[servers.a]
host="127.0.0.1"
username="tester"
auth="password"
password_secret_ref="test"
[tunnels.one]
server="a"
type="local_socks5"
listen={port=12001}
[tunnels.two]
server="a"
type="remote_socks5"
enabled=false
listen={port=12002}
"#,
    )
    .unwrap();
    let mut manager = Manager::new(config, Store::new(None)).unwrap();
    assert!(manager.apply(Command::Start("two".into())).await.is_err());
    assert!(
        manager
            .apply(Command::Start("absent".into()))
            .await
            .is_err()
    );
    let snapshot = manager.apply(Command::Start("one".into())).await.unwrap();
    assert_eq!(snapshot[0].state, State::Starting);
    assert_eq!(snapshot[1].state, State::Stopped);
    let snapshot = manager.apply(Command::Stop("one".into())).await.unwrap();
    assert!(snapshot.iter().all(|s| s.state == State::Stopped));
    let snapshot = manager.apply(Command::StartAll).await.unwrap();
    assert_eq!(snapshot[0].state, State::Starting);
    assert_eq!(snapshot[1].state, State::Stopped);
    let snapshot = manager.apply(Command::StopAll).await.unwrap();
    assert!(snapshot.iter().all(|s| s.state == State::Stopped));
}
