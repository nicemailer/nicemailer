# Upgrading a database: schema migrations and reinterpretation

A NiceMailer database lives for years and is upgraded by every new version of the core. Two independent mechanisms do it:

| | Schema migrations | Reinterpretation (`reindex`) |
| --- | --- | --- |
| What changes | tables, columns, indexes, and data that must be fixed at once | what the parser extracted from the raw mails: bodies, snippets, search index… |
| Version number | `PRAGMA user_version` of the database file, compared with `SCHEMA_VERSION` (`crates/nm-store/src/lib.rs`) | `message_body.parser_version` of each body, compared with `PARSER_VERSION` (`crates/nm-store/src/ingest.rs`) |
| Code | `crates/nm-store/src/migrations.rs` | `crates/nm-store/src/reindex.rs` |
| When | when the database is opened, before anything else | in the background, after the core has started |
| Blocks the app | yes, until it is done | no: the app keeps being answered |
| Unit of work | one version at a time, one transaction each | batches of mails, short transactions |

Rule of thumb: a migration does what the code cannot work without (a new column, an index the queries rely on); everything that can wait, and anything that needs the raw files, goes to the reinterpretation.

## Schema versions

`specifications/schema.sql` always creates the **latest** schema, and ends with `PRAGMA user_version = N`. A database created by an earlier version is brought up to it by the migrations, one version at a time.

