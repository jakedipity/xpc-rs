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
//!
//! ## Backpressure
//!
//! A stream that falls behind holds back its connection. Once 128 items wait unread, the
//! connection stops delivering events until the stream is read down to 64. Messages a peer sends
//! meanwhile wait on the peer's side, and a peer that cancels before they go out discards them.
//!
//! Sends go through while the connection is held, but libxpc holds a failed reply's error with the
//! other events. So the connection isn't held while a [`Reply`] is pending, and a stream can grow
//! past 128 until the reply arrives.

#![forbid(unsafe_code)]

use std::{
    ffi::CStr,
    future::Future,
    hash::{Hash, Hasher},
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    task::{Context, Poll, ready},
};

use futures_channel::{
    mpsc::{UnboundedReceiver, unbounded},
    oneshot,
};
use futures_core::Stream;

use crate::{
    connection::{self, IncomingConnection},
    error::Error,
    low_level::{Connection, InactiveConnection},
    message::Dictionary,
    rc::Retained,
};

type Item = Result<Retained<Dictionary>, Error>;

const SUSPEND_AT: usize = 128;
const RESUME_AT: usize = 64;

/// An XPC connection as an async stream of messages.
///
/// It yields the messages the other side sends and ends once the connection is invalid. Replies go
/// to the [`Reply`] of their request. Dropping it cancels the connection.
///
/// Once 128 messages wait unread it holds back the connection, as the [module
/// docs](self#backpressure) describe.
#[derive(Debug)]
pub struct PeerConnection {
    connection: connection::PeerConnection,
    messages: UnboundedReceiver<Item>,
    flow: Arc<Flow>,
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
#[derive(Clone, Debug)]
pub struct Sender {
    sender: connection::Sender,
    flow: Arc<Flow>,
}

/// A future for the reply to a message.
///
/// It resolves to the reply, or to the error that kept it from arriving.
#[derive(Debug)]
#[must_use = "dropping a `Reply` discards the reply"]
pub struct Reply {
    reply: oneshot::Receiver<Item>,
}

/// A listener on a Mach service, as an async stream of peer connections.
///
/// Dropping it stops listening. Once 128 connections wait unread it holds back new clients, as the
/// [module docs](self#backpressure) describe.
#[derive(Debug)]
pub struct Listener {
    inner: connection::Listener,
    connections: UnboundedReceiver<Result<PeerConnection, Error>>,
    flow: Arc<Flow>,
}

/// Bounds the items a stream holds by suspending its connection.
#[derive(Debug, Default)]
struct Flow {
    queued: AtomicUsize,
    replies: AtomicUsize,
    /// Changes only under `closed`, and is read without it so the common path takes no lock.
    suspended: AtomicBool,
    /// Whether the stream is gone. libxpc traps on releasing a suspended connection, so a closed
    /// stream never suspends.
    closed: Mutex<bool>,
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
        let (handler, reply) = reply(&self.flow, &self.connection.conn);
        self.connection.send_message_with_reply(dict, handler);
        reply
    }

    /// Returns a [`Sender`] for this connection, which other tasks can send on while one task
    /// reads the messages.
    #[must_use]
    #[inline]
    pub fn sender(&self) -> Sender {
        Sender {
            sender: self.connection.sender(),
            flow: Arc::clone(&self.flow),
        }
    }

    fn start(inactive: InactiveConnection) -> Self {
        let flow = Arc::default();
        let (handler, messages) = forward(Arc::clone(&flow));
        Self {
            connection: connection::PeerConnection::start(inactive, handler),
            messages,
            flow,
        }
    }

    fn from_incoming(incoming: IncomingConnection) -> Self {
        let flow = Arc::default();
        let (handler, messages) = forward(Arc::clone(&flow));
        Self {
            connection: incoming.activate(handler),
            messages,
            flow,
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
        let (handler, reply) = reply(&self.flow, &self.sender.conn);
        self.sender.send_message_with_reply(dict, handler);
        reply
    }
}

impl PartialEq for Sender {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.sender == other.sender
    }
}

impl Eq for Sender {}

impl Hash for Sender {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.sender.hash(state);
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
        let flow = Arc::<Flow>::default();
        let handler_flow = Arc::clone(&flow);
        let (tx, connections) = unbounded();
        let conn = inactive.activate(move |conn, event| {
            connection::on_incoming(event, |incoming| {
                handler_flow.queued(conn);
                // Fails only once the listener is gone, and then the connection is dropped and
                // cancelled
                let _ = tx.unbounded_send(incoming.map(PeerConnection::from_incoming));
            });
        });
        Self {
            inner: connection::Listener { conn },
            connections,
            flow,
        }
    }
}

