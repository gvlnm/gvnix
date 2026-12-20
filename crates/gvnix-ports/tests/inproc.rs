use gvnix_core::{Frame, Message, PortRef, Schema, Sequencer, Status};
use gvnix_ports::{ChannelSpec, InPort, InProc, OutPort, PortAddr, SendError, Transport};
use std::thread;

fn bytes_msg(seq: &mut Sequencer, n: u64) -> Message {
    let b = bytes::Bytes::copy_from_slice(&n.to_le_bytes());
    seq.wrap(Frame::Bytes(b)).remove(0)
}

/// C1.3: 10⁷ frames, no loss, in order, bounded memory (the channel never holds more than
/// its capacity, so the producer is throttled by the consumer).
#[test]
fn stress_ten_million_frames() {
    const N: u64 = 10_000_000;
    let (mut tx, mut rx) = InProc::pair(16);
    let producer = thread::spawn(move || {
        let mut seq = Sequencer::new(PortRef::new("out", 0));
        for i in 0..N {
            tx.send(bytes_msg(&mut seq, i)).expect("send");
        }
        tx.close(Status::OK);
    });
    let mut next = 0u64;
    while let Some(m) = rx.recv().expect("recv") {
        assert_eq!(m.env.seq, next);
        let Frame::Bytes(b) = &m.body else {
            panic!("unexpected frame")
        };
        assert_eq!(u64::from_le_bytes(b[..8].try_into().unwrap()), next);
        next += 1;
    }
    producer.join().unwrap();
    assert_eq!(next, N);
}

#[test]
fn closed_reader_gives_closed() {
    let (mut tx, rx) = InProc::pair(2);
    drop(rx);
    let mut seq = Sequencer::new(PortRef::new("out", 0));
    assert!(matches!(
        tx.send(bytes_msg(&mut seq, 1)),
        Err(SendError::Closed)
    ));
}

#[test]
fn reader_closing_unblocks_a_full_writer() {
    let (mut tx, mut rx) = InProc::pair(1);
    let writer = thread::spawn(move || {
        let mut seq = Sequencer::new(PortRef::new("out", 0));
        let mut sent = 0;
        loop {
            match tx.send(bytes_msg(&mut seq, sent)) {
                Ok(()) => sent += 1,
                Err(SendError::Closed) => return sent,
                Err(e) => panic!("{e}"),
            }
        }
    });
    assert!(rx.recv().unwrap().is_some());
    drop(rx);
    let sent = writer.join().unwrap();
    assert!(sent >= 1);
}

#[test]
fn close_ends_the_stream_and_send_after_close_fails() {
    let (mut tx, mut rx) = InProc::pair(4);
    tx.close(Status::OK);
    assert!(rx.recv().unwrap().is_none());
    let mut seq = Sequencer::new(PortRef::new("out", 0));
    assert!(matches!(
        tx.send(bytes_msg(&mut seq, 0)),
        Err(SendError::Closed)
    ));
}

#[test]
fn reader_remembers_announced_schema() {
    let (mut tx, mut rx) = InProc.open(&ChannelSpec::local()).unwrap();
    assert!(rx.schema().is_none());
    let mut seq = Sequencer::new(PortRef::new("out", 0));
    let batch = gvnix_core::Batch::new(Schema::text(), vec![]);
    for m in seq.wrap(Frame::Batch(batch)) {
        tx.send(m).unwrap();
    }
    rx.recv().unwrap();
    assert_eq!(rx.schema().unwrap().id.applet, "gvnix.text");
}

#[test]
fn inproc_refuses_remote_addresses() {
    let spec = ChannelSpec {
        addr: PortAddr::Remote("tcp://x".into()),
        capacity: 1,
    };
    assert!(InProc.open(&spec).is_err());
}

/// api-0.41: `would_block` says whether `recv` would wait.
#[test]
fn would_block_tracks_the_queue() {
    let (mut tx, mut rx) = InProc::pair(4);
    assert!(rx.would_block(), "empty, sender alive");
    let mut seq = Sequencer::new(PortRef::new("out", 0));
    tx.send(bytes_msg(&mut seq, 1)).unwrap();
    assert!(!rx.would_block(), "a message is queued");
    rx.recv().unwrap().unwrap();
    assert!(rx.would_block());
}