| Version | Content |
| --- | --- |
| 1 | First schema. Edited in place during development, before any release (see "Incomplete version 1" below). Frozen in `crates/nm-store/tests/fixtures/schema_v1.sql`. |
| 2 | Indexes for large mailboxes: `idx_message_thread` becomes `(thread_id, folder_id, date_received, id)`; partial indexes for flagged, answered and attachment messages; `thread.date_last_modified` and the four thread indexes of Everything. Data: names and subjects with RFC 2047 encoded words glued inside a word decoded (`encoded_words.rs`), in `message`, `thread`, `address` and the search index; empty address names filled from the oldest mail the address sent with a name. About 30 s on 275,000 mails. |
| 3 | Remote images: `address.remote_images` (the sender's mails are shown with their remote images) and `message_body.tracking_pixels`. Two columns added at the end of their tables, instant. The bodies get their `nm-remote:` sources and pixel counts from the reinterpretation (`PARSER_VERSION` 8), in the background: bodies without remote image are only marked, the others (about two in three on a real mailbox) are read again from their raw file. |
| 4 | Accounts: `account.disabled_at`, the date the key of an IMAP account left `accounts.toml` (`config.toml` before the accounts had a file of their own) (`NULL` while it is there), and `account.position`, the display order of the accounts, set to the id of each existing account so the order stays the creation order. Two columns added at the end of a small table, instant. |
| 5 | `draft.after_send` accepts `stay`, the trial option "leave the conversation where it is" of the filing chosen at sending. SQLite cannot change a `CHECK` in place, so `draft` is made again (new table, rows copied, old one dropped, new one renamed); the rows of `draft_attachment`, which the drop would delete through `ON DELETE CASCADE`, are kept aside and put back. A few rows: instant. |
| 6 | `draft.forward_of_message_id`, the mail a forward carries (`F`). A column added at the end of a small table: instant. |
| 7 | `draft.send_account_id`, the account that sends a draft when it is not the draft's own: a reply to a mail of an account that cannot send, or a sender changed in the reply (`docs/sending.md`, "Choosing the sender"). A column added at the end of a small table: instant. |
| 8 | `idx_thread_folder_received` and `idx_thread_folder_date_modified`: the rows of `thread_folder` of every folder in date order, for the virtual folder All Mail, which walks its folders at once and stops after a page (`queries.rs`, `list_all_mail`). Two indexes built from `thread_folder`: 0.15 s on 97,000 rows. |
| 9 | The folder of a conversation in `thread` (`dossiers.md`, "Dossier d'une conversation"): five columns added at the end of `thread` (`folder`, `has_sent`, `has_draft`, `has_quarantine`, `has_deleted`), computed for every thread in one set-based statement (`refresh_all_threads_sql`, the rule of `refresh_thread`, checked equal by a test); the counters become "live" (without Deleted, Junk and Banned). `thread_folder` and its indexes are dropped; the 24 list indexes of `thread` and `idx_message_received` (Mail date…) are created after the values are written. 15 s on a real mailbox of 400,000 mails (296,000 conversations), core start included; the file keeps its size until a `VACUUM`. |
| 10 | The bodies and the search index move to a second file, `nicemailer_body.db` (`specifications/schema_body.sql`), attached as `body` to every connection ([backup.md](backup.md)). The bodies are copied row by row; the FTS5 index is copied as it is, its five shadow tables (`_data`, `_idx`, `_content`, `_docsize`, `_config`) into a table created with the same settings, without tokenizing the mail again (an `integrity-check` of the index passes after it, `tests/migrations.rs`). The old tables and their triggers are dropped, the triggers that tie the two files become TEMP (`lib.rs`, `TEMP_TRIGGERS`), and the main file is compacted (`VACUUM`). 230 s on a real mailbox of 400,000 mails, nearly all of it copying 11 GB: the main file goes from 12.3 GB to 516 MB. It needs as much free space as the bodies while it runs. Interrupted, it starts again from the beginning (the rows of the new file are deleted first). |
| 12 | People and robots ([senders.md](senders.md)): columns at the end of `address` (verdict, forced verdict, `written_to`, counts by nature), `message` (`sender_signals`, `sender_kind`) and `thread` (`has_person`), and the partial index `idx_message_sender_pending` of the mails whose clues are still to read. `address.written_to` is filled from the recipients of Sent. About 3 s on 400,000 mails (SQLite checks the `CHECK` of each new column on every row). The clues themselves are read afterwards, in the background, by the catch-up of [senders.md](senders.md). |
| 11 | The four partial indexes of the virtual folder Work (`idx_thread_work_received`…, `folder IN ('i','t','w')`): Inbox, Todo and Waiting together. They hold only the conversations to deal with: instant. |
| 14 | `idx_message_reply`, the replies (`In-Reply-To` set) by folder and thread, partial: the "answered" attribute reads from it the threads with a reply of the user in Sent (`queries.rs`, `filter_clause`). 1.6 MB and 0.1 s on 400,000 mails. |
| 16 | The pace of the logins learnt from each server ([sync.md](sync.md), "Logins: a pace learnt from the server's blocks"): `account.login_limit`, `login_blocked_at`, `login_pause_until`, `login_ok_at`. Four columns added at the end of a small table, empty: instant. |
| 13 | The AI assistance ([ai.md](ai.md), "History of runs"): two new tables, `ai_run` (one row per run of a prompt) and `ai_suggestion` (the targets suggested for a batch), with their indexes. Empty: instant. |
| 17 | The Files screen ([files-screen.md](files-screen.md), `fichiers.md`): `attachment.kind` (the category, computed from the MIME type and the name) and `attachment.name_norm` (the name folded, for the `/` filter and the name sort), filled for the existing rows at the migration; a size missing on very old rows set to 0. Four indexes on `attachment`, created after the values: `idx_attachment_kind`, `idx_attachment_size`, `idx_attachment_name` (the sorts walk them and stop after a page) and `idx_attachment_file` (size, type, name: the other occurrences of a file, which `list_attachments` reads to keep only the oldest listed one, `attachment_list.rs`, `first_occurrence_sql`). The duplicates are not stored: they depend on what is listed. About 2 s on 400,000 mails. |
| 18 | `attachment.name_norm` folded again. `nm_api::fold_name` kept two kinds of accents in the folded name, so the `/` filter of the Files screen did not find them: decomposed accents (Unicode NFD, `e` then U+0301, as the Finder of macOS writes file names: "signé" was found neither with `/signe` nor `/signé`) and the accents of uppercase letters ("SIGNÉ"). Every name is folded again in Rust; only the rows that change are written: 2,076 out of 164,740 on a real mailbox, whose core start with this migration took 7 s, the backup made before it included. |
| 20 | The private title of a conversation ([thread-titles.md](thread-titles.md)): `thread.custom_subject` and its folded copy `thread.custom_subject_norm`, added at the end of the table (no row written: instant), and the partial index `idx_thread_custom_subject`, empty at that point. |
| 21 | `attachment.kind` computed again (`AttachmentKind::of`): every category now has its extensions, so a file sent as `application/octet-stream` keeps its category (a `.docx` was a plain file, which the Type… filter of the Files screen did not find), and an HTML file is a text by its name as by its type. Only the rows whose category changes are written: 2,756 out of 164,740 on a real mailbox (1,321 images, 571 documents become texts, 335 HTML files leave code), in 1.7 s, the backup included. |
| 22 | `account.correspondents_accepted`: remembers whether the recipients of Sent have already been accepted into the Inbox (initial setup, activation, mbox import, or Settings button), so Settings only shows the one-time Correspondents button when it has not run yet. One column added at the end of a small table, default `0`: instant. |
| 23 | `message_keyword.keyword` changed to `COLLATE NOCASE` (deduplicating case-only keyword duplicates so IMAP keyword matching is case-insensitive as required by RFC 3501), plus four indexes (`idx_message_from_date`, `idx_message_body_pending`, `idx_pending_action_active`, `idx_ai_suggestion_pending`) speeding up sender lookups, pending-body sync, spool claims and AI suggestion queries. |
| 24 | `draft.id` becomes `AUTOINCREMENT`: the id of a draft that left (sent, abandoned) is never given to a new one, since the actions of the spool still name it in their payload (`draft_id`). `draft` is made again as in version 5, its attachments kept aside; the counter starts above every id in `draft` and every `draft_id` of `pending_action`. A few rows: instant (the backup made before it is what takes time). |
| 27 | `audit_log.entity` accepts `draft`, for the lines of the drafts of an AI agent ([mcp.md](mcp.md), "History of the drafts"). SQLite cannot change a `CHECK` in place, so the table is made again, its lines copied with their ids (undo tokens name them) and `author` column, and its two indexes rebuilt: 2 s for 500,000 lines on a loaded machine; a real log of 60,000 lines (a year of a mailbox of 300,000 mails, purged at 365 days) takes a fraction of a second. |
| 28 | The confirmed sending of an AI agent ([mcp.md](mcp.md), "Sending"): `draft.state` accepts `awaiting_confirmation` (the draft frozen until the user decides), `draft_attachment.origin_path` (the path a file was attached from, shown by the confirmation), and the table `send_request` (one row per request, kept once decided so that the agent can ask what became of its mail). `draft` is made again for its `CHECK`, as in version 24, its attachments kept aside and its `AUTOINCREMENT` counter kept. A few rows: instant. |
| 29 | `send_request` made again in its final form: `action_id` (the `send` action of an accepted request) and the states `delivered` and `cancelled`. The first `to_28` (in development builds, never in a tagged release) created the table without them and was changed afterwards, so a database migrated by it kept the old table: every mail accepted by the SMTP server then failed to be recorded, its draft stayed `sending` and the core sent it again. Rows and the `AUTOINCREMENT` counter are kept; an accepted request gets back the latest `send` action of its draft. Instant (1.5 s on a real mailbox of 400,000 mails, the backup included). |
| 19 | The Last word attributes ([geek-ui.md](geek-ui.md), `ui.md`, "Dernier mot"): a table `own_address`, the mailbox's addresses (those of the archive accounts here; the core adds those of `accounts.toml` at its start and at each reading of the file, `Store::set_own_addresses`), and `thread.last_is_mine`, the user wrote the latest mail (the list's arrow), computed for every thread in one set-based statement (`last_word_sql`). About 2 s on a real mailbox of 300,000 conversations, and 1 s more at the next start when `accounts.toml` adds addresses. |

