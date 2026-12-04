use std::{
    sync::atomic::Ordering::SeqCst,
    thread,
    time::{Duration, Instant},
};

use futures::{StreamExt, executor::block_on};

use super::{Flow, Listener, PeerConnection, RESUME_AT, Reply, SUSPEND_AT};
use crate::{
    error::ErrorKind,
    low_level::anonymous_listener,
    message::{Data, Dictionary, MessageRef},
};

const TIMEOUT: Duration = Duration::from_secs(5);

/// Waits until `flow` suspends its connection, then checks that it stays at its limit.
fn assert_suspended(flow: &Flow) {
    wait_until(|| flow.suspended.load(SeqCst));
    thread::sleep(Duration::from_millis(200));
    assert_eq!(flow.queued.load(SeqCst), SUSPEND_AT);
}

/// Waits until `cond` holds.
fn wait_until(cond: impl Fn() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(start.elapsed() < TIMEOUT, "timed out waiting");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Connects `count` clients to `service`, each sending one message so it reaches the listener.
fn connect_clients(service: &Listener, count: usize) -> Vec<PeerConnection> {
    (0..count)
        .map(|_| {
            let client = PeerConnection::start(service.inner.connect());
            flood(&client, 1);
            client
        })
        .collect()
}

/// Floods the peer of `client` with `count` numbered messages.
fn flood(client: &PeerConnection, count: i64) {
    for n in 0..count {
        client.send_message(Dictionary::builder().insert_int64(c"n", n).build());
    }
}

const MISSING: &std::ffi::CStr = c"com.example.xpc-rs.missing";

#[test]
fn missing_mach_services_report_invalid() {
    let mut client = PeerConnection::connect(MISSING);
    client.send_message(Dictionary::builder().build());
    let error = block_on(client.next()).unwrap().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionInvalid);
    assert!(block_on(client.next()).is_none());

    let mut service = Listener::listen(MISSING);
    let error = block_on(service.next()).unwrap().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionInvalid);
    assert!(block_on(service.next()).is_none());
}

#[test]
fn a_reply_whose_handler_is_dropped_is_invalid() {
    let (tx, reply) = futures_channel::oneshot::channel();
    drop(tx);
    let error = block_on(Reply { reply }).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionInvalid);
}

#[test]
fn stream_echo() {
    let mut service = Listener::start(anonymous_listener());
    let mut client = PeerConnection::start(service.inner.connect());
    client.send_message(
        Dictionary::builder()
            .insert(c"hello", Data::new(b"hi"))
            .build(),
    );

    let mut peer = block_on(service.next()).unwrap().unwrap();
    let received = block_on(peer.next()).unwrap().unwrap();
    peer.send_message(&received);

    let echoed = block_on(client.next()).unwrap().unwrap();
    let Some(MessageRef::Data(data)) = echoed.get(c"hello") else {
        panic!("expected data under \"hello\"");
    };
    assert_eq!(data.as_slice(), b"hi");
}

#[test]
fn stream_request_and_reply() {
    let mut service = Listener::start(anonymous_listener());
    let client = PeerConnection::start(service.inner.connect());
    let reply = client.send_message_with_reply(
        Dictionary::builder()
            .insert(c"hello", Data::new(b"hi"))
            .build(),
    );

    let mut peer = block_on(service.next()).unwrap().unwrap();
    let request = block_on(peer.next()).unwrap().unwrap();
    request
        .create_reply()
        .unwrap()
        .insert(c"answer", Data::new(b"yes"))
        .send();

    let reply = block_on(reply).unwrap();
    let Some(MessageRef::Data(data)) = reply.get(c"answer") else {
        panic!("expected data under \"answer\"");
    };
    assert_eq!(data.as_slice(), b"yes");
}

