//! kazupc-cli wire protocol: message framing and frame diffs.

use kazupc_cli::protocol::{
    self, FrameData, MSG_AUDIO, MSG_FRAME, MSG_PING, decode_frame, encode_frame, read_msg,
    write_msg,
};
use std::io::Cursor;

fn frame(width: u32, height: u32, fill: u8) -> FrameData {
    FrameData {
        display_id: 0,
        generation: 1,
        width,
        height,
        pixels: vec![fill; (width * height * 4) as usize],
    }
}

#[test]
fn message_framing_roundtrip() {
    let mut wire = Vec::new();
    write_msg(&mut wire, MSG_PING, b"hello").unwrap();
    write_msg(&mut wire, MSG_AUDIO, &[1, 2, 3, 4]).unwrap();
    let mut cursor = Cursor::new(wire);
    assert_eq!(
        read_msg(&mut cursor).unwrap(),
        Some((MSG_PING, b"hello".to_vec()))
    );
    assert_eq!(
        read_msg(&mut cursor).unwrap(),
        Some((MSG_AUDIO, vec![1, 2, 3, 4]))
    );
    assert_eq!(read_msg(&mut cursor).unwrap(), None);
}

#[test]
fn oversized_payload_is_rejected() {
    let mut wire = vec![MSG_FRAME];
    wire.extend_from_slice(&(protocol::MAX_PAYLOAD + 1).to_le_bytes());
    assert!(read_msg(&mut Cursor::new(wire)).is_err());
}

#[test]
fn full_frame_roundtrip() {
    let mut frame = frame(4, 3, 0);
    for (i, b) in frame.pixels.iter_mut().enumerate() {
        *b = i as u8;
    }
    let payload = encode_frame(None, &frame);
    let decoded = decode_frame(None, &payload).unwrap();
    assert_eq!(decoded.display_id, 0);
    assert_eq!(decoded.generation, 1);
    assert_eq!((decoded.width, decoded.height), (4, 3));
    assert_eq!(decoded.pixels, frame.pixels);
}

#[test]
fn row_diff_roundtrip_and_shrinks() {
    let prev = frame(64, 64, 0x10);
    let mut next = prev.clone();
    next.generation = 2;
    // Change one row only.
    let row = 64 * 4;
    next.pixels[10 * row..11 * row].fill(0x7f);
    let payload = encode_frame(Some(&prev), &next);
    assert!(
        payload.len() < next.pixels.len() / 4,
        "diff should be small"
    );
    let decoded = decode_frame(Some(&prev), &payload).unwrap();
    assert_eq!(decoded.generation, 2);
    assert_eq!(decoded.pixels, next.pixels);
}

#[test]
fn mode_change_falls_back_to_full_frame() {
    let prev = frame(64, 64, 0x10);
    let next = frame(32, 32, 0x20);
    let payload = encode_frame(Some(&prev), &next);
    let decoded = decode_frame(Some(&prev), &payload).unwrap();
    assert_eq!((decoded.width, decoded.height), (32, 32));
    assert_eq!(decoded.pixels, next.pixels);
}

#[test]
fn row_diff_without_base_is_an_error() {
    let prev = frame(64, 64, 0x10);
    let mut next = prev.clone();
    next.pixels[0] = 0x7f;
    let payload = encode_frame(Some(&prev), &next);
    assert!(decode_frame(None, &payload).is_err());
}
