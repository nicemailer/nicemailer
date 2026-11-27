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

use nm_api::{FolderRole, ListThreadsParams, Page, ThreadFilter, ThreadSort, ThreadSummary, method};
use nm_tui::keys::Key;
use nm_tui::state::{Input, State, update};
use nm_tui::view::render_to_string;

#[tokio::test]
#[ignore]
async fn first_list_under_150_ms_and_navigation_under_16_ms_on_100k_threads() {
    let dir = PathBuf::from(std::env::var("NM_BENCH_DATA_DIR").expect("NM_BENCH_DATA_DIR: the data directory of the 100,000-conversation mailbox"));
    // `connect_once` returns once `hello` is answered: the clock starts
    // there (section 2: "en moins de 150 ms après hello").
    let client = nm_client::Client::connect_once(&dir, "tui").await.expect("connect to the core");
    let start = Instant::now();
    let folders: nm_api::FolderList = client.call(method::LIST_FOLDERS, serde_json::json!({})).await.unwrap();
    let inbox = folders.items.iter().find(|f| f.role == Some(FolderRole::Inbox)).expect("an Inbox");
    let page: Page<ThreadSummary> = client
        .call(
            method::LIST_THREADS,
            ListThreadsParams {
                folder_id: Some(inbox.id),
                folder_ids: None,
                everything: None,
                cursor: None,
                // The page the TUI asks for a 40-row screen: three screens.
                limit: Some(117),
                sort: ThreadSort::Received,
                filter: ThreadFilter::default(),
            },
        )
        .await
        .unwrap();
    let first_list = start.elapsed();
    assert!(!page.items.is_empty());
    println!("list_folders + first page of the Inbox ({} rows) after hello in {first_list:?}", page.items.len());
    assert!(first_list < Duration::from_millis(150), "first list in {first_list:?}, goal 150 ms");

    // A navigation key: the pure update plus the drawing of one screen, on
    // the state the TUI holds after that page.
    // A state that takes keys: connected, with a keymap (a key refused
    // during a cut would measure nothing).
    let mut state = State::new((120, 40));
    state.screen = nm_tui::state::Screen::App;
    state.connection = nm_tui::state::Connection::Connected;
    state.keymap = Some(nm_tui::keymap::Keymap::from_view(&nm_tui::fake::keymap_view()));
    state.scope = Some(nm_tui::state::Scope::Folder { id: inbox.id });
    state.folders = folders.items.clone();
    state.list.items = page.items;
    let mut worst = Duration::ZERO;
    for _ in 0..20 {
        let t0 = Instant::now();
        let before = state.list.selected;
        let effects = update(&mut state, Input::Key(Key::char('j')));
        let drawn = render_to_string(&state, 120, 40);
        worst = worst.max(t0.elapsed());
        assert!(!drawn.is_empty());
        assert_eq!(state.list.selected, before + 1, "the key moved the selection");
        assert!(effects.iter().all(|e| !matches!(e, nm_tui::state::Effect::Quit)));
    }
    println!("one navigation key (update + draw of a 120×40 screen), the slowest of 20: {worst:?}");
    assert!(worst < Duration::from_millis(16), "redraw in {worst:?}, goal 16 ms");
}
