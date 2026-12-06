use std::mem;

use super::Transaction;

#[test]
fn a_transaction_is_free_to_hold() {
    assert_eq!(mem::size_of::<Transaction>(), 0);
}

#[test]
fn clones_and_drops_stay_balanced() {
    // libxpc keeps the count to itself, so this only checks that nested and cloned guards run
    // their calls without trapping when they end in any order
    let outer = Transaction::begin();
    let inner = outer.clone();
    let third = inner.clone();
    drop(outer);
    drop(third);
    drop(inner);
}
