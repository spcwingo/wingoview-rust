use wv_apng::{decode_frame, frame_count, frame_delay};
use wv_core::Error;
use std::time::Duration;

const COMPOSITION: &[u8] = include_bytes!("fixtures/composition.apng");
const BAD_SEQUENCE: &[u8] = include_bytes!("fixtures/bad-sequence.apng");
const BAD_REGION: &[u8] = include_bytes!("fixtures/bad-region.apng");
const BAD_ORDER: &[u8] = include_bytes!("fixtures/bad-order.apng");
const UNSUPPORTED_BLEND: &[u8] = include_bytes!("fixtures/unsupported-blend.apng");
const DEFAULT_EXCLUDED: &[u8] = include_bytes!("fixtures/default-excluded.apng");
const PLAIN_PNG: &[u8] = include_bytes!("fixtures/plain.png");

fn pixel(image: &wv_core::Image, x: usize, y: usize) -> &[u8] {
    let index = (y * image.width() as usize + x) * 4;
    &image.as_rgba()[index..index + 4]
}

#[test]
fn decodes_offsets_over_source_and_all_dispose_operations() {
    assert_eq!(frame_count(COMPOSITION).unwrap(), 4);
    let base = [10, 20, 30, 255];
    let first = decode_frame(COMPOSITION, 0).unwrap();
    assert_eq!(first.dimensions(), (3, 2));
    assert!(first.as_rgba().chunks_exact(4).all(|p| p == base));

    let over = decode_frame(COMPOSITION, 1).unwrap();
    assert_eq!(pixel(&over, 0, 0), base);
    assert_eq!(pixel(&over, 1, 0), [5, 138, 15, 255]);
    assert_eq!(pixel(&over, 2, 0), [5, 138, 15, 255]);
    assert_eq!(pixel(&over, 2, 1), base);

    let previous = decode_frame(COMPOSITION, 2).unwrap();
    assert_eq!(pixel(&previous, 0, 0), base);
    assert_eq!(pixel(&previous, 1, 0), [0, 0, 0, 0]);
    assert_eq!(pixel(&previous, 2, 0), [0, 0, 0, 0]);
    assert_eq!(pixel(&previous, 0, 1), [0, 0, 255, 255]);
    assert_eq!(pixel(&previous, 1, 1), base);

    let restored = decode_frame(COMPOSITION, 3).unwrap();
    assert_eq!(pixel(&restored, 0, 1), base);
    assert_eq!(pixel(&restored, 1, 1), base);
    assert_eq!(pixel(&restored, 2, 1), [255, 255, 255, 255]);
}

#[test]
fn reports_exact_fractional_delays_and_default_denominator() {
    let expected = [10, 20, 30, 20].map(Duration::from_millis);
    for (page, expected) in expected.into_iter().enumerate() {
        assert_eq!(frame_delay(COMPOSITION, page).unwrap(), Some(expected));
    }
    assert!(frame_delay(COMPOSITION, 4).is_err());
}

#[test]
fn supports_animation_without_default_image_participation() {
    assert_eq!(frame_count(DEFAULT_EXCLUDED).unwrap(), 2);
    let first = decode_frame(DEFAULT_EXCLUDED, 0).unwrap();
    assert_eq!(pixel(&first, 0, 0), [200, 0, 0, 255]);
    assert_eq!(pixel(&first, 1, 0), [0, 0, 0, 0]);
    let second = decode_frame(DEFAULT_EXCLUDED, 1).unwrap();
    assert_eq!(pixel(&second, 0, 0), [200, 0, 0, 255]);
    assert_eq!(pixel(&second, 1, 0), [0, 200, 0, 255]);
    assert_eq!(
        frame_delay(DEFAULT_EXCLUDED, 0).unwrap(),
        Some(Duration::from_millis(50))
    );
    assert_eq!(
        frame_delay(DEFAULT_EXCLUDED, 1).unwrap(),
        Some(Duration::ZERO)
    );
}

#[test]
fn rejects_sequence_region_and_ordering_errors() {
    let sequence = frame_count(BAD_SEQUENCE).unwrap_err().to_string();
    assert!(sequence.contains("sequence number 2"), "{sequence}");
    let region = frame_count(BAD_REGION).unwrap_err().to_string();
    assert!(region.contains("exceeds 3x2 canvas"), "{region}");
    let ordering = frame_count(BAD_ORDER).unwrap_err().to_string();
    assert!(ordering.contains("has no IDAT or fdAT data"), "{ordering}");
}

#[test]
fn rejects_unknown_composition_operations_explicitly() {
    assert!(matches!(
        frame_count(UNSUPPORTED_BLEND),
        Err(Error::Unsupported(message)) if message == "APNG blend_op 2"
    ));
}

#[test]
fn rejects_crc_damage_instead_of_ignoring_animation_metadata() {
    let mut damaged = COMPOSITION.to_vec();
    let actl = damaged
        .windows(4)
        .position(|bytes| bytes == b"acTL")
        .unwrap();
    damaged[actl + 4] ^= 1;
    assert!(
        frame_count(&damaged)
            .unwrap_err()
            .to_string()
            .contains("acTL chunk CRC mismatch")
    );
}

#[test]
fn plain_png_has_one_page_and_no_animation_delay() {
    assert_eq!(frame_count(PLAIN_PNG).unwrap(), 1);
    assert_eq!(frame_delay(PLAIN_PNG, 0).unwrap(), None);
    assert_eq!(
        pixel(&decode_frame(PLAIN_PNG, 0).unwrap(), 0, 0),
        [1, 2, 3, 255]
    );
    assert!(decode_frame(PLAIN_PNG, 1).is_err());
    assert!(frame_delay(PLAIN_PNG, 1).is_err());
}
