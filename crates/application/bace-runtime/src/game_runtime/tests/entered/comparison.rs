//! Stock UDP peer against an independently running loopback server.
use super::*;
use bace_wire::{
    CharacterList, DddControl, DddDatabase, Reader, Writer, opcode::GameMessageOpcode as Op,
};
use std::{
    net::{Ipv4Addr, SocketAddr},
    time::Instant,
};
mod lifecycle;
pub(super) mod mixed;

#[tokio::test]
#[ignore = "requires an isolated comparison server and approved DATs"]
async fn provision_comparison_roster_over_udp() {
    let target = ComparisonTarget::from_env();
    let count = comparison_count();
    let mut all = comparison_rosters(target, count, Some(approved_clothing_color())).await;
    for peer in &mut all {
        eprintln!(
            "comparison character {} {} {:#010x}",
            peer.account,
            peer.name,
            peer.actor.unwrap()
        );
        peer.wire
            .disconnect_from(target.client, peer.wire.session_id().unwrap());
    }
}

fn comparison_count() -> usize {
    let count =
        std::env::var("BACE_COMPARE_PLAYERS").map_or(100, |value| value.parse::<usize>().unwrap());
    assert!((1..=1_000).contains(&count));
    count
}

async fn comparison_rosters(
    target: ComparisonTarget,
    count: usize,
    color: Option<u32>,
) -> Vec<RosterPeer> {
    let mut all = Vec::with_capacity(count);
    for first in (0..count).step_by(20) {
        let end = (first + 20).min(count);
        for index in first..end {
            all.push(RosterPeer::connect(target, index));
        }
        let deadline = Instant::now() + Duration::from_secs(90);
        while all[first..end]
            .iter()
            .any(|peer| peer.actor.is_none() || !peer.dat_ready)
        {
            for peer in &mut all {
                peer.poll(target, color);
            }
            assert!(
                Instant::now() < deadline,
                "comparison roster timed out at {:?}",
                all[first..end]
                    .iter()
                    .find(|peer| peer.actor.is_none())
                    .map(|peer| &peer.account)
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        eprintln!(
            "comparison roster {end}/{count} at {} ms",
            target.began.elapsed().as_millis()
        );
    }
    all
}

#[derive(Clone, Copy)]
struct ComparisonTarget {
    client: SocketAddr,
    server: SocketAddr,
    began: Instant,
}

impl ComparisonTarget {
    fn from_env() -> Self {
        let client: SocketAddr = std::env::var("BACE_COMPARE_ADDRESS")
            .expect("isolated comparison address")
            .parse()
            .unwrap();
        assert!(
            client.ip().is_loopback(),
            "comparison must stay on loopback"
        );
        let server = SocketAddr::new(client.ip(), client.port().checked_add(1).unwrap());
        Self {
            client,
            server,
            began: Instant::now(),
        }
    }
}

struct RosterPeer {
    wire: client::Client,
    account: String,
    name: String,
    actor: Option<u32>,
    roster: bool,
    dat_ready: bool,
    requested: bool,
}

impl RosterPeer {
    fn connect(target: ComparisonTarget, index: usize) -> Self {
        let account = format!("ld{index:05}");
        let suffix: String = [index / 676, index / 26 % 26, index % 26]
            .into_iter()
            .map(|digit| char::from(b'A' + digit as u8))
            .collect();
        let address = Ipv4Addr::new(127, 40, (index / 250) as u8, (index % 250 + 1) as u8);
        let wire = client::Client::connect_to(target.client, &account, address);
        Self {
            wire,
            account,
            name: format!("Load{suffix}"),
            actor: None,
            roster: false,
            dat_ready: false,
            requested: false,
        }
    }

    fn poll(&mut self, target: ComparisonTarget, color: Option<u32>) {
        self.wire.drain_packets(
            target.client,
            target.server,
            target.began.elapsed().as_millis() as u64,
            true,
        );
        for message in std::mem::take(&mut self.wire.messages) {
            let mut reader = Reader::new(&message.bytes);
            let Ok(opcode) = reader.u32().map(Op) else {
                continue;
            };
            if std::env::var_os("BACE_COMPARE_TRACE").is_some() {
                eprintln!(
                    "comparison peer {} queue {} opcode {:#06x} bytes {}",
                    self.account,
                    message.queue,
                    opcode.0,
                    message.bytes.len()
                );
            }
            match opcode {
                Op::DDD_Interrogation => {
                    self.send(target, 5, &approved_dat_response());
                }
                Op::CharacterList => {
                    let list = CharacterList::decode(&message.bytes, 100, 4096).unwrap();
                    assert!(list.account.eq_ignore_ascii_case(&self.account));
                    self.roster = true;
                    self.actor = list.characters.into_iter().find_map(|entry| {
                        entry.name.ends_with(&self.name).then_some(entry.object_id)
                    });
                }
                Op::CharacterCreateResponse => {
                    assert_eq!(reader.u32(), Ok(1), "comparison creation for {}", self.name);
                    self.actor = Some(reader.u32().unwrap());
                }
                _ if message.bytes == DddControl::End.encode() => self.dat_ready = true,
                _ => {}
            }
        }
        if self.roster
            && self.dat_ready
            && self.actor.is_none()
            && !self.requested
            && let Some(color) = color
        {
            self.send(
                target,
                9,
                &creation_message(&self.account, color, &self.name),
            );
            self.requested = true;
        }
    }

    fn send(&mut self, target: ComparisonTarget, queue: u16, bytes: &[u8]) {
        let session = self.wire.session_id().unwrap();
        self.wire
            .send_to(target.client, session, queue, bytes, 1 << 20);
    }
}

fn approved_dat_response() -> Vec<u8> {
    let mut writer = Writer::new();
    writer.u32(Op::DDD_InterrogationResponse.0);
    writer.u32(1);
    writer.u32(3);
    for (database, iteration) in [
        (DddDatabase::Portal, 2072_i32),
        (DddDatabase::Language, 994),
        (DddDatabase::Cell, 982),
    ] {
        let (kind, id) = database.wire_identity();
        writer.u32(kind);
        writer.u32(id);
        writer.u32(iteration as u32);
        writer.u32((-iteration) as u32);
        writer.u32(1);
    }
    writer.into_bytes()
}

fn approved_clothing_color() -> u32 {
    let dat = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").expect("approved DATs"));
    let mut portal = bace_dat::DatArchive::open_verified(
        dat.join("client_portal.dat"),
        "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4",
    )
    .unwrap();
    let creation =
        bace_dat::CharGen::decode(&portal.read(bace_dat::CharGen::RECORD_ID).unwrap()).unwrap();
    creation.heritage_groups[&1].genders[&1].clothing_colors[0]
}