The reasons for the indexes of version 2, with measurements, are in `specifications/modele de donnees.md`, section 11.

## What happens when a database is opened

`Store::open` (`lib.rs`, `init`) runs these steps, in this order, every time:

1. **Connection settings.** `foreign_keys`, `synchronous = NORMAL`, `temp_store`, `busy_timeout`, `cache_size`: they are not stored in the file, so they are set on every connection.
2. **Read `PRAGMA user_version`, then attach the body file** (`nicemailer_body.db`, [backup.md](backup.md)) as `body`, creating its tables when it is new or was deleted.
3. **Decide:**
   - `0`: an empty file (a non-empty SQLite file at version 0 is refused rather than overwritten). `schema.sql` is run as is, and the database is at the latest version. A body file found next to it is emptied: it belonged to a database that is gone.
   - Greater than `SCHEMA_VERSION`: the database was written by a newer core. It is refused with `SchemaTooNew` ("schema version N is newer than this version of NiceMailer"), and nothing is touched (the core does not even open it: it stays in maintenance, `newer_schema`, [updates.md](updates.md)): an older core does not know what the newer columns mean, and writing to them could corrupt the data.
   - Otherwise, an earlier version (or the current one): `check_schema` checks it is complete (below), then `migrations::migrate` upgrades it. At the current version there is nothing to migrate.
   - After a migration from before version 10, `VACUUM main` gives back the pages the bodies left.
