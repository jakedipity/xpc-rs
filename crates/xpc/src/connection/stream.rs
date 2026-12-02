//! Connections as async streams.
//!
//! ```no_run
//! # async fn run() -> Result<(), xpc::error::Error> {
//! use xpc::{connection::stream::PeerConnection, message::Dictionary};
//!
//! let connection = PeerConnection::connect(c"com.example.echo");
//! let request = Dictionary::builder().insert_string(c"hello", c"hi").build();
//! let reply = connection.send_message_with_reply(request).await?;
//! println!("{reply:?}");
//! # Ok(()) }
//! ```
//!
//! ```no_run
//! # async fn run() {
//! use futures::StreamExt;
//! use xpc::connection::stream::Listener;
//!
//! let mut listener = Listener::listen(c"com.example.echo");
//! while let Some(Ok(mut connection)) = listener.next().await {
//!     while let Some(Ok(request)) = connection.next().await {
//!         match request.create_reply() {
//!             Some(reply) => reply.insert(c"echo", &request).send(),
//!             None => connection.send_message(&request),
//!         }
//!     }
//! }
//! # }
//! ```

#![forbid(unsafe_code)]

use std::{
    ffi::{CStr, CString},
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

use futures_channel::{
    mpsc::{UnboundedReceiver, unbounded},
    oneshot,
};
use futures_core::Stream;

use crate::{
    connection::{self, IncomingConnection},
    error::Error,
    low_level::InactiveConnection,
    message::Dictionary,
    rc::Retained,
};

type Item = Result<Retained<Dictionary>, Error>;

/// An XPC connection as an async stream of messages.
///
/// It yields the messages the other side sends and ends once the connection is invalid. Replies go
/// to the [`Reply`] of their request. Dropping it cancels the connection.
#[derive(Debug)]
pub struct PeerConnection {
    connection: connection::PeerConnection,
    messages: UnboundedReceiver<Item>,
}

/// A handle that sends on a connection without owning it.
///
/// A task that reads a [`PeerConnection`] can hand senders to other tasks, which send while it
/// reads. As with [`connection::Sender`], sends fail once the `PeerConnection` is dropped or the
/// connection becomes invalid, and two senders are equal when they send on the same connection.
///
/// ```no_run
/// # async fn run() {
/// use futures::StreamExt;
/// use xpc::{connection::stream::PeerConnection, message::Dictionary};
///
/// let mut connection = PeerConnection::connect(c"com.example.counter");
/// let sender = connection.sender();
/// let reader = async move {
///     while let Some(message) = connection.next().await {
///         println!("{message:?}");
///     }
/// };
/// let request = Dictionary::builder().insert_string(c"op", c"watch").build();
/// let _ = sender.send_message_with_reply(request).await;
/// reader.await;
/// # }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sender {
    sender: connection::Sender,
}

/// A future for the reply to a message.
///
/// It resolves to the reply, or to the error that kept it from arriving.
#[derive(Debug)]
#[must_use = "dropping a `Reply` discards the reply"]
pub struct Reply {
    reply: oneshot::Receiver<Item>,
}

/// A future that resolves once no message sent before its barrier is still waiting to go out.
///
/// Await it before exiting, or before work that must follow the messages, since sending returns
/// before a message leaves the process.
///
/// ```no_run
/// # async fn run() {
/// use xpc::{connection::stream::PeerConnection, message::Dictionary};
///
/// let connection = PeerConnection::connect(c"com.example.log");
/// connection.send_message(Dictionary::builder().insert_string(c"event", c"exiting").build());
/// connection.send_barrier().await;
/// // The message has left the process, so exiting now doesn't lose it
/// # }
/// ```
///
/// The messages went out, or the connection was cancelled or became invalid and libxpc discarded
/// them, so resolving doesn't mean they were sent. It also resolves if libxpc drops the barrier
/// without running it.
#[derive(Debug)]
#[must_use = "dropping a `Barrier` discards the barrier's completion"]
pub struct Barrier {
    done: oneshot::Receiver<()>,
}

/// A listener on a Mach service, as an async stream of peer connections.
///
/// Dropping it stops listening.
#[derive(Debug)]
pub struct Listener {
    _listener: connection::Listener,
    connections: UnboundedReceiver<Result<PeerConnection, Error>>,
}

