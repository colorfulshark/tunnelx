use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};
use tunnelx_socks5::handshake;

#[tokio::test]
async fn address_formats_and_fragmentation() {
    for (addr, host) in [
        (vec![1, 127, 0, 0, 1], "127.0.0.1"),
        (vec![3, 3, 98, 97, 114], "bar"),
        (
            [vec![4], std::net::Ipv6Addr::LOCALHOST.octets().to_vec()].concat(),
            "::1",
        ),
    ] {
        let (mut client, mut server) = duplex(2);
        let (result, ()) = tokio::join!(handshake(&mut server), async {
            client.write_all(&[5, 2, 2, 0]).await.unwrap();
            assert_eq!(client.read_u16().await.unwrap(), 0x0500);
            client.write_all(&[5, 1, 0]).await.unwrap();
            client.write_all(&addr).await.unwrap();
            client.write_u16(443).await.unwrap();
        });
        let target = result.unwrap();
        assert_eq!(target.host, host);
        assert_eq!(target.port, 443);
    }
}
#[tokio::test]
async fn rejects_bad_or_incomplete_requests() {
    for (request, code) in [
        (vec![5, 3, 0, 1], 7),
        (vec![5, 1, 0, 9], 8),
        (vec![5, 1, 0, 3, 0], 8),
        (vec![5, 1, 0, 3, 2, 97, 0, 0, 80], 8),
        (vec![5, 1, 0, 1, 1, 2, 3, 4, 0, 0], 1),
        (vec![4, 1, 0, 1], 1),
        (vec![5, 1, 1, 1], 1),
        (vec![5, 1, 0, 4, 1], 0),
    ] {
        let (mut client, mut server) = duplex(64);
        client.write_all(&[5, 1, 0]).await.unwrap();
        client.write_all(&request).await.unwrap();
        client.shutdown().await.unwrap();
        assert!(handshake(&mut server).await.is_err());
        assert_eq!(client.read_u16().await.unwrap(), 0x0500);
        if code != 0 {
            assert_eq!(client.read_u16().await.unwrap(), 0x0500 + code);
        }
    }
    for greeting in [[5, 1, 2], [5, 0, 0], [4, 1, 0]] {
        let (mut client, mut server) = duplex(64);
        client.write_all(&greeting).await.unwrap();
        assert!(handshake(&mut server).await.is_err());
        if greeting[0] == 5 {
            assert_eq!(client.read_u16().await.unwrap(), 0x05ff);
        }
    }
}
