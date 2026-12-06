//! The process-level runtime of an XPC service.
//!
//! A launchd job may exit, or be stopped, when it has no work outstanding. libxpc counts that work
//! as transactions, and [`Transaction`] holds one open while the service works.

use libxpc_sys::{xpc_transaction_begin, xpc_transaction_end};

/// Keeps the service from counting as idle while the guard lives.
///
/// libxpc counts a process's outstanding transactions, and a process with none is idle. launchd
/// treats an idle job differently from an active one:
///
/// - With `EnableTransactions` in its plist, launchd stops an idle job with `SIGKILL` at once, and
///   an active one with `SIGTERM` first, giving it time to finish.
/// - With `EnablePressuredExit`, which implies `EnableTransactions`, the system may also stop an
///   idle job when memory runs low.
///
/// libxpc already opens a transaction for each message it delivers. It holds it until the last
/// reference to the message drops, or for a request until the reply is sent or dropped. So a
/// handler that answers each request needs no guard. Hold one for work outside that pattern, such
/// as messages a service sends on its own, work that continues after the reply, or a task that
/// drops the request early.
///
/// Each guard holds one transaction and ends it on drop, on every path out of the code that holds
/// it. Bind it to a name such as `_busy`, because `let _ = Transaction::begin()` drops the guard,
/// and ends the transaction, in the same statement. Cloning a guard begins another transaction. A guard passed to [`mem::forget`] never ends its
/// transaction, so the process never counts as idle again.
///
/// Once a connection's handler receives
/// [`ErrorKind::TerminationImminent`](crate::error::ErrorKind::TerminationImminent), the system
/// is stopping the process. Dropping the last guard then lets the process exit, so code after that
/// drop may never run.
///
/// [`mem::forget`]: std::mem::forget
///
/// # Examples
///
/// ```
/// use xpc::{connection::Sender, message::Dictionary, service::Transaction};
///
/// fn broadcast(clients: &[Sender], update: &Dictionary) {
///     let _busy = Transaction::begin();
///     for client in clients {
///         let _ = client.send_message(update);
///     }
///     // `_busy` drops here, and the service may be idle again
/// }
/// ```
#[doc(alias = "xpc_transaction_end")]
#[derive(Debug)]
#[must_use = "dropping a `Transaction` ends it at once"]
pub struct Transaction(());

impl Transaction {
    /// Begins a transaction, which lasts until the guard drops.
    ///
    /// This corresponds to [`xpc_transaction_begin`](libxpc_sys::xpc_transaction_begin).
    #[doc(alias = "xpc_transaction_begin")]
    #[inline]
    pub fn begin() -> Self {
        // SAFETY: The call takes no arguments and only raises the process's transaction count
        unsafe { xpc_transaction_begin() };
        Self(())
    }
}

impl Clone for Transaction {
    /// Begins another transaction, which the clone ends when it drops.
    #[inline]
    fn clone(&self) -> Self {
        Self::begin()
    }
}

impl Drop for Transaction {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: This guard began exactly one transaction, so ending it keeps the count balanced
        unsafe { xpc_transaction_end() };
    }
}

#[cfg(test)]
mod tests;
