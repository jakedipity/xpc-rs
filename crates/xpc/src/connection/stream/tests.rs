use futures::{StreamExt, executor::block_on};

use super::{Barrier, Listener, PeerConnection, Reply};
use crate::{
    error::ErrorKind,
    low_level::anonymous_listener,
    message::{Data, Dictionary, MessageRef},
};

const MISSING: &std::ffi::CStr = c"com.example.xpc-rs.missing";

#[test]
fn missing_mach_services_report_invalid() {
    let mut client = PeerConnection::connect(MISSING);
    client.send_message(Dictionary::builder().build());
    let error = block_on(client.next()).unwrap().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionInvalid);

    let mut service = Listener::listen(MISSING);
    let error = block_on(service.next()).unwrap().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionInvalid);
}

#[test]
fn a_reply_whose_handler_is_dropped_is_invalid() {
    let (tx, reply) = futures_channel::oneshot::channel();
    drop(tx);
    let error = block_on(Reply { reply }).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionInvalid);
}

#[test]
fn a_barrier_whose_handler_is_dropped_resolves() {
    let (tx, done) = futures_channel::oneshot::channel();
    drop(tx);
    block_on(Barrier { done });
}

#[test]
fn named_connections_report_their_service() {
    let mut client = PeerConnection::connect(MISSING);
    assert_eq!(client.name(), Some(MISSING));
    client.send_message(Dictionary::builder().build());
    block_on(client.next()).unwrap().unwrap_err();
    assert!(client.invalidation_reason().is_some());
    block_on(client.send_barrier());
}

#[test]
#[expect(
    clippy::used_underscore_binding,
    reason = "reads the private `_listener` field"
)]
fn barriers_resolve_after_earlier_messages() {
    let mut service = Listener::start(anonymous_listener());
    let client = PeerConnection::start(service._listener.connect());
    let sender = client.sender();
    client.send_message(Dictionary::builder().build());
    block_on(client.send_barrier());
    block_on(sender.send_barrier());

    let mut peer = block_on(service.next()).unwrap().unwrap();
    block_on(peer.next()).unwrap().unwrap();
    assert_eq!(client.name(), None);
    assert_eq!(peer.name(), None);
    assert_eq!(peer.invalidation_reason(), None);

    drop(client);
    let error = block_on(peer.next()).unwrap().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionInvalid);
    assert!(peer.invalidation_reason().is_some());
    block_on(sender.send_barrier());
}

#[test]
#[expect(
    clippy::used_underscore_binding,
    reason = "reads the private `_listener` field"
)]
fn stream_echo() {
    let mut service = Listener::start(anonymous_listener());
    let mut client = PeerConnection::start(service._listener.connect());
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
#[expect(
    clippy::used_underscore_binding,
    reason = "reads the private `_listener` field"
)]
fn stream_request_and_reply() {
    let mut service = Listener::start(anonymous_listener());
    let client = PeerConnection::start(service._listener.connect());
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
#[expect(
    clippy::used_underscore_binding,
    reason = "reads the private `_listener` field"
)]
fn a_stream_sender_sends_while_another_task_reads() {
    use std::collections::HashSet;

    let mut service = Listener::start(anonymous_listener());
    let client = PeerConnection::start(service._listener.connect());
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
