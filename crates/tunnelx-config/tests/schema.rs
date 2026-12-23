use tunnelx_config::parse;
const GOOD: &str = r#"
version=1
[servers.s]
host="localhost"
username="user"
auth="password"
password_secret_ref="db.password"
[tunnels.t]
server="s"
type="remote_socks5"
listen={port=1080}
"#;
#[test]
fn safe_defaults() {
    let config = parse(GOOD).unwrap();
    assert_eq!(
        config.tunnels["t"].kind.listen().to_string(),
        "127.0.0.1:1080"
    );
    assert_eq!(config.servers["s"].port, 22);
}
#[test]
fn invalid_configs_are_redacted() {
    for bad in [
        GOOD.replace("version=1", "version=2"),
        GOOD.replace("port=1080", "port=0"),
        GOOD.replace("port=1080", "host='0.0.0.0',port=1080"),
        GOOD.replace("port=1080", "host='::',port=1080"),
        GOOD.replace("remote_socks5", "local_tcp"),
        GOOD.replace("db.password", "../secret"),
        GOOD.replace("server=\"s\"", "server='missing'"),
        GOOD.replace("[tunnels.t]", "password='must-never-leak'\n[tunnels.t]"),
        format!("{GOOD}destination={{host='localhost',port=80}}"),
        GOOD.replace("auth=", "private_key_file='/tmp/test'\nauth="),
    ] {
        assert!(
            !parse(&bad)
                .err()
                .unwrap()
                .to_string()
                .contains("must-never-leak")
        );
    }
}