impl PeerConnection {
    /// Connects to the Mach service `name`.
    ///
    /// This corresponds to
    /// [`xpc_connection_create_mach_service`](libxpc_sys::xpc_connection_create_mach_service).
    #[doc(alias = "xpc_connection_create_mach_service")]
    #[inline]
    pub fn connect<T>(name: T) -> Self
    where
        T: AsRef<CStr>,
    {
        Self::start(InactiveConnection::mach_service(name))
    }

    /// Sends `dict` without waiting for it to be delivered.
    ///
    /// This corresponds to
    /// [`xpc_connection_send_message`](libxpc_sys::xpc_connection_send_message).
    ///
    /// # Aborts
    ///
    /// Aborts the process if `dict` is a request received on another connection that still awaits
    /// its reply.
    #[doc(alias = "xpc_connection_send_message")]
    #[inline]
    pub fn send_message<T>(&self, dict: T)
    where
        T: AsRef<Dictionary>,
    {
        self.connection.send_message(dict);
    }

    /// Sends `dict` and returns a future for its reply. The message goes out before this returns.
    ///
    /// This corresponds to
    /// [`xpc_connection_send_message_with_reply`](libxpc_sys::xpc_connection_send_message_with_reply).
    ///
    /// # Aborts
    ///
    /// Aborts the process if `dict` is a request received on another connection that still awaits
    /// its reply.
    #[doc(alias = "xpc_connection_send_message_with_reply")]
    pub fn send_message_with_reply<T>(&self, dict: T) -> Reply
    where
        T: AsRef<Dictionary>,
    {
        let (handler, reply) = reply();
        self.connection.send_message_with_reply(dict, handler);
        reply
    }

    /// Issues a barrier and returns a future that resolves once every message sent before it has
    /// gone out, as described on [`Barrier`]. The barrier is issued before this returns.
    ///
    /// This corresponds to
    /// [`xpc_connection_send_barrier`](libxpc_sys::xpc_connection_send_barrier).
    #[doc(alias = "xpc_connection_send_barrier")]
    pub fn send_barrier(&self) -> Barrier {
        let (handler, done) = barrier();
        self.connection.send_barrier(handler);
        done
    }

    /// Returns the name of the Mach service the connection was created for, or `None` for a
    /// connection that a [`Listener`] yielded. It identifies the connection in logs.
    ///
    /// This corresponds to [`xpc_connection_get_name`](libxpc_sys::xpc_connection_get_name).
    #[doc(alias = "xpc_connection_get_name")]
    #[must_use]
    #[inline]
    pub fn name(&self) -> Option<&CStr> {
        self.connection.name()
    }

    /// Returns a description of why the connection was invalidated, or `None` while it is valid,
    /// as [`connection::PeerConnection::invalidation_reason`] does. Read it once the stream yields
    /// [`ErrorKind::ConnectionInvalid`](crate::error::ErrorKind::ConnectionInvalid), to log why
    /// the connection closed.
    ///
    /// This corresponds to
    /// [`xpc_connection_copy_invalidation_reason`](libxpc_sys::xpc_connection_copy_invalidation_reason).
    #[doc(alias = "xpc_connection_copy_invalidation_reason")]
    #[must_use]
    #[inline]
    pub fn invalidation_reason(&self) -> Option<CString> {
        self.connection.invalidation_reason()
    }

    /// Returns a [`Sender`] for this connection, which other tasks can send on while one task
    /// reads the messages.
    #[must_use]
    #[inline]
    pub fn sender(&self) -> Sender {
        Sender {
            sender: self.connection.sender(),
        }
    }

    fn start(inactive: InactiveConnection) -> Self {
        let (handler, messages) = forward();
        Self {
            connection: connection::PeerConnection::start(inactive, handler),
            messages,
        }
    }

    fn from_incoming(incoming: IncomingConnection) -> Self {
        let (handler, messages) = forward();
        Self {
            connection: incoming.activate(handler),
            messages,
        }
    }
}

