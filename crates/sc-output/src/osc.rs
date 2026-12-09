//! OSC 1.0 message encoding (via `rosc`).

use crate::message::OscArg;
use rosc::{OscMessage, OscPacket, OscType};

pub fn encode(address: &str, args: &[OscArg]) -> Result<Vec<u8>, String> {
    let msg = OscMessage {
        addr: address.to_string(),
        args: args
            .iter()
            .map(|a| match a {
                OscArg::Int(i) => OscType::Int(*i),
                OscArg::Float(f) => OscType::Float(*f),
                OscArg::Str(s) => OscType::String(s.clone()),
                OscArg::Bool(b) => OscType::Bool(*b),
            })
            .collect(),
    };
    rosc::encoder::encode(&OscPacket::Message(msg)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let b = encode(
            "/composition/tempocontroller/tempo",
            &[OscArg::Float(0.5), OscArg::Int(3)],
        )
        .unwrap();
        assert_eq!(b.len() % 4, 0);
        let (_, p) = rosc::decoder::decode_udp(&b).unwrap();
        let OscPacket::Message(m) = p else { panic!() };
        assert_eq!(m.addr, "/composition/tempocontroller/tempo");
        assert_eq!(m.args, vec![OscType::Float(0.5), OscType::Int(3)]);
    }
}
