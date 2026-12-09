//! The measured goal of `specifications/tui.md` section 2, principle 3:
//! the first list displayed in under 150 ms after `hello` on a mailbox of
//! 100,000 conversations, and a navigation key redrawn in under 16 ms.
//!
//! `#[ignore]` like the other volume tests: run by `make bench` with
//! `NM_BENCH_DATA_DIR` pointing at a generated mailbox of 100,000
//! conversations whose core runs (`scripts/bench.sh` is the base; this test
//! drives the core through `nm-client` and then the TUI's own state).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use nm_api::{
    AccountView, FolderRole, Items, KeymapView, ListThreadsParams, Page, ThreadFilter, ThreadSort,
    ThreadSummary, ThreadView, method,
};
use nm_tui::keys::Key;
use nm_tui::state::{Input, ReaderState, Screen, State, update};
use nm_tui::view;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

#[tokio::test]
#[ignore]
async fn first_list_under_150_ms_and_navigation_under_16_ms_on_100k_threads() {
    let dir = PathBuf::from(
        std::env::var("NM_BENCH_DATA_DIR")
            .expect("NM_BENCH_DATA_DIR: the data directory of the 100,000-conversation mailbox"),
    );
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("test terminal");

    // `connect_once` returns once `hello` is answered: the clock starts
    // there (section 2: "en moins de 150 ms après hello") and measures the
    // full startup chain the TUI actually runs: list_accounts → list_folders
    // → keymap_get + list_threads + get_thread + first frame draw.
    let client = nm_client::Client::connect_once(&dir, "tui").await.expect("connect to the core");
    let start = Instant::now();
    let accounts: Items<AccountView> = client.call(method::LIST_ACCOUNTS, serde_json::json!({})).await.unwrap();
    let folders: nm_api::FolderList = client.call(method::LIST_FOLDERS, serde_json::json!({})).await.unwrap();
    let inbox_id = folders.items.iter().find(|f| f.role == Some(FolderRole::Inbox)).expect("an Inbox").id;
    let (km, page): (KeymapView, Page<ThreadSummary>) = tokio::try_join!(
        client.call(method::KEYMAP_GET, serde_json::json!({})),
        client.call(
            method::LIST_THREADS,
            ListThreadsParams {
                folder_id: Some(inbox_id),
                folder_ids: None,
                everything: None,
                cursor: None,
                // The page the TUI asks for a 40-row screen: three screens.
                limit: Some(117),
                sort: ThreadSort::Received,
                filter: ThreadFilter::default(),
            },
        ),
    )
    .unwrap();
    assert!(!page.items.is_empty());
    let first_thread: ThreadView = client
        .call(method::GET_THREAD, serde_json::json!({ "id": page.items[0].id }))
        .await
        .unwrap();

    let mut state = State::new((120, 40));
    state.screen = Screen::App;
    state.connection = nm_tui::state::Connection::Connected;
    state.accounts = accounts.items;
    state.folders = folders.items;
    state.keymap = Some(nm_tui::keymap::Keymap::from_view(&km));
    state.scope = Some(nm_tui::state::Scope::Folder { id: inbox_id });
    state.list.items = page.items;
    state.reader = Some(ReaderState {
        thread_id: first_thread.id,
        thread: Some(first_thread),
        request: None,
        full: false,
        scroll: 0,
        cursor: 0,
        unfolded: Default::default(),
        all_unfolded: false,
    });
    let completed = terminal.draw(|f| view::view(&state, f)).unwrap();
    let _ = view::hyperlinks(completed.buffer, view::reader_area(&state, completed.area));
    let first_list = start.elapsed();
    println!(
        "startup chain (accounts + folders + keymap + {} rows + first thread + first draw) after hello in {first_list:?}",
        state.list.items.len()
    );
    assert!(first_list < Duration::from_millis(150), "first list in {first_list:?}, goal 150 ms");

    // Warm up allocator & layout caches, then time 50 navigation keys with a
    // populated reader, reusing one Terminal + OSC 8 hyperlink scan.
    for _ in 0..2 {
        let _ = update(&mut state, Input::Key(Key::char('j')));
        let completed = terminal.draw(|f| view::view(&state, f)).unwrap();
        let _ = view::hyperlinks(completed.buffer, view::reader_area(&state, completed.area));
    }
    let mut samples: Vec<Duration> = Vec::with_capacity(50);
    for _ in 0..50 {
        let t0 = Instant::now();
        let before = state.list.selected;
        let effects = update(&mut state, Input::Key(Key::char('j')));
        let completed = terminal.draw(|f| view::view(&state, f)).unwrap();
        let _ = view::hyperlinks(completed.buffer, view::reader_area(&state, completed.area));
        samples.push(t0.elapsed());
        assert_eq!(state.list.selected, before + 1, "the key moved the selection");
        assert!(effects.iter().all(|e| !matches!(e, nm_tui::state::Effect::Quit)));
    }
    samples.sort();
    let min = samples[0];
    let p50 = samples[samples.len() / 2];
    let p95 = samples[(samples.len() * 95) / 100];
    let max = *samples.last().unwrap();
    println!("navigation key (update + draw + hyperlinks, 120×40, n=50): min={min:?} p50={p50:?} p95={p95:?} max={max:?}");
    assert!(max < Duration::from_millis(16), "worst redraw {max:?} (p95={p95:?}), goal 16 ms");
}
