//! ANSI E1.31 (sACN) data packet, UDP port 5568, multicast 239.255.{hi}.{lo}.

use std::net::Ipv4Addr;

pub const PORT: u16 = 5568;

pub fn multicast_addr(universe: u16) -> Ipv4Addr {
    Ipv4Addr::new(239, 255, (universe >> 8) as u8, (universe & 0xff) as u8)
}

fn flags_len(len: usize) -> [u8; 2] {
    (0x7000u16 | (len as u16 & 0x0fff)).to_be_bytes()
}

/// Encode an E1.31 data packet with 512 slots (start code 0).
pub fn encode(
    out: &mut Vec<u8>,
    cid: &[u8; 16],
    source_name: &str,
    priority: u8,
    universe: u16,
    sequence: u8,
    data: &[u8],
) {
    let slots = 512usize;
    let total = 126 + slots;
    out.clear();
    // Root layer
    out.extend_from_slice(&0x0010u16.to_be_bytes()); // preamble size
    out.extend_from_slice(&0x0000u16.to_be_bytes()); // postamble size
    out.extend_from_slice(b"ASC-E1.17\0\0\0");
    out.extend_from_slice(&flags_len(total - 16));
    out.extend_from_slice(&0x0000_0004u32.to_be_bytes()); // VECTOR_ROOT_E131_DATA
    out.extend_from_slice(cid);
    // Framing layer
    out.extend_from_slice(&flags_len(total - 38));
    out.extend_from_slice(&0x0000_0002u32.to_be_bytes()); // VECTOR_E131_DATA_PACKET
    let mut name = [0u8; 64];
    for (i, b) in source_name.bytes().take(63).enumerate() {
        name[i] = b;
    }
    out.extend_from_slice(&name);
    out.push(priority.min(200));
    out.extend_from_slice(&0u16.to_be_bytes()); // sync address
    out.push(sequence);
    out.push(0); // options
    out.extend_from_slice(&universe.to_be_bytes());
    // DMP layer
    out.extend_from_slice(&flags_len(total - 115));
    out.push(0x02); // VECTOR_DMP_SET_PROPERTY
    out.push(0xa1); // address & data type
    out.extend_from_slice(&0u16.to_be_bytes()); // first property address
    out.extend_from_slice(&1u16.to_be_bytes()); // address increment
    out.extend_from_slice(&((slots + 1) as u16).to_be_bytes());
    out.push(0x00); // DMX start code
    out.extend_from_slice(&data[..data.len().min(slots)]);
    out.resize(total, 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn e131_layout() {
        let mut b = Vec::new();
        encode(&mut b, &[9; 16], "SYNC CORE", 100, 3, 42, &[255, 128]);
        assert_eq!(b.len(), 638);
        assert_eq!(&b[0..2], &[0x00, 0x10]);
        assert_eq!(&b[4..16], b"ASC-E1.17\0\0\0");
        assert_eq!(&b[16..18], &[0x72, 0x6e]); // 0x7000 | 622
        assert_eq!(&b[18..22], &[0, 0, 0, 4]);
        assert_eq!(&b[38..40], &[0x72, 0x58]); // 0x7000 | 600
        assert_eq!(&b[40..44], &[0, 0, 0, 2]);
        assert_eq!(&b[44..53], b"SYNC CORE");
        assert_eq!(b[108], 100);
        assert_eq!(b[111], 42);
        assert_eq!(&b[113..115], &[0, 3]);
        assert_eq!(&b[115..117], &[0x72, 0x0b]); // 0x7000 | 523
        assert_eq!(b[117], 0x02);
        assert_eq!(b[118], 0xa1);
        assert_eq!(&b[123..125], &[0x02, 0x01]); // 513
        assert_eq!(b[125], 0);
        assert_eq!(&b[126..128], &[255, 128]);
        assert_eq!(multicast_addr(0x0103), Ipv4Addr::new(239, 255, 1, 3));
    }
}
