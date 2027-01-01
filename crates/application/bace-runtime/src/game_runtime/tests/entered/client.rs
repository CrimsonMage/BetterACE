//! Minimal transport peer for real UDP lifecycle inputs and reliable output.
use super::*;
use bace_transport::{PeerConfig, RetransmitCache};
use bace_wire::*;
use std::net::{SocketAddr, UdpSocket};

#[cfg(test)]
mod reliability_tests;

pub(super) async fn negotiate_dat_for_pair(
    runtime: &mut GameRuntime,
    first: &mut Client,
    second: &mut Client,
    key: SessionKey,
) {
    let interrogation = opcode::GameMessageOpcode::DDD_Interrogation.0.to_le_bytes();
    poll_until_pair(runtime, first, second, |_, _, client| {
        client
            .messages
            .iter()
            .any(|message| message.queue == 5 && message.bytes.starts_with(&interrogation))
    })
    .await;
    second.send_message_on_queue(runtime, key, 5, &current_ddd_response(runtime));
    poll_until_pair(runtime, first, second, |runtime, _, client| {
        runtime.dat.as_ref().unwrap().ready_for_world(key)
            && client
                .messages
                .iter()
                .any(|message| message.queue == 5 && message.bytes == DddControl::End.encode())
    })
    .await;
}

