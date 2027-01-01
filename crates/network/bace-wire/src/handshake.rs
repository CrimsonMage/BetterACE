use crate::{PacketHeader, Reader, WireError, Writer, encode_server_packet, flags};

/// GDLE `SendConnectLoginFailure` sends this clear, unsequenced reply on the
/// login socket. A server tracker uses the rejection to confirm reachability.
pub fn encode_connectless_login_failure(server_id: u16) -> Result<Vec<u8>, WireError> {
    const STR_LOGIN_FAILED: u32 = 0x04df_9c54;
    const ST_SERVER_ERRORS: u32 = 8;
    let mut body = [0; 8];
    body[..4].copy_from_slice(&STR_LOGIN_FAILED.to_le_bytes());
    body[4..].copy_from_slice(&ST_SERVER_ERRORS.to_le_bytes());
    encode_server_packet(
        PacketHeader {
            flags: flags::NET_ERROR,
            id: server_id,
            iteration: 1,
            ..PacketHeader::default()
        },
        &body,
        &[],
        0,
    )
}
/// PacketOutboundConnectRequest payload; transport header is separate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConnectRequest {
    pub server_time: f64,
    pub cookie: u64,
    pub client_id: u32,
    pub server_seed: u32,
    pub client_seed: u32,
}
impl ConnectRequest {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.f64(self.server_time);
        w.u64(self.cookie);
        w.u32(self.client_id);
        w.u32(self.server_seed);
        w.u32(self.client_seed);
        w.u32(0);
        w.into_bytes()
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        if bytes.len() != 32 {
            return Err(WireError::InvalidLength);
        }
        let mut r = Reader::new(bytes);
        let value = Self {
            server_time: r.f64()?,
            cookie: r.u64()?,
            client_id: r.u32()?,
            server_seed: r.u32()?,
            client_seed: r.u32()?,
        };
        r.u32()?;
        Ok(value)
    }
}
pub fn decode_connect_response(bytes: &[u8]) -> Result<u64, WireError> {
    if bytes.len() != 8 {
        return Err(WireError::InvalidLength);
    }
    Reader::new(bytes).u64()
}
