//! Wire protocol between `kazupc-cli` and a remote client.
//!
//! Every message in both directions is framed as
//! `[type: u8][payload_len: u32 LE][payload]`. All integers in
//! payloads are little-endian. See the crate README for the full
//! message catalogue.

use std::io::{self, Read, Write};

pub const PROTOCOL_VERSION: u16 = 1;
/// Sanity cap on one message payload (a 3840x2160 BGRA frame is
/// about 33 MiB).
pub const MAX_PAYLOAD: u32 = 64 * 1024 * 1024;

// Server -> client.
pub const MSG_HELLO: u8 = 0x01;
pub const MSG_FRAME: u8 = 0x02;
pub const MSG_AUDIO: u8 = 0x03;
pub const MSG_STATUS: u8 = 0x04;
pub const MSG_ERROR: u8 = 0x05;
pub const MSG_PONG: u8 = 0x06;

// Client -> server.
pub const MSG_KEY: u8 = 0x81;
pub const MSG_MOUSE_POS: u8 = 0x82;
pub const MSG_MOUSE_BUTTON: u8 = 0x83;
pub const MSG_MOUSE_WHEEL: u8 = 0x84;
pub const MSG_MOUSE_MOTION: u8 = 0x85;
pub const MSG_MOUSE_CAPTURE: u8 = 0x86;
pub const MSG_RESET: u8 = 0x87;
pub const MSG_SPEED: u8 = 0x88;
pub const MSG_RUN: u8 = 0x89;
pub const MSG_PING: u8 = 0x8a;
pub const MSG_REQUEST_FRAME: u8 = 0x8b;

/// Pixel format 0: BGRA8888 byte order (guest XRGB8888 in
/// little-endian memory; the fourth byte is ignored).
pub const PIXEL_FORMAT_BGRA8888: u8 = 0;
pub const FRAME_ENCODING_FULL: u8 = 0;
pub const FRAME_ENCODING_ROWS: u8 = 1;

pub fn write_msg(w: &mut impl Write, msg_type: u8, payload: &[u8]) -> io::Result<()> {
    let mut header = [0u8; 5];
    header[0] = msg_type;
    header[1..].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    w.write_all(&header)?;
    w.write_all(payload)
}

/// Read one framed message. Returns `Ok(None)` on a clean EOF at a
/// message boundary.
pub fn read_msg(r: &mut impl Read) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut header = [0u8; 5];
    match r.read_exact(&mut header) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(header[1..].try_into().unwrap());
    if len > MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("payload too large: {len} bytes"),
        ));
    }
    let mut payload = vec![0u8; len as usize];
    r.read_exact(&mut payload)?;
    Ok(Some((header[0], payload)))
}

/// One captured display frame, as streamed to the client.
#[derive(Clone)]
pub struct FrameData {
    pub display_id: u32,
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    /// BGRA8888 pixels, `width * height * 4` bytes.
    pub pixels: Vec<u8>,
}

/// Encode a FRAME payload, diffing against the previously sent
/// frame for the same display when that is smaller. `prev` must
/// be the last frame the client actually received (or `None` for
/// the first frame / after a mode change).
pub fn encode_frame(prev: Option<&FrameData>, frame: &FrameData) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&frame.display_id.to_le_bytes());
    out.extend_from_slice(&frame.generation.to_le_bytes());
    out.extend_from_slice(&frame.width.to_le_bytes());
    out.extend_from_slice(&frame.height.to_le_bytes());
    out.push(PIXEL_FORMAT_BGRA8888);

    let row_bytes = frame.width as usize * 4;
    let diffable = prev.is_some_and(|p| {
        p.display_id == frame.display_id
            && p.width == frame.width
            && p.height == frame.height
            && p.pixels.len() == frame.pixels.len()
            && frame.pixels.len() == row_bytes * frame.height as usize
    });
    if diffable {
        let prev = prev.unwrap();
        let mut rows = Vec::new();
        let mut count = 0u32;
        for y in 0..frame.height as usize {
            let range = y * row_bytes..(y + 1) * row_bytes;
            if prev.pixels[range.clone()] != frame.pixels[range.clone()] {
                count += 1;
                rows.extend_from_slice(&(y as u32).to_le_bytes());
                rows.extend_from_slice(&frame.pixels[range]);
            }
        }
        // Row diff wins only when clearly smaller than a full frame.
        if rows.len() + 4 < frame.pixels.len() {
            out.push(FRAME_ENCODING_ROWS);
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&rows);
            return out;
        }
    }
    out.push(FRAME_ENCODING_FULL);
    out.extend_from_slice(&frame.pixels);
    out
}

/// Decode a FRAME payload and apply it to `prev`, returning the
/// reconstructed frame. This is the reference decoder; clients in
/// other languages follow the same layout.
pub fn decode_frame(prev: Option<&FrameData>, payload: &[u8]) -> io::Result<FrameData> {
    fn take<'a>(payload: &'a [u8], at: &mut usize, n: usize) -> io::Result<&'a [u8]> {
        let slice = payload
            .get(*at..*at + n)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "truncated frame"))?;
        *at += n;
        Ok(slice)
    }
    let mut at = 0;
    let display_id = u32::from_le_bytes(take(payload, &mut at, 4)?.try_into().unwrap());
    let generation = u64::from_le_bytes(take(payload, &mut at, 8)?.try_into().unwrap());
    let width = u32::from_le_bytes(take(payload, &mut at, 4)?.try_into().unwrap());
    let height = u32::from_le_bytes(take(payload, &mut at, 4)?.try_into().unwrap());
    let format = take(payload, &mut at, 1)?[0];
    if format != PIXEL_FORMAT_BGRA8888 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown pixel format {format}"),
        ));
    }
    let encoding = take(payload, &mut at, 1)?[0];
    let row_bytes = width as usize * 4;
    let pixels = match encoding {
        FRAME_ENCODING_FULL => take(payload, &mut at, row_bytes * height as usize)?.to_vec(),
        FRAME_ENCODING_ROWS => {
            let mut pixels = prev
                .filter(|p| p.width == width && p.height == height)
                .map(|p| p.pixels.clone())
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "row diff without base frame")
                })?;
            let count = u32::from_le_bytes(take(payload, &mut at, 4)?.try_into().unwrap());
            for _ in 0..count {
                let y = u32::from_le_bytes(take(payload, &mut at, 4)?.try_into().unwrap());
                let row = take(payload, &mut at, row_bytes)?;
                let start = y as usize * row_bytes;
                pixels
                    .get_mut(start..start + row_bytes)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "row diff out of range")
                    })?
                    .copy_from_slice(row);
            }
            pixels
        }
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown frame encoding {other}"),
            ));
        }
    };
    Ok(FrameData {
        display_id,
        generation,
        width,
        height,
        pixels,
    })
}

/// Little-endian payload reader for fixed-layout command payloads.
pub struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let slice = self.data.get(self.at..self.at + n)?;
        self.at += n;
        Some(slice)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}
