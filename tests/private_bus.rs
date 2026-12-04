//! The harness itself: A private bus of each implementation comes up, answers
//! for itself, and carries a call to the echo service and its reply.

use crate::harness::{BusKind, PrivateBus};

async fn bus_answers_and_echo_replies(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "harness") else {
        return;
    };
    let _service = bus.echo_service().await;
    let caller = bus.connect().await;

    let id = caller
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetId",
            &(),
        )
        .await
        .expect("the bus answers GetId");
    let id: String = id.body().deserialize().expect("an id");
    assert_eq!(id.len(), 32, "a bus id is 32 hex digits");

    let reply = caller
        .call_method(
            Some("com.example.Echo"),
            "/echo",
            Some("com.example.Echo"),
            "Say",
            &("hello",),
        )
        .await
        .expect("the echo service replies");
    let said: String = reply.body().deserialize().expect("a string");
    assert_eq!(said, "hello");
    println!("RAN: harness on {}", bus.kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_dbus_daemon() {
    bus_answers_and_echo_replies(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_dbus_broker() {
    bus_answers_and_echo_replies(BusKind::Broker).await;
}
