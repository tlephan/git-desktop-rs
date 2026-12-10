//! Repository tabs: opening, closing, cycling, reordering and persistence.
//! The repositories need not exist on disk; they load as missing.

use gd_core::AppStore;
use std::sync::Arc;

fn store() -> AppStore {
    AppStore::new(Arc::new(|| {}))
}

#[test]
fn tabs_open_close_cycle_and_persist() {
    let dir = tempfile::tempdir().unwrap();
    // Only this test runs in this binary, so setting the variable is safe.
    std::env::set_var("GIT_DESKTOP_DATA_DIR", dir.path());

    let mut s = store();
    let a = s.add_repository_record(dir.path().join("a"));
    let b = s.add_repository_record(dir.path().join("b"));
    let c = s.add_repository_record(dir.path().join("c"));
    let d = s.add_repository_record(dir.path().join("d"));

    // Selecting opens a tab next to the current one.
    s.select_repository(a);
    s.select_repository(c);
    s.select_repository(a);
    s.select_repository(b);
    assert_eq!(s.open_tabs, vec![a, b, c]);
    assert_eq!(s.selected_repository, Some(b));

    // Cycling wraps around.
    s.cycle_tab(true);
    assert_eq!(s.selected_repository, Some(c));
    s.cycle_tab(true);
    assert_eq!(s.selected_repository, Some(a));
    s.cycle_tab(false);
    assert_eq!(s.selected_repository, Some(c));

    // Closing an inactive tab keeps the selection.
    s.close_tab(a);
    assert_eq!(s.open_tabs, vec![b, c]);
    assert_eq!(s.selected_repository, Some(c));

    // Closing the last tab in the strip selects its left neighbour.
    s.close_tab(c);
    assert_eq!(s.open_tabs, vec![b]);
    assert_eq!(s.selected_repository, Some(b));
    assert!(s.state(c).is_none(), "an idle closed tab drops its state");

    // Reorder, then reload from disk.
    s.select_repository(d);
    s.select_repository(a);
    assert_eq!(s.open_tabs, vec![b, d, a]);
    s.move_tab(2, 0);
    assert_eq!(s.open_tabs, vec![a, b, d]);
    drop(s);
    let mut s = store();
    assert_eq!(s.open_tabs, vec![a, b, d]);
    assert_eq!(s.selected_repository, Some(a));

    // Closing the selected tab selects its right neighbour.
    s.close_tab(a);
    assert_eq!(s.selected_repository, Some(b));

    // Removing a repository closes its tab.
    s.remove_repository(b, false);
    assert_eq!(s.open_tabs, vec![d]);
    assert_eq!(s.selected_repository, Some(d));

    s.close_other_tabs(d);
    assert_eq!(s.open_tabs, vec![d]);
    s.close_tab(d);
    assert!(s.open_tabs.is_empty());
    assert_eq!(s.selected_repository, None);
}