pub(in crate::game_runtime) struct Client {
    login: UdpSocket,
    receiver: UdpSocket,
    keys: Option<ClientKeys>,
    sender: Option<Isaac>,
    key: Option<SessionKey>,
    packet_sequence: u32,
    message_sequence: u32,
    transport_ms: u64,
    sent: RetransmitCache,
    retransmitted: u64,
    unavailable_retransmissions: u64,
    received: std::collections::BTreeSet<u32>,
    highest: u32,
    reassembly: bace_transport::OrderedMessages,
    first_server_message: bace_transport::Reassembly,
    first_server_complete: bool,
    remote_cookie: Option<u64>,
    waiting_for_roster: Option<u64>,
    pub messages: Vec<bace_transport::ReceivedMessage>,
}
impl Client {
    pub fn new(runtime: &GameRuntime, account: &str) -> Self {
        Self::on_loopback(runtime, account, std::net::Ipv4Addr::LOCALHOST)
    }
    pub(super) fn on_loopback(
        runtime: &GameRuntime,
        account: &str,
        address: std::net::Ipv4Addr,
    ) -> Self {
        Self::connect_to(runtime.network.client_address, account, address)
    }
    pub(super) fn connect_to(
        client_address: SocketAddr,
        account: &str,
        address: std::net::Ipv4Addr,
    ) -> Self {
        let login = UdpSocket::bind((address, 0)).unwrap();
        let receiver = UdpSocket::bind((address, 0)).unwrap();
        login.set_nonblocking(true).unwrap();
        receiver.set_nonblocking(true).unwrap();
        // Independently compiled official inbound-login oracle payload.
        let hex = "0400313830320000E703000002000000010000003930000007004163636F756E7400000000000000130000001273796E7468657469632D70617373776F72640000";
        let mut payload: Vec<_> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|v| u8::from_str_radix(std::str::from_utf8(v).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(
            account.len(),
            7,
            "fixture login preserves oracle field widths"
        );
        let original = b"Account";
        let offset = payload
            .windows(original.len())
            .position(|v| v == original)
            .unwrap();
        payload[offset..offset + original.len()].copy_from_slice(account.as_bytes());
        let packet = encode_server_packet(
            PacketHeader {
                flags: flags::LOGIN_REQUEST,
                ..Default::default()
            },
            &payload,
            &[],
            0,
        )
        .unwrap();
        login.send_to(&packet, client_address).unwrap();
        let transport = PeerConfig::default();
        Self {
            login,
            receiver,
            keys: None,
            sender: None,
            key: None,
            packet_sequence: 2,
            message_sequence: 1,
            transport_ms: 0,
            sent: RetransmitCache::new(
                transport.max_cached_packets,
                transport.max_cached_bytes,
                transport.cache_lifetime_ms,
            ),
            retransmitted: 0,
            unavailable_retransmissions: 0,
            received: Default::default(),
            highest: 1,
            reassembly: bace_transport::OrderedMessages::new(Default::default(), 1024),
            first_server_message: bace_transport::Reassembly::new(Default::default()),
            first_server_complete: false,
            remote_cookie: None,
            waiting_for_roster: None,
            messages: Vec::new(),
        }
    }
    pub fn bind(&mut self, key: SessionKey) {
        assert!(self.key.is_none_or(|existing| existing == key));
        self.key = Some(key);
    }
    pub fn send_message(&mut self, runtime: &GameRuntime, key: SessionKey, bytes: &[u8]) {
        self.send_message_on_queue(runtime, key, 9, bytes);
    }
    pub fn send_message_on_queue(
        &mut self,
        runtime: &GameRuntime,
        key: SessionKey,
        queue: u16,
        bytes: &[u8],
    ) {
        self.send_to(
            runtime.network.client_address,
            key.id,
            queue,
            bytes,
            runtime.limits.message_bytes,
        );
    }
    pub(super) fn send_to(
        &mut self,
        client_address: SocketAddr,
        session_id: u16,
        queue: u16,
        bytes: &[u8],
        max_bytes: usize,
    ) {
        let fragments =
            bace_transport::fragment_message(self.message_sequence, queue, bytes, max_bytes)
                .unwrap();
        self.message_sequence += 1;
        for fragment in fragments {
            self.send_sequenced(
                client_address,
                session_id,
                flags::BLOB_FRAGMENTS,
                &[],
                &[fragment],
            );
        }
    }
    pub(super) fn send_time_sync(&mut self, runtime: &GameRuntime, key: SessionKey) {
        self.send_time_sync_to(
            runtime.network.client_address,
            key.id,
            runtime.clock.monotonic.elapsed().as_secs_f64(),
        );
    }
    pub(super) fn send_time_sync_to(
        &mut self,
        client_address: SocketAddr,
        session_id: u16,
        seconds: f64,
    ) {
        let (bits, optional) = OptionalHeaders {
            time_sync: Some(seconds),
            ..Default::default()
        }
        .encode()
        .unwrap();
        self.send_sequenced(client_address, session_id, bits, &optional, &[]);
    }
    fn send_sequenced(
        &mut self,
        client_address: SocketAddr,
        session_id: u16,
        packet_flags: u32,
        optional: &[u8],
        fragments: &[Fragment],
    ) {
        assert_eq!(self.key.map(|key| key.id), Some(session_id));
        let packet = encode_server_packet(
            PacketHeader {
                sequence: self.packet_sequence,
                flags: flags::ENCRYPTED_CHECKSUM | packet_flags,
                id: session_id,
                iteration: 1,
                ..Default::default()
            },
            optional,
            fragments,
            self.sender
                .as_mut()
                .expect("connected client seed")
                .next_key(),
        )
        .unwrap();
        self.sent.insert(packet.clone(), self.transport_ms).unwrap();
        self.packet_sequence += 1;
        self.login.send_to(&packet, client_address).unwrap();
    }
    pub fn disconnect(&mut self, runtime: &GameRuntime, key: SessionKey) {
        self.disconnect_from(runtime.network.client_address, key.id);
    }
    pub(super) fn disconnect_from(&mut self, client_address: SocketAddr, session_id: u16) {
        let packet = encode_server_packet(
            PacketHeader {
                flags: flags::DISCONNECT,
                id: session_id,
                iteration: 1,
                ..Default::default()
            },
            &[],
            &[],
            0,
        )
        .unwrap();
        self.login.send_to(&packet, client_address).unwrap();
    }
    pub fn has_create(&self, object: u32, start: usize) -> bool {
        self.messages.iter().skip(start).any(|message| {
            message.queue == 10
                && message
                    .bytes
                    .starts_with(&opcode::GameMessageOpcode::ObjectCreate.0.to_le_bytes())
                && message.bytes.get(4..8) == Some(object.to_le_bytes().as_slice())
        })
    }
    pub fn has_delete(&self, object: u32, start: usize) -> bool {
        self.messages.iter().skip(start).any(|message| {
            message.queue == 10
                && message
                    .bytes
                    .starts_with(&opcode::GameMessageOpcode::ObjectDelete.0.to_le_bytes())
                && message.bytes.get(4..8) == Some(object.to_le_bytes().as_slice())
        })
    }
    fn entry_event_index(
        &self,
        actor: u32,
        start: usize,
        kind: opcode::GameEventType,
    ) -> Option<usize> {
        self.messages[start..].iter().position(|message| {
            message.queue == 9
                && message
                    .bytes
                    .starts_with(&opcode::GameMessageOpcode::GameEvent.0.to_le_bytes())
                && message.bytes.get(4..8) == Some(actor.to_le_bytes().as_slice())
                && message.bytes.get(12..16) == Some(kind.0.to_le_bytes().as_slice())
        })
    }

    fn player_create_index(&self, actor: u32, start: usize) -> Option<usize> {
        self.messages[start..].iter().position(|message| {
            message.queue == 10
                && message
                    .bytes
                    .starts_with(&opcode::GameMessageOpcode::PlayerCreate.0.to_le_bytes())
                && message.bytes.get(4..8) == Some(actor.to_le_bytes().as_slice())
        })
    }

    pub fn has_entry_packets(&self, actor: u32, start: usize) -> bool {
        self.has_create(actor, start)
            && self.player_create_index(actor, start).is_some()
            && [
                opcode::GameEventType::PlayerDescription,
                opcode::GameEventType::CharacterTitle,
                opcode::GameEventType::FriendsListUpdate,
            ]
            .into_iter()
            .all(|event| self.entry_event_index(actor, start, event).is_some())
    }

    pub fn assert_entry_order(&self, actor: u32, start: usize) {
        let messages = &self.messages[start..];
        let description = self
            .entry_event_index(actor, start, opcode::GameEventType::PlayerDescription)
            .expect("entry player description reached UDP peer");
        let titles = self
            .entry_event_index(actor, start, opcode::GameEventType::CharacterTitle)
            .expect("entry titles reached UDP peer");
        let friends = self
            .entry_event_index(actor, start, opcode::GameEventType::FriendsListUpdate)
            .expect("entry friends reached UDP peer");
        assert!(
            description < titles && titles < friends,
            "ordered queue-9 entry events"
        );
        let player_create = self
            .player_create_index(actor, start)
            .expect("entry PlayerCreate reached UDP peer");
        let self_create = messages
            .iter()
            .position(|message| {
                message.queue == 10
                    && message
                        .bytes
                        .starts_with(&opcode::GameMessageOpcode::ObjectCreate.0.to_le_bytes())
                    && message.bytes.get(4..8) == Some(actor.to_le_bytes().as_slice())
            })
            .expect("entry self ObjectCreate reached UDP peer");
        assert!(player_create < self_create, "ordered queue-10 self create");
    }
    pub fn drain(&mut self, runtime: &GameRuntime) {
        self.drain_packets(
            runtime.network.client_address,
            runtime.network.server_address,
            runtime.clock.monotonic.elapsed().as_millis() as u64,
            false,
        );
    }
    pub(super) fn session_id(&self) -> Option<u16> {
        self.key.map(|key| key.id)
    }
    pub(super) fn retransmission_counts(&self) -> (u64, u64) {
        (self.retransmitted, self.unavailable_retransmissions)
    }
    pub(super) fn drain_packets(
        &mut self,
        client_address: SocketAddr,
        server_address: SocketAddr,
        elapsed_ms: u64,
        use_wire_identity: bool,
    ) {
        self.transport_ms = elapsed_ms;
        self.sent.expire(elapsed_ms).unwrap();
        let mut buffer = [0; 1025];
        let mut packets = Vec::new();
        for socket in 0..2 {
            for _ in 0..256 {
                let received = if socket == 0 {
                    self.login.recv_from(&mut buffer)
                } else {
                    self.receiver.recv_from(&mut buffer)
                };
                let Ok((size, source)) = received else {
                    break;
                };
                if source != client_address && source != server_address {
                    continue;
                }
                let packet = Datagram::decode(&buffer[..size]).unwrap();
                if packet.header.flags == flags::CONNECT_REQUEST {
                    let challenge = ConnectRequest::decode(packet.body).unwrap();
                    if self.remote_cookie == Some(challenge.cookie) {
                        continue;
                    }
                    assert!(
                        self.remote_cookie.is_none(),
                        "fixture session changed challenge"
                    );
                    if use_wire_identity {
                        self.key = Some(SessionKey {
                            id: u16::try_from(challenge.client_id).expect("wire client ID"),
                            generation: 0,
                        });
                    }
                    self.remote_cookie = Some(challenge.cookie);
                    self.waiting_for_roster = Some(elapsed_ms);
                    self.keys = Some(ClientKeys::new(challenge.server_seed));
                    self.sender = Some(Isaac::new(challenge.client_seed));
                    self.send_connect_response(server_address, challenge.cookie);
                } else {
                    packets.push(buffer[..size].to_vec());
                }
            }
        }
        let mut changed = false;
        for packet_bytes in packets {
            let header = Datagram::decode(&packet_bytes).unwrap().header;
            let transport_control = header.flags == flags::ACK_SEQUENCE
                || header.flags & flags::REQUEST_RETRANSMIT != 0;
            if !transport_control
                && header.sequence > 1
                && (header.sequence <= self.highest || !self.received.insert(header.sequence))
            {
                continue;
            }
            assert!(self.received.len() <= 256, "bounded receive window");
            let packet = bace_transport::decode_transport_packet(
                &packet_bytes,
                self.keys.as_mut().expect("connected peer keys"),
            )
            .unwrap();
            if let Some(ack) = packet
                .optional
                .ack
                .filter(|ack| *ack < self.packet_sequence)
            {
                self.sent.acknowledge(ack);
            }
            if transport_control {
                if let Some(requested) = packet.optional.retransmit.as_deref() {
                    self.replay_requested(client_address, requested);
                }
                continue;
            }
            if !packet.fragments.is_empty() {
                self.waiting_for_roster = None;
            }
            while self.received.remove(&(self.highest + 1)) {
                self.highest += 1;
            }
            changed = true;
            for fragment in packet.fragments {
                if fragment.header.sequence == 0 {
                    if !self.first_server_complete {
                        let header = fragment.header;
                        if let Some(bytes) = self
                            .first_server_message
                            .insert(fragment, elapsed_ms)
                            .unwrap()
                        {
                            self.first_server_complete = true;
                            self.messages.insert(
                                0,
                                bace_transport::ReceivedMessage {
                                    sequence: 0,
                                    id: header.id,
                                    queue: header.queue,
                                    bytes,
                                },
                            );
                        }
                    }
                    continue;
                }
                for message in self.reassembly.insert(fragment, elapsed_ms).unwrap() {
                    assert!(self.messages.len() < 16384, "bounded test output capture");
                    self.messages.push(message);
                }
            }
        }
        // A lost UDP response leaves the same challenge outstanding. Pinned
        // ACE can also send it before its password worker reaches the response
        // state. Retry the exact response without resetting the peer state.
        if let (Some(cookie), Some(sent)) = (self.remote_cookie, self.waiting_for_roster)
            && elapsed_ms.saturating_sub(sent) >= 200
        {
            self.send_connect_response(server_address, cookie);
            self.waiting_for_roster = Some(elapsed_ms);
        }
        if changed && let Some(key) = self.key {
            let missing: Vec<_> = self
                .received
                .first()
                .map(|next| ((self.highest + 1)..*next).take(16).collect())
                .unwrap_or_default();
            let (bits, optional) = OptionalHeaders {
                ack: Some(self.highest),
                retransmit: (!missing.is_empty()).then_some(missing),
                ..Default::default()
            }
            .encode()
            .unwrap();
            let ack = encode_server_packet(
                PacketHeader {
                    flags: bits,
                    id: key.id,
                    iteration: 1,
                    ..Default::default()
                },
                &optional,
                &[],
                0,
            )
            .unwrap();
            self.login.send_to(&ack, client_address).unwrap();
        }
    }

    fn replay_requested(&mut self, client_address: SocketAddr, requested: &[u32]) {
        let Some(key) = self.key else {
            return;
        };
        let mut missing = Vec::new();
        for &sequence in requested {
            if let Some(packet) = self.sent.retransmit(sequence).unwrap() {
                self.login.send_to(&packet, client_address).unwrap();
                self.retransmitted += 1;
            } else {
                missing.push(sequence);
            }
        }
        if !missing.is_empty() {
            self.unavailable_retransmissions += missing.len() as u64;
            let (bits, optional) = OptionalHeaders {
                reject_retransmit: Some(missing),
                ..Default::default()
            }
            .encode()
            .unwrap();
            let packet = encode_server_packet(
                PacketHeader {
                    flags: bits,
                    id: key.id,
                    iteration: 1,
                    ..Default::default()
                },
                &optional,
                &[],
                0,
            )
            .unwrap();
            self.login.send_to(&packet, client_address).unwrap();
        }
    }

    fn send_connect_response(&self, server_address: SocketAddr, cookie: u64) {
        let packet = encode_server_packet(
            PacketHeader {
                flags: flags::CONNECT_RESPONSE,
                ..Default::default()
            },
            &cookie.to_le_bytes(),
            &[],
            0,
        )
        .unwrap();
        self.receiver.send_to(&packet, server_address).unwrap();
    }
}