3b. **The two files tied together.** The TEMP triggers that follow `message` into the body file are created, and `reconcile_bodies` makes the two files agree after a crash between their commits, unless the last close was clean and nothing touched the files since ([backup.md](backup.md), "Atomic commits"). The core writes how long each step of the opening took in its log: `startup: store opened after 949 ms (inspect 6, open 0, version 2, body file 1, schema 0, reconcile 931, statistics 6)`.
4. **Planner statistics.** `PRAGMA optimize = 0x10002` analyzes the tables whose size changed much since the last analysis, with a bounded effort. The queries are written to be fast without statistics (the query plan tests check it); this is a safety net. Only the averages are kept (`sqlite_stat1`): the samples of values (`sqlite_stat4`) are deleted, here and after an import (`Store::optimize`). They describe the accounts and folders of the last analysis, and an account created since looks empty to the planner: on a real mailbox, the threading of an mbox import then read every message of the account for each id cited. Without the samples, the list queries of a real mailbox took 215 ms in total instead of 411 ms (`lib.rs`, `refresh_statistics`; test: `crates/nm-store/tests/statistics.rs`).

`migrate` loops from the database's version to `SCHEMA_VERSION`. Each step:

```text
BEGIN IMMEDIATE                     -- the write lock, at once
  to_N(tx)                          -- DDL and data of version N
  PRAGMA user_version = N
COMMIT
```

So each version is applied entirely or not at all. A crash, a full disk, or an error in the middle of a step rolls it back: the database stays at the previous version, consistent, and the next start migrates it again. Two steps are never mixed in one transaction, so a database migrated from version 1 to version 3 stops at 2 if step 3 fails.

### Who opens the database

- **The core** (`nicemailer-core`), at start. It holds the single-instance lock of the data directory (`lock` file), so no other core writes meanwhile.
- **The CLI**, for `nicemailer seed` only, which works on the database directly and asks for the core to be stopped. It migrates the same way.
- The app never opens the database: it talks to the core over its socket. The scripts (`scripts/import-mail-export.py`) only read it, read-only.

### Incomplete version 1: `OutdatedSchema`

