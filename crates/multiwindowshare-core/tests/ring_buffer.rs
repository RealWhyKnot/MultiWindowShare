use multiwindowshare_core::ring_buffer::{RingBuffer, RingBufferError};

#[test]
fn round_trips_what_fits() {
    let mut ring = RingBuffer::new(8).unwrap();
    ring.write(&[1.0, 2.0, 3.0]);
    assert_eq!(ring.len(), 3);
    let mut destination = [0.0; 3];
    assert_eq!(ring.read(&mut destination), 3);
    assert_eq!(destination, [1.0, 2.0, 3.0]);
    assert_eq!(ring.len(), 0);
}

#[test]
fn drops_the_oldest_on_overflow() {
    let mut ring = RingBuffer::new(4).unwrap();
    ring.write(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    assert_eq!(ring.len(), 4);
    let mut destination = [0.0; 4];
    ring.read(&mut destination);
    assert_eq!(destination, [3.0, 4.0, 5.0, 6.0]);
}

#[test]
fn read_returns_only_what_it_has() {
    let mut ring = RingBuffer::new(8).unwrap();
    ring.write(&[7.0, 8.0]);
    let mut destination = [0.0; 5];
    assert_eq!(ring.read(&mut destination), 2);
    assert_eq!(destination[0], 7.0);
    assert_eq!(destination[1], 8.0);
}

#[test]
fn rejects_a_non_positive_capacity() {
    assert!(matches!(
        RingBuffer::new(0),
        Err(RingBufferError::InvalidCapacity)
    ));
}

#[test]
fn discard_drops_the_oldest_and_clamps_to_what_it_has() {
    let mut ring = RingBuffer::new(8).unwrap();
    ring.write(&[1.0, 2.0, 3.0, 4.0]);
    ring.discard(3);
    assert_eq!(ring.len(), 1);
    let mut destination = [0.0];
    ring.read(&mut destination);
    assert_eq!(destination, [4.0]);
    ring.discard(5);
    assert_eq!(ring.len(), 0);
}