impl Sender {
    /// Sends `dict`, as [`PeerConnection::send_message`] does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ConnectionInvalid`](crate::error::ErrorKind::ConnectionInvalid) without
    /// sending once the connection is closed.
    #[doc(alias = "xpc_connection_send_message")]
    #[inline]
    pub fn send_message<T>(&self, dict: T) -> Result<(), Error>
    where
        T: AsRef<Dictionary>,
    {
        self.sender.send_message(dict)
    }

    /// Sends `dict` and returns a future for its reply, as
    /// [`PeerConnection::send_message_with_reply`] does.
    #[doc(alias = "xpc_connection_send_message_with_reply")]
    pub fn send_message_with_reply<T>(&self, dict: T) -> Reply
    where
        T: AsRef<Dictionary>,
    {
        let (handler, reply) = reply();
        self.sender.send_message_with_reply(dict, handler);
        reply
    }

    /// Issues a barrier and returns a future for it, as [`PeerConnection::send_barrier`] does.
    #[doc(alias = "xpc_connection_send_barrier")]
    pub fn send_barrier(&self) -> Barrier {
        let (handler, done) = barrier();
        self.sender.send_barrier(handler);
        done
    }
}

impl Listener {
    /// Listens on the Mach service `name`. The process's launchd plist must list `name` under
    /// `MachServices`.
    ///
    /// This corresponds to
    /// [`xpc_connection_create_mach_service`](libxpc_sys::xpc_connection_create_mach_service) with
    /// [`XPC_CONNECTION_MACH_SERVICE_LISTENER`](libxpc_sys::XPC_CONNECTION_MACH_SERVICE_LISTENER).
    #[doc(alias = "xpc_connection_create_mach_service")]
    #[inline]
    pub fn listen<T>(name: T) -> Self
    where
        T: AsRef<CStr>,
    {
        Self::start(InactiveConnection::mach_service_listener(name))
    }

    fn start(inactive: InactiveConnection) -> Self {
        let (tx, connections) = unbounded();
        let listener = connection::Listener::start(inactive, move |incoming| {
            // Fails only once the listener is gone, and then the connection is dropped and cancelled
            let _ = tx.unbounded_send(incoming.map(PeerConnection::from_incoming));
        });
        Self {
            _listener: listener,
            connections,
        }
    }
}

fn reply() -> (
    impl FnOnce(Result<&Dictionary, Error>) + Send + 'static,
    Reply,
) {
    let (tx, reply) = oneshot::channel();
    let handler = move |message: Result<&Dictionary, Error>| {
        // Fails only once the `Reply` is gone, and then nobody wants the answer
        let _ = tx.send(message.map(Dictionary::to_owned));
    };
    (handler, Reply { reply })
}

fn barrier() -> (impl FnOnce() + Send + 'static, Barrier) {
    let (tx, done) = oneshot::channel();
    // Fails only once the `Barrier` is gone, and then nobody is waiting
    let handler = move || _ = tx.send(());
    (handler, Barrier { done })
}

fn forward() -> (
    impl Fn(&connection::PeerConnection, Result<&Dictionary, Error>) + Send + Sync + 'static,
    UnboundedReceiver<Item>,
) {
    let (tx, messages) = unbounded();
    let handler = move |_: &connection::PeerConnection, message: Result<&Dictionary, Error>| {
        // Fails only once the receiver is gone, and then there is nobody to deliver to
        let _ = tx.unbounded_send(message.map(Dictionary::to_owned));
    };
    (handler, messages)
}

impl Future for Reply {
    type Output = Item;

    #[inline]
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.reply)
            .poll(cx)
            .map(|reply| reply.unwrap_or_else(|_| Err(Error::connection_invalid())))
    }
}

impl Future for Barrier {
    type Output = ();

    #[inline]
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // A cancelled channel means libxpc dropped the barrier, and nothing is left to wait for
        Pin::new(&mut self.done).poll(cx).map(|_| ())
    }
}

impl Stream for PeerConnection {
    type Item = Item;

    #[inline]
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.messages).poll_next(cx)
    }
}

impl Stream for Listener {
    type Item = Result<PeerConnection, Error>;

    #[inline]
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.connections).poll_next(cx)
    }
}

#[cfg(test)]
mod tests;