Before the first release, version 1 was edited in place: development databases created early may lack tables or columns added since. Such a database cannot be migrated (the migrations assume a complete version 1), so `check_schema` probes it first: each check prepares a query on a table or column (`SELECT kind, address FROM account`, `SELECT one_click FROM message_unsubscribe`…), which fails without running anything if it is missing, and the database is refused with `OutdatedSchema` ("base créée par une version de développement antérieure (… absent) : recréez-la"). The old trigger `message_fts_ai`, from a time when a trigger filled the search index, is refused too: with it, every new mail would be indexed twice. From version 2 on, `check_schema` also requires what each version added (`thread.date_last_modified` for 2).

### Choosing a mailbox: `nicemailer mailbox check` and `upgrade`

The core migrates its own database at its start, without asking: after an update of NiceMailer, the mailbox in use simply goes on. Another folder chosen in the app ("Change Mailbox…") is different: the user may not want an old mailbox upgraded, since an older NiceMailer will then refuse it. So the app asks first ([app-bundle.md](app-bundle.md), "The folder is checked before the switch"), through two commands of the CLI that work on a folder without the core. Like every `nicemailer mailbox` command, they work on the mailbox in use unless `--data-dir` names another folder, which the app always does:

```sh
nicemailer mailbox check                                # the mailbox in use; changes nothing
nicemailer mailbox check --data-dir <folder>            # another folder
nicemailer mailbox check --data-dir <folder> --json     # what the app reads
nicemailer mailbox upgrade --data-dir <folder>          # migrates it to this version
```

