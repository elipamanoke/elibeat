//! Art-Net 4 ArtDmx packet (OpDmx 0x5000), UDP port 6454.
//!
//! Layout: "Art-Net\0" · OpCode (u16 LE) · ProtVer 14 (u16 BE) · Sequence ·
//! Physical · SubUni · Net · Length (u16 BE, even, 2–512) · data.
//! The 15-bit Port-Address is Net(7 bit) : Sub-Net(4) : Universe(4).

pub const PORT: u16 = 6454;
pub const OP_DMX: u16 = 0x5000;

/// Encode an ArtDmx packet into `out`. `port_address` is the 15-bit universe.
pub fn encode_dmx(out: &mut Vec<u8>, port_address: u16, sequence: u8, data: &[u8]) {
    let mut len = data.len().clamp(2, 512);
    if len % 2 == 1 {
        len += 1;
    }
    out.clear();
    out.extend_from_slice(b"Art-Net\0");
    out.extend_from_slice(&OP_DMX.to_le_bytes());
    out.extend_from_slice(&14u16.to_be_bytes());
    out.push(sequence);
    out.push(0); // physical
    out.push((port_address & 0xff) as u8); // SubUni
    out.push(((port_address >> 8) & 0x7f) as u8); // Net
    out.extend_from_slice(&(len as u16).to_be_bytes());
    out.extend_from_slice(&data[..data.len().min(len)]);
    out.resize(18 + len, 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn artdmx_layout() {
        let mut b = Vec::new();
        let data: Vec<u8> = (0..512).map(|i| i as u8).collect();
        encode_dmx(&mut b, 0x0123, 7, &data);
        assert_eq!(&b[..8], b"Art-Net\0");
        assert_eq!(&b[8..10], &[0x00, 0x50]);
        assert_eq!(&b[10..12], &[0x00, 14]);
        assert_eq!(b[12], 7);
        assert_eq!(b[14], 0x23);
        assert_eq!(b[15], 0x01);
        assert_eq!(&b[16..18], &[0x02, 0x00]);
        assert_eq!(b.len(), 530);
        assert_eq!(b[18 + 100], 100);
        encode_dmx(&mut b, 0, 0, &[1, 2, 3]);
        assert_eq!(&b[16..18], &[0, 4], "odd lengths are padded to even");
    }
}
