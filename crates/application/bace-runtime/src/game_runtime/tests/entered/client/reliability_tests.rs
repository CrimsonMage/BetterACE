use super::*;
use bace_transport::{Peer, PeerControl, PeerSeeds};

fn connected_pair() -> (UdpSocket, SocketAddr, Client, Peer) {
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    let address = server.local_addr().unwrap();
    let mut client = Client::connect_to(address, "Account", "127.0.0.1".parse().unwrap());
    let mut incoming = [0; 1024];
    let (_, client_address) = server.recv_from(&mut incoming).unwrap();

    let seeds = PeerSeeds {
        client: 4,
        server: 9,
    };
    let peer = Peer::new(PeerConfig::default(), seeds, 0).unwrap();
    client.bind(SessionKey {
        id: 1,
        generation: 1,
    });
    client.keys = Some(ClientKeys::new(seeds.server));
    client.sender = Some(Isaac::new(seeds.client));
    (server, client_address, client, peer)
}

#[test]
fn requested_logoff_datagram_is_replayed_and_then_evicted_on_ack() {
    let (server, client_address, mut client, mut peer) = connected_pair();
    let address = server.local_addr().unwrap();
    let mut incoming = [0; 1024];
    let logoff = opcode::GameMessageOpcode::CharacterLogOff.0.to_le_bytes();
    client.send_to(address, 1, 9, &logoff, 1024);
    let (size, _) = server.recv_from(&mut incoming).unwrap();
    let original = incoming[..size].to_vec();
    let next = [1, 2, 3, 4];
    client.send_to(address, 1, 9, &next, 1024);
    let (size, _) = server.recv_from(&mut incoming).unwrap();
    // The server sees the next packet first and asks for the missing logoff.
    assert!(
        peer.receive(&incoming[..size], 1)
            .unwrap()
            .messages
            .is_empty()
    );
    let request = peer
        .poll(2, 0.0)
        .unwrap()
        .into_iter()
        .find(|bytes| Datagram::decode(bytes).unwrap().header.flags == flags::REQUEST_RETRANSMIT)
        .unwrap();
    server.send_to(&request, client_address).unwrap();
    client.drain_packets(address, address, 2, false);

    let (size, _) = server.recv_from(&mut incoming).unwrap();
    let replay = Datagram::decode(&incoming[..size]).unwrap();
    let original = Datagram::decode(&original).unwrap();
    assert_eq!(replay.header.sequence, original.header.sequence);
    assert_eq!(
        replay.header.flags,
        original.header.flags | flags::RETRANSMISSION
    );
    assert_eq!(replay.body, original.body);
    let delivered = peer.receive(&incoming[..size], 3).unwrap().messages;
    assert_eq!(delivered.len(), 2);
    assert_eq!(delivered[0].bytes, logoff);
    assert_eq!(delivered[1].bytes, next);
    assert_eq!(client.packet_sequence, 4);
    assert_eq!(client.message_sequence, 3);
    assert_eq!(client.retransmission_counts(), (1, 0));

    let ack = peer
        .poll(2_003, 0.0)
        .unwrap()
        .into_iter()
        .find(|bytes| Datagram::decode(bytes).unwrap().header.flags == flags::ACK_SEQUENCE)
        .unwrap();
    server.send_to(&ack, client_address).unwrap();
    client.drain_packets(address, address, 2_003, false);
    assert!(client.sent.retransmit(2).unwrap().is_none());
    assert!(client.sent.retransmit(3).unwrap().is_some());
}

#[test]
fn sequenced_time_sync_exposes_a_lost_final_selection_without_a_new_action() {
    let (server, client_address, mut client, mut peer) = connected_pair();
    let address = server.local_addr().unwrap();
    let mut incoming = [0; 1024];
    let mut message = Writer::new();
    message.u32(opcode::GameMessageOpcode::CharacterEnterWorld.0);
    message.u32(0x5000_0075);
    message.string16("LoadTail").unwrap();
    let selection = message.into_bytes();
    client.send_to(address, 1, 9, &selection, 1024);
    let (size, _) = server.recv_from(&mut incoming).unwrap();
    let original = incoming[..size].to_vec();

    // Only transport controls follow the missing last application packet.
    client.send_time_sync_to(address, 1, 4.0);
    let (size, _) = server.recv_from(&mut incoming).unwrap();
    assert!(
        peer.receive(&incoming[..size], 4_000)
            .unwrap()
            .messages
            .is_empty()
    );
    let request = peer
        .poll(4_001, 0.0)
        .unwrap()
        .into_iter()
        .find(|bytes| Datagram::decode(bytes).unwrap().header.flags == flags::REQUEST_RETRANSMIT)
        .unwrap();
    server.send_to(&request, client_address).unwrap();
    client.drain_packets(address, address, 4_001, false);

    let (size, _) = server.recv_from(&mut incoming).unwrap();
    let replay = Datagram::decode(&incoming[..size]).unwrap();
    let original = Datagram::decode(&original).unwrap();
    assert_eq!(replay.header.sequence, original.header.sequence);
    assert_eq!(replay.body, original.body);
    let delivered = peer.receive(&incoming[..size], 4_002).unwrap();
    assert_eq!(delivered.messages.len(), 1);
    assert_eq!(delivered.messages[0].bytes, selection);
    assert_eq!(delivered.controls, [PeerControl::ClientTime(4.0)]);
    assert_eq!(client.packet_sequence, 4);
    assert_eq!(client.message_sequence, 2);
    assert_eq!(client.retransmission_counts(), (1, 0));
}
