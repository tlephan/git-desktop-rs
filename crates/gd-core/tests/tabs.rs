//! Repository tabs: opening, closing, cycling, reordering, pinning and
//! persistence.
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

    // Pinning moves a tab to the end of the pinned group at the left.
    let e = s.add_repository_record(dir.path().join("e"));
    for id in [a, c, d, e] {
        s.select_repository(id);
    }
    assert_eq!(s.open_tabs, vec![a, c, d, e]);
    s.pin_tab(d);
    s.pin_tab(e);
    assert_eq!(s.open_tabs, vec![d, e, a, c]);
    assert_eq!(s.pinned_tabs, vec![d, e]);

    // A pinned tab can't be closed, and "close others" keeps it.
    s.close_tab(d);
    assert_eq!(s.open_tabs, vec![d, e, a, c]);
    s.close_other_tabs(c);
    assert_eq!(s.open_tabs, vec![d, e, c]);
    assert_eq!(s.selected_repository, Some(c));

    // A new tab never opens among the pinned ones.
    s.select_repository(d);
    s.select_repository(a);
    assert_eq!(s.open_tabs, vec![d, e, a, c]);

    // Dragging keeps each tab in its own group.
    s.move_tab(3, 0);
    assert_eq!(s.open_tabs, vec![d, e, c, a]);
    s.move_tab(0, 3);
    assert_eq!(s.open_tabs, vec![e, d, c, a]);

    // Pins survive a restart.
    drop(s);
    let mut s = store();
    assert_eq!(s.open_tabs, vec![e, d, c, a]);
    assert_eq!(s.pinned_tabs, vec![e, d]);

    // Unpinning puts the tab first after the pinned group, and then it closes.
    s.unpin_tab(e);
    assert_eq!(s.open_tabs, vec![d, e, c, a]);
    assert_eq!(s.pinned_tabs, vec![d]);
    s.close_tab(e);
    assert_eq!(s.open_tabs, vec![d, c, a]);

    // Removing a pinned repository unpins it.
    s.remove_repository(d, false);
    assert_eq!(s.open_tabs, vec![c, a]);
    assert!(s.pinned_tabs.is_empty());
}
