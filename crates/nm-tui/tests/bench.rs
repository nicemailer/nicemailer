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
    let client = nm_client::Client::connect_once(&dir, "tui").await.expect("connect to the core");
    let start = Instant::now();
    let _: nm_api::HelloResult =
        client.call(method::HELLO, nm_api::HelloParams { protocol_version: nm_api::PROTOCOL_VERSION, client: Some("tui".into()) }).await.unwrap();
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
                limit: Some(200),
                sort: ThreadSort::Received,
                filter: ThreadFilter::default(),
            },
        )
        .await
        .unwrap();
    let first_list = start.elapsed();
    assert!(!page.items.is_empty());
    println!("hello + list_folders + first page of the Inbox ({} rows) in {first_list:?}", page.items.len());
    assert!(first_list < Duration::from_millis(150), "first list in {first_list:?}, goal 150 ms");

    // A navigation key: the pure update plus the drawing of one screen, on
    // the state the TUI holds after that page.
    let mut state = State::new((120, 40));
    state.list.items = page.items;
    let mut total = Duration::ZERO;
    for _ in 0..10 {
        let t0 = Instant::now();
        let effects = update(&mut state, Input::Key(Key::char('j')));
        let drawn = render_to_string(&state, 120, 40);
        total += t0.elapsed();
        assert!(!drawn.is_empty());
        assert!(effects.iter().all(|e| !matches!(e, nm_tui::state::Effect::Quit)));
    }
    let per_key = total / 10;
    println!("one navigation key (update + draw of a 120×40 screen) in {per_key:?}");
    assert!(per_key < Duration::from_millis(16), "redraw in {per_key:?}, goal 16 ms");
}