/// Returns a reply handler and its future, counting the reply as pending on `flow` until the
/// handler runs or libxpc drops it.
fn reply(
    flow: &Arc<Flow>,
    conn: &Connection,
) -> (
    impl FnOnce(Result<&Dictionary, Error>) + Send + 'static,
    Reply,
) {
    let pending = PendingReply::new(flow, conn);
    let (tx, reply) = oneshot::channel();
    let handler = move |message: Result<&Dictionary, Error>| {
        let _pending = pending;
        // Fails only once the `Reply` is gone, and then nobody wants the answer
        let _ = tx.send(message.map(Dictionary::to_owned));
    };
    (handler, Reply { reply })
}

/// A reply counted on its stream's [`Flow`] until this drops.
struct PendingReply(Arc<Flow>);

impl PendingReply {
    fn new(flow: &Arc<Flow>, conn: &Connection) -> Self {
        // Raising the count before reading the flag pairs with `Flow::queued`, which sets the flag
        // before reading the count. Either this sees the flag and resumes, or `queued` sees the
        // reply and doesn't suspend.
        flow.replies.fetch_add(1, SeqCst);
        if flow.suspended.load(SeqCst) {
            flow.resume(conn);
        }
        Self(Arc::clone(flow))
    }
}

impl Drop for PendingReply {
    #[inline]
    fn drop(&mut self) {
        self.0.replies.fetch_sub(1, SeqCst);
    }
}

fn forward(
    flow: Arc<Flow>,
) -> (
    impl Fn(&connection::PeerConnection, Result<&Dictionary, Error>) + Send + Sync + 'static,
    UnboundedReceiver<Item>,
) {
    let (tx, messages) = unbounded();
    let handler = move |connection: &connection::PeerConnection,
                        message: Result<&Dictionary, Error>| {
        flow.queued(&connection.conn);
        // Fails only once the receiver is gone, and then there is nobody to deliver to
        let _ = tx.unbounded_send(message.map(Dictionary::to_owned));
    };
    (handler, messages)
}

impl Flow {
    /// Counts an item the handler is about to queue, and suspends `conn` once the stream falls
    /// behind with no reply pending. Counting first keeps `taken` from seeing an item before its
    /// count.
    ///
    /// libxpc applies a suspend before the handler's next call, so a stream holds at most
    /// `SUSPEND_AT` items while no reply is pending. Once the stream is closed the count no longer
    /// matters.
    fn queued(&self, conn: &Connection) {
        if self.queued.fetch_add(1, SeqCst) + 1 < SUSPEND_AT {
            return;
        }
        let closed = self.lock();
        if *closed || self.suspended.load(SeqCst) {
            return;
        }

        // Setting the flag before reading the counts pairs with `taken` and `PendingReply::new`,
        // which change a count before reading the flag. Either they see the flag and resume under
        // the lock, or this sees the change and doesn't suspend.
        self.suspended.store(true, SeqCst);
        let behind = self.queued.load(SeqCst) > RESUME_AT && self.replies.load(SeqCst) == 0;
        if behind {
            conn.suspend();
        }
        self.suspended.store(behind, SeqCst);
    }

    /// Counts an item the stream took, and resumes `conn` once the stream catches up.
    #[inline]
    fn taken(&self, conn: &Connection) {
        if self.queued.fetch_sub(1, SeqCst) - 1 <= RESUME_AT && self.suspended.load(SeqCst) {
            self.resume(conn);
        }
    }

    #[cold]
    fn resume(&self, conn: &Connection) {
        let closed = self.lock();
        self.resume_locked(&closed, conn);
    }

    /// Marks the stream gone and resumes `conn`, so its last reference can be released.
    fn close(&self, conn: &Connection) {
        let mut closed = self.lock();
        *closed = true;
        self.resume_locked(&closed, conn);
    }

    /// Resumes `conn` if it is suspended. The guard shows the caller holds the lock.
    #[inline]
    fn resume_locked(&self, _closed: &MutexGuard<'_, bool>, conn: &Connection) {
        if self.suspended.swap(false, SeqCst) {
            conn.resume();
        }
    }

    #[inline]
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.closed.lock().unwrap_or_else(PoisonError::into_inner)
    }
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

impl Stream for PeerConnection {
    type Item = Item;

    #[inline]
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let item = ready!(Pin::new(&mut self.messages).poll_next(cx));
        if item.is_some() {
            self.flow.taken(&self.connection.conn);
        }
        Poll::Ready(item)
    }
}

impl Drop for PeerConnection {
    #[inline]
    fn drop(&mut self) {
        self.flow.close(&self.connection.conn);
    }
}

impl Stream for Listener {
    type Item = Result<PeerConnection, Error>;

    #[inline]
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let item = ready!(Pin::new(&mut self.connections).poll_next(cx));
        if item.is_some() {
            self.flow.taken(&self.inner.conn);
        }
        Poll::Ready(item)
    }
}

impl Drop for Listener {
    #[inline]
    fn drop(&mut self) {
        self.flow.close(&self.inner.conn);
    }
}

#[cfg(test)]
mod tests;
