//! OPO frame format:
//!
//! ```text
//! AA | LEN (LEB128) | 00 00 | code (u16 LE) | seq (u8) | payload length (u16 LE) | payload
//! ```
//!
//! `LEN` counts every byte after itself: 7 + payload length.

use crate::protocol::RESPONSE_BIT;

pub const PREAMBLE: u8 = 0xAA;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub code: u16,
    pub seq: u8,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(code: u16, seq: u8, payload: impl Into<Vec<u8>>) -> Self {
        Self { code, seq, payload: payload.into() }
    }

    pub fn is_response(&self) -> bool {
        self.code & RESPONSE_BIT != 0
    }

    pub fn encode(&self) -> Vec<u8> {
        let len = u16::try_from(self.payload.len()).expect("payload too long");
        let mut out = Vec::with_capacity(11 + self.payload.len());
        out.push(PREAMBLE);
        leb128_encode(7 + usize::from(len), &mut out);
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&self.code.to_le_bytes());
        out.push(self.seq);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&self.payload);
        out
    }
}

fn leb128_encode(mut value: usize, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Returns `(value, bytes used)`, or `None` if `buf` ends before the number does.
fn leb128_decode(buf: &[u8]) -> Option<(usize, usize)> {
    let mut value = 0usize;
    for (i, &byte) in buf.iter().enumerate().take(4) {
        value |= usize::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((value, i + 1));
        }
    }
    None
}

/// Reassembles frames from a byte stream (RFCOMM reads may split or merge frames).
#[derive(Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// Next complete frame, if any. Bytes that cannot start a frame are dropped.
    pub fn next_frame(&mut self) -> Option<Frame> {
        loop {
            let start = self.buf.iter().position(|&b| b == PREAMBLE);
            match start {
                None => {
                    self.buf.clear();
                    return None;
                }
                Some(0) => {}
                Some(n) => {
                    log::warn!("dropping {n} stray byte(s)");
                    self.buf.drain(..n);
                }
            }
            let (len, used) = leb128_decode(&self.buf[1..])?;
            let header = 1 + used;
            if self.buf.len() < header + len {
                return None;
            }
            let body: Vec<u8> = self.buf.drain(..header + len).skip(header).collect();
            if body.len() < 7 {
                log::warn!("dropping short frame");
                continue;
            }
            let code = u16::from_le_bytes([body[2], body[3]]);
            let seq = body[4];
            let declared = usize::from(u16::from_le_bytes([body[5], body[6]]));
            let payload = body[7..].to_vec();
            if declared != payload.len() {
                log::warn!("frame 0x{code:04X}: payload length {declared} != {}", payload.len());
            }
            return Some(Frame { code, seq, payload });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    // Frames captured from the official app talking to OnePlus Buds 4.
    #[test]
    fn encodes_captured_frames() {
        let cases = [
            (0x0100, 0x2c, "", "aa 07 00 00 00 01 2c 00 00"),
            (0x0403, 0x52, "06 01", "aa 09 00 00 03 04 52 02 00 06 01"),
            (0x0403, 0x50, "06 00", "aa 09 00 00 03 04 50 02 00 06 00"),
            (0x0404, 0x68, "01 01 00 08", "aa 0b 00 00 04 04 68 04 00 01 01 00 08"),
            (0x041B, 0xEB, "fb 05 ff", "aa 0a 00 00 1b 04 eb 03 00 fb 05 ff"),
            (0x8500, 0x08, "00 04 17 15 6b", "aa 0c 00 00 00 85 08 05 00 00 04 17 15 6b"),
        ];
        for (code, seq, payload, expected) in cases {
            assert_eq!(Frame::new(code, seq, hex(payload)).encode(), hex(expected));
        }
    }

    #[test]
    fn long_frame_uses_two_length_bytes() {
        let frame = Frame::new(0x0415, 5, vec![0u8; 175]);
        let encoded = frame.encode();
        assert_eq!(&encoded[..9], &hex("aa b6 01 00 00 15 04 05 af")[..]);
        let mut dec = Decoder::default();
        dec.push(&encoded);
        assert_eq!(dec.next_frame(), Some(frame));
    }

    #[test]
    fn decodes_split_and_merged_chunks() {
        let a = hex("aa 08 00 00 03 84 52 01 00 00");
        let b = hex("aa 09 00 00 04 02 ff 02 00 05 01");
        let mut stream = vec![0x12];
        stream.extend(&a);
        stream.extend(&b);
        let mut dec = Decoder::default();
        dec.push(&stream[..7]);
        assert_eq!(dec.next_frame(), None);
        dec.push(&stream[7..]);
        assert_eq!(dec.next_frame(), Some(Frame::new(0x8403, 0x52, vec![0])));
        assert_eq!(dec.next_frame(), Some(Frame::new(0x0204, 0xff, vec![5, 1])));
        assert_eq!(dec.next_frame(), None);
    }
}
