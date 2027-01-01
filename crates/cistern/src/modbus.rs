//! Modbus stations, the other end of the field bus.
//!
//! Written from the MODBUS Application Protocol Specification V1.1b3
//! (functions 03, 04, 06 and 16: sections 6.3, 6.4, 6.6 and 6.12; exception
//! codes: section 7) and MODBUS over Serial Line V1.02. It shares no code with
//! `fw/modbus.bas`; the CRC here uses a table, the one there shifts bits.

/// CRC of a frame, serial line specification 6.2.2, polynomial A001.
pub fn crc16(bytes: &[u8]) -> u16 {
    const TABLE: [u16; 256] = {
        let mut t = [0u16; 256];
        let mut i = 0;
        while i < 256 {
            let mut v = i as u16;
            let mut k = 0;
            while k < 8 {
                v = if v & 1 != 0 { v >> 1 ^ 0xA001 } else { v >> 1 };
                k += 1;
            }
            t[i] = v;
            i += 1;
        }
        t
    };
    bytes.iter().fold(0xFFFF, |crc, &b| crc >> 8 ^ TABLE[(crc as u8 ^ b) as usize])
}

/// Put the CRC behind a frame, low byte first.
pub fn sealed(mut frame: Vec<u8>) -> Vec<u8> {
    let crc = crc16(&frame);
    frame.extend(crc.to_le_bytes());
    frame
}

/// A device on the bus with up to 32 registers of each kind.
#[derive(Clone, Debug)]
pub struct Station {
    pub address: u8,
    /// Read with function 04.
    pub input: Vec<u16>,
    /// Read with function 03, written with 06 and 16.
    pub holding: Vec<u16>,
    /// Requests that were for this station.
    pub asked: u64,
}

impl Station {
    pub fn new(address: u8, input: usize, holding: usize) -> Station {
        assert!((1..=247).contains(&address), "station addresses are 1 to 247");
        Station { address, input: vec![0; input], holding: vec![0; holding], asked: 0 }
    }

    /// The reply to a frame, if it is one that this station has to answer.
    pub fn reply(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        if frame.len() < 4 || crc16(frame) != 0 {
            return None; // damaged: nobody answers
        }
        let broadcast = frame[0] == 0;
        if frame[0] != self.address && !broadcast {
            return None;
        }
        self.asked += 1;
        let r = self.serve(&frame[1..frame.len() - 2]);
        if broadcast {
            return None;
        }
        let pdu = r.unwrap_or_else(|code| vec![frame[1] | 0x80, code]);
        Some(sealed([&[self.address], &pdu[..]].concat()))
    }

    /// Function and data in, function and data out, or an exception code.
    fn serve(&mut self, pdu: &[u8]) -> Result<Vec<u8>, u8> {
        let word = |i: usize| pdu.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize).ok_or(3u8);
        match pdu[0] {
            f @ (3 | 4) => {
                let (first, count) = (word(1)?, word(3)?);
                if !(1..=125).contains(&count) || pdu.len() != 5 {
                    return Err(3);
                }
                let r = if f == 3 { &self.holding } else { &self.input };
                let r = r.get(first..first + count).ok_or(2)?;
                Ok([f, 2 * count as u8].into_iter().chain(r.iter().flat_map(|v| v.to_be_bytes())).collect())
            }
            6 => {
                let (at, v) = (word(1)?, word(3)?);
                *self.holding.get_mut(at).ok_or(2)? = v as u16;
                Ok(pdu.to_vec())
            }
            16 => {
                let (first, count) = (word(1)?, word(3)?);
                if !(1..=123).contains(&count) || pdu.len() != 6 + 2 * count || pdu[5] as usize != 2 * count {
                    return Err(3);
                }
                let r = self.holding.get_mut(first..first + count).ok_or(2)?;
                for (r, v) in r.iter_mut().zip(pdu[6..].chunks_exact(2)) {
                    *r = u16::from_be_bytes([v[0], v[1]]);
                }
                Ok(pdu[..5].to_vec())
            }
            _ => Err(1),
        }
    }
}