#[test]
fn a_stream_sender_sends_while_another_task_reads() {
    use std::collections::HashSet;

    let mut service = Listener::start(anonymous_listener());
    let client = PeerConnection::start(service.inner.connect());
    let sender = client.sender();
    assert_eq!(sender, client.sender());
    assert_eq!(HashSet::from([sender.clone(), client.sender()]).len(), 1);
    assert!(format!("{sender:?}").starts_with("Sender"));
    drop(client.sender());

    sender
        .send_message(
            Dictionary::builder()
                .insert(c"hello", Data::new(b"hi"))
                .build(),
        )
        .unwrap();
    let reply = sender.send_message_with_reply(Dictionary::builder().build());

    let mut peer = block_on(service.next()).unwrap().unwrap();
    let message = block_on(peer.next()).unwrap().unwrap();
    assert!(matches!(message.get(c"hello"), Some(MessageRef::Data(_))));
    let request = block_on(peer.next()).unwrap().unwrap();
    request
        .create_reply()
        .unwrap()
        .insert(c"answer", Data::new(b"yes"))
        .send();
    assert!(block_on(reply).unwrap().contains_key(c"answer"));

    drop(client);
    let error = sender
        .send_message(Dictionary::builder().build())
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionInvalid);
}

#[test]
fn a_stream_that_falls_behind_suspends_until_it_catches_up() {
    const COUNT: i64 = 1000;
    let mut service = Listener::start(anonymous_listener());
    let client = PeerConnection::start(service.inner.connect());
    flood(&client, COUNT);

    let mut peer = block_on(service.next()).unwrap().unwrap();
    assert_suspended(&peer.flow);

    for _ in RESUME_AT..SUSPEND_AT {
        block_on(peer.next()).unwrap().unwrap();
    }

    let rest: Vec<_> = block_on(
        peer.by_ref()
            .take(usize::try_from(COUNT).unwrap() - (SUSPEND_AT - RESUME_AT))
            .map(|message| message.unwrap().get_int64(c"n"))
            .collect(),
    );
    let first = i64::try_from(SUSPEND_AT - RESUME_AT).unwrap();
    assert!(rest.iter().copied().eq(first..COUNT));
}

#[test]
fn a_suspended_stream_drops_cleanly() {
    let mut service = Listener::start(anonymous_listener());
    let client = PeerConnection::start(service.inner.connect());
    flood(&client, 1000);
    let peer = block_on(service.next()).unwrap().unwrap();
    assert_suspended(&peer.flow);

    // libxpc traps if the last reference to a suspended connection is released
    drop(peer);
    flood(&client, 10);
    drop(client);

    let clients = connect_clients(&service, 200);
    assert_suspended(&service.flow);
    drop(service);
    drop(clients);
}

#[test]
fn a_listener_that_falls_behind_holds_back_new_clients() {
    const COUNT: usize = 200;
    let mut service = Listener::start(anonymous_listener());
    let clients = connect_clients(&service, COUNT);
    assert_suspended(&service.flow);

    let peers: Vec<_> = block_on(service.by_ref().take(COUNT).collect());
    assert!(peers.iter().all(Result::is_ok));
    assert!(!service.flow.suspended.load(SeqCst));
    drop(clients);
}

#[test]
fn a_pending_reply_keeps_a_stream_that_falls_behind_live() {
    let mut service = Listener::start(anonymous_listener());
    let client = PeerConnection::start(service.inner.connect());
    flood(&client, 1000);
    let peer = block_on(service.next()).unwrap().unwrap();
    assert_suspended(&peer.flow);

    // libxpc holds a failed reply's error while the connection is suspended, so the reply resumes it
    let reply = peer
        .sender()
        .send_message_with_reply(Dictionary::builder().build());
    assert!(!peer.flow.suspended.load(SeqCst));
    wait_until(|| peer.flow.queued.load(SeqCst) > SUSPEND_AT);

    drop(client);
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || tx.send(block_on(reply).map(drop).map_err(|e| e.kind())));
    assert_eq!(
        rx.recv_timeout(TIMEOUT).unwrap(),
        Err(ErrorKind::ConnectionInterrupted)
    );
    assert_eq!(peer.flow.replies.load(SeqCst), 0);
}