`check` (`nm_store::inspect`) applies the rules of `Store::open` without writing: the file is opened without the right to create it, the connection is `query_only`, and the answer is one of `new` (no file, an empty one, or version 0 without tables), `current`, `upgradable {from, to}`, `outdated {missing}` (what `check_schema` finds missing: an incomplete version 1, below), `too_new {found, expected}`, or `unreadable {message}`. The JSON adds `path` and `in_use` (a core holds the folder's lock).

`upgrade` refuses anything but `upgradable`, takes the folder's lock as a core would (it fails if a core uses the folder), and migrates the database as at a core's start: copied first, one version per transaction, the copy put back if a version fails (`nm_store::upgrade::migrate`).

### Limits

- **A migration is one-way.** Once migrated, the database is refused by the previous core (`SchemaTooNew`). Before the first start of a new core on a mailbox that matters, copy the database; on APFS the copy is instant and takes no space until the files differ:

  ```sh
  cp -c "$HOME/Library/Application Support/NiceMailer/nicemailer.db" ~/nicemailer-backup.db
  ```

  (Stop the core first, or copy `nicemailer.db-wal` too: recent writes may still be there.)
- **Nothing is served during a migration.** The core answers every client with `MAINTENANCE` and the version reached so far until it is over (about 30 s for version 2 on 275,000 mails; [updates.md](updates.md)). Keep migrations short: what can wait belongs to the reinterpretation.
- **A backup around each migration.** The core (and `nicemailer mailbox upgrade`) copies both files of the database before migrating (`nicemailer.db.bak-v<version>`, a clone on APFS), puts the copy back if a version fails, and keeps it until the next migration (`nm_store::upgrade`, [updates.md](updates.md), "The database upgraded"). The copy by hand below is still the way to keep a mailbox the previous NiceMailer can open after a successful upgrade.
- **One big transaction.** A step that rewrites many rows grows the WAL file (`nicemailer.db-wal`) by about as much; it is folded back into the database at the next checkpoints.

## Adding a schema version

Say version 3:

1. **`specifications/schema.sql`**: change the schema to the new state (tables, columns, indexes, with their French comments, `(version 3)` where it helps the reader), and set `PRAGMA user_version = 3`. A column added to an existing table goes **at the end** of it: `ALTER TABLE ADD COLUMN` can only add there, and the test below compares the columns in order.
2. **`lib.rs`**: `SCHEMA_VERSION = 3`, with a line in its comment saying what version 3 brings.
3. **`migrations.rs`**: a function `to_3(conn)` with the same changes as statements (`CREATE INDEX`, `ALTER TABLE … ADD COLUMN`, data updates), and the arm `2 => to_3(&tx)?` in `migrate`. Its comment says what it does and why.
   - SQLite cannot change or drop a column in place. That needs the table to be rebuilt (create the new table, copy, drop, rename, recreate indexes and triggers, with `foreign_keys` off), the procedure of the SQLite documentation, "Making Other Kinds Of Table Schema Changes".
   - Heavy data work (reading every body, every raw file) does not belong here: see the reinterpretation.
   - Never change `to_2` or an earlier step once a build that runs it has opened a real mailbox (a tagged release, or a development build installed): databases went through it. A fix to such a step is a new step, written to run on both shapes (version 29 repairs a `to_28` changed after its release).
4. **`check_schema`**: add a check for what version 3 adds, under `if version >= 3`.
5. **Tests** (`crates/nm-store/tests/migrations.rs`):
   - `migrating_version_1_gives_the_latest_schema` must pass unchanged: it migrates a version 1 database (`fixtures/schema_v1.sql`, never edited) through every step, and compares it with a fresh database, table by table (columns from `PRAGMA table_xinfo`) and index by index (definitions, whitespace collapsed). It catches a step that forgets an index, or a `schema.sql` that drifts from the migrations.
   - Add a fixture of the last released version, taken from git (`git show <tag>:specifications/schema.sql > crates/nm-store/tests/fixtures/schema_v2.sql`), and a test that migrates it with data and checks the data of `to_3`, as `migration_repairs_names_and_subjects_and_fills_thread_dates` does for version 2.
6. **Documentation**: the table of versions above, and `specifications/modele de donnees.md` for the reasons of the change.
7. **Try it on a real mailbox** (below) and note how long it takes in the table of versions.

## Reinterpretation: parser versions and `reindex`

`message_body` is an interpretation of the raw message (`specifications/stockage-brut.md`, section 8), and `message_body.parser_version` says which parser produced it. The history of `PARSER_VERSION` is in its comment in `ingest.rs`; the versions that changed what is stored:

| Version | Change |
| --- | --- |

### When it runs

At start, the core launches a thread (`start_reindex`, `crates/nm-daemon/src/main.rs`) that counts the bodies older than `PARSER_VERSION`, plus the messages that have no body (their first parse failed). If there are none, it stops at once. The count runs on a read connection, not under the store lock: cold, at the start, it took up to 2.5 s on a large mailbox, and the app's first requests waited for the lock meanwhile. The count and the work list are read from the index `idx_message_body_parser`, never from the bodies themselves: a join with `message_body` reads the whole text of every mail, which took 30 s on a large mailbox.

The core's log shows it:

```text
reindex : 274939 mails analysés par une version antérieure, en tâche de fond
reindex : 3800 / 31599
reindex terminé : 31599 mails réanalysés, 350 corrigés sans relecture, 242990 inchangés, 0 bruts introuvables, 0 illisibles, 201 noms d'adresses complétés, en 116.8 s
```

### What it does

`reindex::reindex` works in three passes.

1. **Bodies that cannot change are only marked.** A parser version can say which bodies it may change; the others are set to the new version without being read again (`skip_unchanged`). Version 6 only changes a text holding `&…;` or HTML markup: the other version 5 bodies are marked as version 6 by one `UPDATE` with `NOT LIKE` conditions, wider than the parser's own test, so that no body that may change is skipped. About nine bodies in ten.
2. **Changes that can be computed from what is stored need no raw file** (`repair_stored`). Version 7 decodes the stored text and encodes the stored HTML once more; only the bodies that actually change are written, with their snippet and their row of the search index.
3. **The rest is parsed again from the raw files.** Reading, decompressing and parsing run in parallel on every processor core, without the store lock. The writes rewrite the body (created if it was missing), the snippet, the body column of the search index and `message_unsubscribe`, and give a name to the addresses that have none (as at ingestion: a name already set is never replaced). A body that comes out the same is not rewritten.

Not rewritten: the interpreted headers (threads, recipients, references), the attachments (their ids and extracted files are in use), the authentication verdict, folders and flags. The raw files are never modified. A missing or corrupt raw file is counted (`bruts introuvables`) and the body left as it was; the next start tries again.

### Keeping the app answered

The reinterpretation shares the database with the app's requests through the store lock. The constants of `reindex.rs`, and the measurements behind them on 275,000 mails:

| Constant | Value | Why |
| --- | --- | --- |
| `RANGE` | 500 message ids | The first two passes read the bodies by ranges of ids, the lock released between two ranges. In one statement, the app waited 49 s for its first list. |
| pause | 2 ms after each range or write | A Rust `Mutex` is not fair: a thread that releases it and asks again at once usually gets it back. Without the pause, the app's requests waited for the end of the loop (37 s). |
| `BATCH_SIZE` | 50 mails | Parsed together, written together. With 200, a list waited up to 0.4 s. |
| `WRITE_BYTES` | 2 MB of text | A transaction is committed when this much text has been written. Rewriting a 10 MB body and its search index row takes about 1 s; fifty of them in one transaction held the lock 40 s. |

Result: during a full reinterpretation (2 minutes), the app's lists answered in 96 ms on average, 2.6 s at worst (a 10 MB mail being written). No event is sent: a body only shows when its thread is opened, and an event per batch would make the app reload its list hundreds of times. A thread already open shows its new body when opened again.

### Raising the parser version

1. Change the parser (`ingest.rs`, `html_text.rs`…), raise `PARSER_VERSION`, and add a line to its comment.
2. Decide which stored bodies the change can affect:
   - **If you can tell from the stored text or HTML which bodies may change**, add a rule like `skip_unchanged` (a wide SQL condition: when in doubt, the body is read again).
   - **If the change can be computed from what is stored**, a function like `repair_stored` avoids reading the raw files.
   - **Otherwise every older body is parsed again**: the default, always correct, just slower (an estimate from the 31,600 mails reparsed in about 100 s: some 15 minutes for 275,000 mails, in the background).

   `repair_stored` asserts (in debug builds, so in the tests) that `PARSER_VERSION` is 7: raising the version makes the tests fail there until the passes are reviewed for the new version.
3. Tests in `crates/nm-store/tests/reindex.rs`: put rows back as the previous version left them (an `UPDATE message_body SET parser_version = …` plus the old text), run `reindex`, check what changed and what did not. Existing tests cover a missing body, a missing raw file, a name set by the user, an unchanged body not rewritten, a repair without raw files.
4. Try it on a real mailbox (below), watching the count of each pass and the app's latency.
5. Update this page and `docs/core-library.md` if what users see changes.

## Trying an upgrade on a real mailbox

Never on the mailbox itself first. On APFS, a copy of the database is instant (`cp -c` clones the file):

```sh
D="$HOME/Library/Application Support/NiceMailer-archive"   # the data directory
T=/tmp/nmtry; mkdir -p $T
cp -c "$D/nicemailer.db" $T/
[ -s "$D/nicemailer.db-wal" ] && cp -c "$D/nicemailer.db-wal" $T/
[ -f "$D/nicemailer_body.db" ] && cp -c "$D"/nicemailer_body.db* $T/   # from version 10
ln -s "$D/raw.noindex" $T/raw.noindex     # the raw files, read only
target/release/nicemailer-core --data-dir $T
```

- Keep the copy's path short: the core's socket lives in the data directory, and a Unix socket path is limited to about 100 characters.
- The raw files are shared through the link: the reinterpretation only reads them.
- While it runs, time the app's lists from another terminal (`nicemailer --data-dir $T call list_threads '{"everything": {}, "limit": 60}'`), and check the result with `sqlite3 $T/nicemailer.db`.
- `make bench` with `BENCH_DATA_DIR=$T` times every list afterwards (`docs/testing.md`).

Delete the copy afterwards (`rm -rf $T`).
