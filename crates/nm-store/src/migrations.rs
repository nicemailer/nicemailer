//! Schema migrations: bring a database created by an earlier version up to
//! `SCHEMA_VERSION`.
//!
//! A fresh database is created directly at the latest version by
//! `specifications/schema.sql`. An existing one is upgraded here, one
//! version at a time, each step in its own transaction: if a step fails
//! (disk full, crash), SQLite rolls it back and the database stays at the
//! previous version, ready to be migrated again at the next start.
//!
//! The test `migrating_version_1_gives_the_latest_schema`
//! (`tests/migrations.rs`) checks that a migrated database has exactly the
//! tables, columns and indexes of a fresh one, so `schema.sql` and this file
//! cannot drift apart unnoticed.

use rusqlite::{Connection, TransactionBehavior, params};

use crate::Result;
use crate::encoded_words::decode_leftovers;

/// Upgrades the database from `version` to `SCHEMA_VERSION`. `on_version`
/// is called with each version reached, once its step is committed: the
/// core shows it as the progress of the migration (`mise-a-jour.md`,
/// section 4).
///
/// Rust note: `&dyn Fn(i64)` borrows any function or closure taking an
/// `i64`; `dyn` means the exact type is only known at run time.
pub(crate) fn migrate(conn: &mut Connection, mut version: i64, on_version: &dyn Fn(i64)) -> Result<()> {
    while version < crate::SCHEMA_VERSION {
        // Rust note: `TransactionBehavior::Immediate` takes the write lock
        // at once (`BEGIN IMMEDIATE`), so no other connection can write
        // between our reads and our writes.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match version {
            1 => to_2(&tx)?,
            2 => to_3(&tx)?,
            3 => to_4(&tx)?,
            4 => to_5(&tx)?,
            5 => to_6(&tx)?,
            6 => to_7(&tx)?,
            7 => to_8(&tx)?,
            8 => to_9(&tx)?,
            9 => to_10(&tx)?,
            10 => to_11(&tx)?,
            11 => to_12(&tx)?,
            12 => to_13(&tx)?,
            13 => to_14(&tx)?,
            14 => to_15(&tx)?,
            15 => to_16(&tx)?,
            16 => to_17(&tx)?,
            17 => to_18(&tx)?,
            18 => to_19(&tx)?,
            19 => to_20(&tx)?,
            20 => to_21(&tx)?,
            21 => to_22(&tx)?,
            22 => to_23(&tx)?,
            23 => to_24(&tx)?,
            24 => to_25(&tx)?,
            25 => to_26(&tx)?,
            26 => to_27(&tx)?,
            27 => to_28(&tx)?,
            28 => to_29(&tx)?,
            29 => to_30(&tx)?,
            30 => to_31(&tx)?,
            31 => to_32(&tx)?,
            _ => unreachable!("no migration from schema version {version}"),
        }
        version += 1;
        // `PRAGMA user_version` takes no bound parameter: the number is
        // written into the SQL text (an integer of ours, not user input).
        tx.execute_batch(&format!("PRAGMA user_version = {version}"))?;
        tx.commit()?;
        on_version(version);
    }
    Ok(())
}

/// Version 2: indexes for large mailboxes (`modele de donnees.md`,
/// "Index"), the date of last modification of a thread for Everything, and
/// the repair of names and subjects with encoded words glued inside a word
/// (`encoded_words.rs`).
fn to_2(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP INDEX idx_message_thread;
         CREATE INDEX idx_message_thread ON message (thread_id, folder_id, date_received, id);
         CREATE INDEX idx_message_thread_flagged ON message (thread_id) WHERE is_flagged = 1;
         CREATE INDEX idx_message_thread_answered ON message (thread_id) WHERE is_answered = 1;
         CREATE INDEX idx_message_thread_attachments ON message (folder_id, thread_id) WHERE has_attachments = 1;

         ALTER TABLE thread ADD COLUMN date_last_modified INTEGER NOT NULL DEFAULT 0;
         UPDATE thread SET date_last_modified =
             coalesce((SELECT max(date_last_modified) FROM thread_folder WHERE thread_id = thread.id), 0);
         CREATE INDEX idx_thread_received ON thread (date_last_received, id);
         CREATE INDEX idx_thread_account_received ON thread (account_id, date_last_received, id);
         CREATE INDEX idx_thread_modified ON thread (date_last_modified, id);
         CREATE INDEX idx_thread_account_modified ON thread (account_id, date_last_modified, id);",
    )?;
    repair_encoded_words(conn)?;
    fill_empty_address_names(conn)?;
    Ok(())
}

/// Version 3: remote images (`ui.md`, "Images distantes"): the choice to
/// load them for a sender, and the count of tracking pixels removed from a
/// body. Two columns added at the end of their tables, which SQLite does
/// without rewriting them: instant on any mailbox. The bodies themselves
/// are brought up to date by the reinterpretation (`PARSER_VERSION` 8),
/// in the background.
fn to_3(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE address ADD COLUMN remote_images INTEGER NOT NULL DEFAULT 0 CHECK (remote_images IN (0,1));
         ALTER TABLE message_body ADD COLUMN tracking_pixels INTEGER NOT NULL DEFAULT 0;",
    )?;
    Ok(())
}

/// Version 4, two columns of `account`, added at the end of a small table:
/// instant.
/// - `disabled_at`, set when the key of an IMAP account leaves `accounts.toml`
///   (`configuration.md`, section 6: an account missing from the file is
///   disabled, not deleted). Every existing account starts active; the core
///   disables the ones missing from the file when it reads it, right after.
/// - `position`, the display order of the accounts (account picker,
///   sidebar). Existing accounts keep the order they were shown in until
///   now, their creation order: `position = id`.
fn to_4(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE account ADD COLUMN disabled_at INTEGER;
         ALTER TABLE account ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
         UPDATE account SET position = id;",
    )?;
    Ok(())
}

/// Version 5: `draft.after_send` accepts `stay`, the trial option "leave
/// the conversation where it is" of the filing chosen at sending
/// (`reponse.md`, section 8).
///
/// SQLite cannot change a `CHECK` constraint in place: the table is made
/// again, by the procedure of its documentation ("Making Other Kinds Of
/// Table Schema Changes"): a new table, the rows copied, the old one
/// dropped, the new one renamed. `draft` holds a few rows (the replies being
/// written), so this is instant.
///
/// The foreign keys stay on (they cannot be switched off inside a
/// transaction), so dropping `draft` deletes the rows of `draft_attachment`
/// that point to it (`ON DELETE CASCADE`): they are kept aside in a
/// temporary table and put back once the new `draft` has the same ids.
fn to_5(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE draft_new (
             id                  INTEGER PRIMARY KEY,
             account_id          INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             from_addr           TEXT NOT NULL,
             from_name           TEXT,
             recipients          TEXT NOT NULL DEFAULT '[]',
             subject             TEXT NOT NULL DEFAULT '',
             body                TEXT NOT NULL DEFAULT '',
             body_format         TEXT NOT NULL DEFAULT 'text' CHECK (body_format IN ('text','html')),
             reply_to_message_id INTEGER REFERENCES message(id) ON DELETE SET NULL,
             after_send          TEXT CHECK (after_send IN ('archive','waiting','todo','stay')),
             message_id_hdr      TEXT NOT NULL,
             message_id          INTEGER REFERENCES message(id) ON DELETE SET NULL,
             revision            INTEGER NOT NULL DEFAULT 1,
             server_revision     INTEGER,
             state               TEXT NOT NULL DEFAULT 'editing' CHECK (state IN ('editing','sending')),
             date_created        INTEGER NOT NULL DEFAULT (unixepoch()),
             date_modified       INTEGER NOT NULL DEFAULT (unixepoch()),
             created_by          TEXT NOT NULL CHECK (created_by  IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             modified_by         TEXT NOT NULL CHECK (modified_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             UNIQUE (message_id_hdr)
         ) STRICT;
         INSERT INTO draft_new SELECT * FROM draft;
         CREATE TEMP TABLE draft_attachment_kept AS SELECT * FROM draft_attachment;
         DROP TABLE draft;
         ALTER TABLE draft_new RENAME TO draft;
         CREATE INDEX idx_draft_message ON draft (message_id) WHERE message_id IS NOT NULL;
         INSERT INTO draft_attachment SELECT * FROM temp.draft_attachment_kept;
         DROP TABLE temp.draft_attachment_kept;",
    )?;
    Ok(())
}

/// Version 6: `draft.forward_of_message_id`, the mail a forward carries
/// (`reponse.md`, `f`). A column added at the end of a small table:
/// instant. Existing drafts are replies or nothing: NULL.
fn to_6(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE draft ADD COLUMN forward_of_message_id INTEGER REFERENCES message(id) ON DELETE SET NULL;")?;
    Ok(())
}

/// Version 7: `draft.send_account_id`, the account that sends a draft when
/// it is not the draft's own (`reponse.md`, section 4 ter: a reply to a
/// mail of an archive account, or of an account without `[smtp]`, sent
/// from another account). A column added at the end of a small table:
/// instant. Existing drafts are sent by their own account: NULL.
fn to_7(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE draft ADD COLUMN send_account_id INTEGER REFERENCES account(id) ON DELETE SET NULL;")?;
    Ok(())
}

/// Version 8: the virtual folder "All Mail" (`queries.rs`,
/// `list_all_mail`) walks every folder's rows of `thread_folder` in date
/// order at once, newest first, and stops after a page. Without these two
/// indexes it read each folder on its own until a page was found in it: a
/// search found in few folders read them all (160 ms a page instead of 20
/// on 90,000 conversations). Built from `thread_folder`, a row per thread
/// and folder: about a second on a large mailbox.
fn to_8(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX idx_thread_folder_received ON thread_folder (date_last_received DESC, thread_id DESC);
         CREATE INDEX idx_thread_folder_date_modified ON thread_folder (date_last_modified DESC, thread_id DESC);",
    )?;
    Ok(())
}

/// Version 9: the folder of a conversation is a column of `thread`, and the
/// materialized view `thread_folder` goes (`modele de donnees.md`,
/// "`thread`"; `dossiers.md`, "Dossier d'une conversation").
///
/// 1. Five columns added at the end of `thread`: instant, no rewrite.
/// 2. The folder, flags and live counters of every thread, in one
///    set-based statement (`refresh_all_threads_sql`, the rule of
///    `refresh_thread`): a few seconds on 400,000 mails, where thread by
///    thread would take minutes.
/// 3. `thread_folder` dropped, with its indexes.
/// 4. The indexes of the lists created after the values are written: SQLite
///    builds an index faster in one sort than row by row.
fn to_9(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE thread ADD COLUMN folder TEXT CHECK (folder IN ('i','t','w','a','n','p','x','b','s','r','q','d'));
         ALTER TABLE thread ADD COLUMN has_sent INTEGER NOT NULL DEFAULT 0 CHECK (has_sent IN (0,1));
         ALTER TABLE thread ADD COLUMN has_draft INTEGER NOT NULL DEFAULT 0 CHECK (has_draft IN (0,1));
         ALTER TABLE thread ADD COLUMN has_quarantine INTEGER NOT NULL DEFAULT 0 CHECK (has_quarantine IN (0,1));
         ALTER TABLE thread ADD COLUMN has_deleted INTEGER NOT NULL DEFAULT 0 CHECK (has_deleted IN (0,1));",
    )?;
    conn.execute_batch(&crate::refresh_all_threads_sql(false, false))?;
    conn.execute_batch(
        "DROP TABLE thread_folder;

         CREATE INDEX idx_thread_role_received ON thread (folder, date_last_received, id);
         CREATE INDEX idx_thread_role_account_received ON thread (folder, account_id, date_last_received, id);
         CREATE INDEX idx_thread_role_modified ON thread (folder, date_last_modified, id);
         CREATE INDEX idx_thread_role_account_modified ON thread (folder, account_id, date_last_modified, id);

         CREATE INDEX idx_thread_live_received ON thread (date_last_received, id) WHERE folder NOT IN ('d','x','b');
         CREATE INDEX idx_thread_live_account_received ON thread (account_id, date_last_received, id) WHERE folder NOT IN ('d','x','b');
         CREATE INDEX idx_thread_live_modified ON thread (date_last_modified, id) WHERE folder NOT IN ('d','x','b');
         CREATE INDEX idx_thread_live_account_modified ON thread (account_id, date_last_modified, id) WHERE folder NOT IN ('d','x','b');

         CREATE INDEX idx_thread_sent_received ON thread (date_last_received, id) WHERE has_sent = 1;
         CREATE INDEX idx_thread_sent_account_received ON thread (account_id, date_last_received, id) WHERE has_sent = 1;
         CREATE INDEX idx_thread_sent_modified ON thread (date_last_modified, id) WHERE has_sent = 1;
         CREATE INDEX idx_thread_sent_account_modified ON thread (account_id, date_last_modified, id) WHERE has_sent = 1;
         CREATE INDEX idx_thread_draft_received ON thread (date_last_received, id) WHERE has_draft = 1;
         CREATE INDEX idx_thread_draft_account_received ON thread (account_id, date_last_received, id) WHERE has_draft = 1;
         CREATE INDEX idx_thread_draft_modified ON thread (date_last_modified, id) WHERE has_draft = 1;
         CREATE INDEX idx_thread_draft_account_modified ON thread (account_id, date_last_modified, id) WHERE has_draft = 1;
         CREATE INDEX idx_thread_quarantine_received ON thread (date_last_received, id) WHERE has_quarantine = 1;
         CREATE INDEX idx_thread_quarantine_account_received ON thread (account_id, date_last_received, id) WHERE has_quarantine = 1;
         CREATE INDEX idx_thread_quarantine_modified ON thread (date_last_modified, id) WHERE has_quarantine = 1;
         CREATE INDEX idx_thread_quarantine_account_modified ON thread (account_id, date_last_modified, id) WHERE has_quarantine = 1;
         CREATE INDEX idx_thread_deleted_received ON thread (date_last_received, id) WHERE has_deleted = 1;
         CREATE INDEX idx_thread_deleted_account_received ON thread (account_id, date_last_received, id) WHERE has_deleted = 1;
         CREATE INDEX idx_thread_deleted_modified ON thread (date_last_modified, id) WHERE has_deleted = 1;
         CREATE INDEX idx_thread_deleted_account_modified ON thread (account_id, date_last_modified, id) WHERE has_deleted = 1;

         CREATE INDEX idx_message_received ON message (date_received);",
    )?;
    Ok(())
}

/// Version 10: the bodies and the search index move to the second file,
/// `nicemailer_body.db` (`schema_body.sql`; `modele de donnees.md`, "Deux
/// fichiers"), attached as `body` and given its tables before the
/// migrations run (`lib.rs`, `init`).
///
/// - The bodies: copied row by row (`INSERT … SELECT`), about 7 GB on a
///   real mailbox, a matter of seconds since nothing is parsed.
/// - The search index: its five shadow tables are copied as they are. An
///   FTS5 table keeps all its state in them (`_data` the index, `_idx`
///   its segments, `_content` the text, `_docsize` the sizes, `_config` its
///   settings), and the new table was created with the same settings, so
///   the copy is that index, without tokenizing 400,000 mails again.
/// - The old tables and their triggers are dropped; the triggers that tie
///   the two files are now TEMP (`lib.rs`, `TEMP_TRIGGERS`).
///
/// The rows of the new file are deleted first: if a previous attempt
/// committed the body file but not the main one (two files commit
/// separately), the migration runs again from the start without
/// duplicates. The main file is vacuumed afterwards, outside the
/// transaction (`lib.rs`).
fn to_10(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM body.message_body;
         INSERT INTO body.message_body
                (message_id, text_plain, html_sanitized, has_remote_content, parser_version, date_fetched, tracking_pixels)
         SELECT message_id, text_plain, html_sanitized, has_remote_content, parser_version, date_fetched, tracking_pixels
           FROM main.message_body;

         DELETE FROM body.message_fts_data;
         DELETE FROM body.message_fts_idx;
         DELETE FROM body.message_fts_content;
         DELETE FROM body.message_fts_docsize;
         DELETE FROM body.message_fts_config;
         INSERT INTO body.message_fts_data SELECT * FROM main.message_fts_data;
         INSERT INTO body.message_fts_idx SELECT * FROM main.message_fts_idx;
         INSERT INTO body.message_fts_content SELECT * FROM main.message_fts_content;
         INSERT INTO body.message_fts_docsize SELECT * FROM main.message_fts_docsize;
         INSERT INTO body.message_fts_config SELECT * FROM main.message_fts_config;

         DROP TRIGGER main.message_fts_au;
         DROP TRIGGER main.message_fts_ad;
         DROP TRIGGER main.message_body_fts_au;
         DROP TABLE main.message_fts;
         DROP TABLE main.message_body;",
    )?;
    Ok(())
}

/// Version 11: the partial indexes of the virtual folder Work (Inbox, Todo
/// and Waiting together, `ui.md`, "Dossiers virtuels"). They hold only the
/// conversations to deal with: instant.
fn to_11(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX idx_thread_work_received ON thread (date_last_received, id) WHERE folder IN ('i','t','w');
         CREATE INDEX idx_thread_work_account_received ON thread (account_id, date_last_received, id) WHERE folder IN ('i','t','w');
         CREATE INDEX idx_thread_work_modified ON thread (date_last_modified, id) WHERE folder IN ('i','t','w');
         CREATE INDEX idx_thread_work_account_modified ON thread (account_id, date_last_modified, id) WHERE folder IN ('i','t','w');",
    )?;
    Ok(())
}

/// Version 12: people and robots (`expediteurs.md`). Columns added at the
/// end of `address`, `message` and `thread`, which SQLite does without
/// rewriting the tables, and the partial index of the mails whose clues are
/// still to read (all of them at first).
///
/// `address.written_to` is filled here, in one statement over the mails of
/// Sent (a few thousand rows of `message_address`). The rest needs the
/// headers of every stored mail, read from the raw files: that is the
/// catch-up done in the background (`senders.rs`), so the app opens
/// at once.
fn to_12(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE address ADD COLUMN sender_kind TEXT CHECK (sender_kind IN ('person','robot'));
         ALTER TABLE address ADD COLUMN sender_kind_user TEXT CHECK (sender_kind_user IN ('person','robot'));
         ALTER TABLE address ADD COLUMN date_sender_kind_modified INTEGER;
         ALTER TABLE address ADD COLUMN written_to INTEGER NOT NULL DEFAULT 0 CHECK (written_to IN (0,1));
         ALTER TABLE address ADD COLUMN sender_count INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE address ADD COLUMN sender_bulk INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE address ADD COLUMN sender_list INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE address ADD COLUMN sender_human INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE address ADD COLUMN sender_client INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE message ADD COLUMN sender_signals INTEGER;
         ALTER TABLE message ADD COLUMN sender_kind TEXT CHECK (sender_kind IN ('person','robot'));
         ALTER TABLE thread ADD COLUMN has_person INTEGER NOT NULL DEFAULT 0 CHECK (has_person IN (0,1));
         CREATE INDEX idx_message_sender_pending ON message (id) WHERE sender_signals IS NULL;
         UPDATE address SET written_to = 1 WHERE id IN (
             SELECT ma.address_id FROM message_address ma
               JOIN message m ON m.id = ma.message_id
               JOIN folder f ON f.id = m.folder_id
              WHERE f.role = 'sent' AND ma.role IN ('to', 'cc', 'bcc'));",
    )?;
    Ok(())
}

/// Version 13: the AI assistance (`ia.md`, section 9). Two new tables and
/// their indexes, empty: instant. Nothing to fill, since no run happened
/// before.
fn to_13(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE ai_run (
             id             INTEGER PRIMARY KEY,
             date_created   INTEGER NOT NULL DEFAULT (unixepoch()),
             created_by     TEXT NOT NULL CHECK (created_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             prompt_id      TEXT NOT NULL,
             variant        TEXT,
             prompt_source  TEXT NOT NULL CHECK (prompt_source IN ('builtin','user')),
             prompt_hash    BLOB NOT NULL,
             provider       TEXT NOT NULL,
             model          TEXT NOT NULL,
             scope          TEXT NOT NULL CHECK (scope IN ('draft','message','thread','selection','attachment')),
             target         TEXT NOT NULL,
             lang           TEXT NOT NULL,
             input          TEXT,
             output         TEXT,
             state          TEXT NOT NULL CHECK (state IN ('running','done','failed','cancelled')),
             error          TEXT,
             decision       TEXT CHECK (decision IN ('accepted','rejected','partial')),
             date_decided   INTEGER,
             input_tokens   INTEGER,
             output_tokens  INTEGER,
             cost_usd       REAL,
             billed         INTEGER NOT NULL CHECK (billed IN (0,1)),
             duration_ms    INTEGER,
             date_purged    INTEGER
         ) STRICT;
         
         CREATE INDEX idx_ai_run_date ON ai_run (date_created);
         CREATE INDEX idx_ai_run_prompt ON ai_run (prompt_id, prompt_hash);
         CREATE INDEX idx_ai_run_unpurged ON ai_run (date_created) WHERE date_purged IS NULL;
         CREATE INDEX idx_ai_run_running ON ai_run (id) WHERE state = 'running';
         
         CREATE TABLE ai_suggestion (
             run_id         INTEGER NOT NULL REFERENCES ai_run(id) ON DELETE CASCADE,
             thread_id      INTEGER NOT NULL REFERENCES thread(id) ON DELETE CASCADE,
             target         TEXT NOT NULL,
             reason         TEXT NOT NULL,
             decision       TEXT CHECK (decision IN ('accepted','other','dismissed')),
             PRIMARY KEY (run_id, thread_id)
         ) STRICT;
         
         CREATE INDEX idx_ai_suggestion_thread ON ai_suggestion (thread_id);",
    )?;
    Ok(())
}

/// Version 14: `idx_message_reply`, the replies (`In-Reply-To` set) by
/// folder and thread. The "answered" attribute reads from it the threads
/// holding a reply of the user in Sent (`ui.md`, "Sélecteur
/// d'attributs"), in about 1 ms on 400,000 mails, where `idx_message_list`
/// read each mail of Sent from the table (28 ms). 1.6 MB for 116,000
/// replies; built in 0.1 s.
fn to_14(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE INDEX idx_message_reply ON message (folder_id, thread_id) WHERE in_reply_to IS NOT NULL;")?;
    Ok(())
}

/// Version 15: `message.link_key`, the key of the link to a mail
/// (`modele de donnees.md`, `link_key`; `link_key.rs`), the same on every
/// Mac that has the mail, where `message.id` belongs to one database. The
/// column is added at the end of the table (instant), then computed for
/// the mail already stored: SQLite has no SHA-256, so the rows are read
/// and updated from Rust. Every row is rewritten: about 10 s for 275,000
/// mails, once, under the progress of the migration. The index is built
/// last, on the filled column.
fn to_15(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE message ADD COLUMN link_key INTEGER;")?;
    crate::link_key::fill_missing(conn)?;
    conn.execute_batch("CREATE INDEX idx_message_link ON message (link_key) WHERE link_key IS NOT NULL;")?;
    Ok(())
}

/// Version 16: what each server taught of the pace of its logins
/// (`docs/sync.md`, "Pace of the connections"): the limit per hour, the
/// last block, the pause after it, the last login that worked. Four
/// columns added at the end of a small table, empty: instant.
fn to_16(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE account ADD COLUMN login_limit INTEGER;
         ALTER TABLE account ADD COLUMN login_blocked_at INTEGER;
         ALTER TABLE account ADD COLUMN login_pause_until INTEGER;
         ALTER TABLE account ADD COLUMN login_ok_at INTEGER;",
    )?;
    Ok(())
}

/// Version 17: the Files screen (`specifications/fichiers.md`, section 9):
/// `attachment.kind` (the category, from the MIME type and the name) and
/// `attachment.name_norm` (the name without case or accents, for the `/`
/// filter and the name sort), with the indexes the paginated query walks.
///
/// `kind` and `name_norm` are computed here in Rust because the accent
/// folding is not a SQL function (`nm_api::fold_name`). The indexes are
/// created after the values are written: one sort of the finished column
/// rather than an index updated row by row.
///
/// The duplicates (`fichiers.md`, section 3) are not stored: whether a file
/// is a repeat depends on what is listed (an older occurrence outside the
/// perimeter does not hide it), so `list_attachments` decides it, through
/// `idx_attachment_file` (`attachment_list.rs`, `first_occurrence_sql`).
fn to_17(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE attachment ADD COLUMN kind TEXT NOT NULL DEFAULT 'file'
             CHECK (kind IN ('image','pdf','text','spreadsheet','presentation','archive',
                             'audio','video','code','calendar','contact','mail','file'));
         ALTER TABLE attachment ADD COLUMN name_norm TEXT NOT NULL DEFAULT '';",
    )?;
    // The category and the normalized name of the rows already there.
    let rows: Vec<(i64, Option<String>, String)> = conn
        .prepare("SELECT id, filename, mime_type FROM attachment")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut update = conn.prepare("UPDATE attachment SET kind = ?2, name_norm = ?3 WHERE id = ?1")?;
    for (id, filename, mime_type) in rows {
        let kind = nm_api::AttachmentKind::of(&mime_type, filename.as_deref());
        let norm = nm_api::fold_name(filename.as_deref().unwrap_or(""));
        update.execute(params![id, kind.as_str(), norm])?;
    }
    // The size sort walks `idx_attachment_size` on the column itself
    // (`attachment_list.rs`, `sort_sql`): no row without a size. Ingestion
    // always writes it; only rows of very old cores may lack it.
    conn.execute_batch(
        "UPDATE attachment SET size = 0 WHERE size IS NULL;
         CREATE INDEX idx_attachment_kind ON attachment (kind, id);
         CREATE INDEX idx_attachment_size ON attachment (size, id);
         CREATE INDEX idx_attachment_name ON attachment (name_norm, id);
         CREATE INDEX idx_attachment_file ON attachment (size, mime_type, filename);",
    )?;
    Ok(())
}

/// Version 18: `attachment.name_norm` folded again. Until this version
/// `nm_api::fold_name` kept two kinds of accents, which the `/` filter of
/// the Files screen then could not find:
/// - decomposed accents (Unicode NFD: `e` then U+0301, as the Finder of
///   macOS writes file names): "signé" was found neither with `/signe` nor
///   with `/signé`;
/// - the accents of uppercase letters ("SIGNÉ" folded to "signé").
///
/// Every name is folded again in Rust (`fold_name` is not a SQL function),
/// but only the rows whose folded name changes are written: 2,076 out of
/// 164,740 on a real mailbox, so `idx_attachment_name` is barely touched.
fn to_18(conn: &Connection) -> Result<()> {
    let rows: Vec<(i64, Option<String>, String)> = conn
        .prepare("SELECT id, filename, name_norm FROM attachment")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut update = conn.prepare("UPDATE attachment SET name_norm = ?2 WHERE id = ?1")?;
    for (id, filename, old) in rows {
        let norm = nm_api::fold_name(filename.as_deref().unwrap_or(""));
        if norm != old {
            update.execute(params![id, norm])?;
        }
    }
    Ok(())
}

/// Version 19: the Last word attributes (`ui.md`, "Dernier mot").
/// `own_address`, the mailbox's addresses — those of the archive accounts,
/// which the database holds (`account.address`), written here; those of
/// `accounts.toml`, which only the core reads, written at its start
/// (`Store::set_own_addresses`) — and `thread.last_is_mine`, the user
/// wrote the latest mail, computed for every thread in one set-based
/// statement (`last_word_sql`). The core's start then adds the addresses
/// of the file and computes the column again if they change it.
fn to_19(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE own_address (addr TEXT PRIMARY KEY COLLATE NOCASE) STRICT, WITHOUT ROWID;
         INSERT OR IGNORE INTO own_address (addr)
             SELECT lower(trim(address)) FROM account WHERE address IS NOT NULL AND trim(address) <> '';
         ALTER TABLE thread ADD COLUMN last_is_mine INTEGER NOT NULL DEFAULT 0 CHECK (last_is_mine IN (0,1));",
    )?;
    conn.execute_batch(&crate::last_word_sql())?;
    Ok(())
}

/// Version 20: the private title of a thread (`ui.md`, "Titre privé d'une
/// conversation"). Two nullable columns added at the end of `thread`
/// (`ALTER TABLE ADD COLUMN` writes no row: instant on any mailbox) and
/// the partial index of the threads that have one, empty at this point.
fn to_20(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE thread ADD COLUMN custom_subject TEXT;
         ALTER TABLE thread ADD COLUMN custom_subject_norm TEXT
             CHECK ((custom_subject IS NULL) = (custom_subject_norm IS NULL));
         CREATE INDEX idx_thread_custom_subject ON thread (custom_subject_norm)
             WHERE custom_subject_norm IS NOT NULL;",
    )?;
    Ok(())
}

/// Version 21: `attachment.kind` computed again. Until this version
/// `AttachmentKind::of` knew no extension for word-processor documents,
/// images, sounds and videos: such a file sent as
/// `application/octet-stream` (often a `.docx`) was a plain "file", and the
/// Files screen's Type… filter did not find it; an HTML file was code by
/// its extension but text by its MIME type. Only the rows whose category
/// changes are written, as in version 18, so `idx_attachment_kind` is
/// barely touched.
fn to_21(conn: &Connection) -> Result<()> {
    let rows: Vec<(i64, Option<String>, String, String)> = conn
        .prepare("SELECT id, filename, mime_type, kind FROM attachment")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut update = conn.prepare("UPDATE attachment SET kind = ?2 WHERE id = ?1")?;
    for (id, filename, mime_type, old) in rows {
        let kind = nm_api::AttachmentKind::of(&mime_type, filename.as_deref()).as_str();
        if kind != old {
            update.execute(params![id, kind])?;
        }
    }
    Ok(())
}

/// Version 22: remembers whether an account's Sent correspondents have
/// already been accepted into the Inbox (`import-initial.md`, section 4),
/// so Settings only offers the one-time action when it has not run yet.
/// One column at the end of `account` (a handful of rows): instant.
fn to_22(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE account ADD COLUMN correspondents_accepted INTEGER NOT NULL DEFAULT 0 CHECK (correspondents_accepted IN (0,1));",
    )?;
    Ok(())
}

/// Version 23:
/// - `message_keyword.keyword` uses `COLLATE NOCASE`, matching `tag.keyword`
///   and RFC 3501 case-insensitive keywords, so every tag filter, count and
///   deletion agrees regardless of server casing. Existing case-differing
///   duplicates are collapsed via `INSERT OR IGNORE`.
/// - Partial and composite indexes for large mailboxes:
///   `idx_message_from_date` (latest sender bodies for signature folding),
///   `idx_message_body_pending` (missing body queue and sync status),
///   `idx_pending_action_active` (active send/outgoing lookups), and
///   `idx_ai_suggestion_pending` (pending AI suggestions per thread).
fn to_23(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE message_keyword_new (
             message_id  INTEGER NOT NULL REFERENCES message(id) ON DELETE CASCADE,
             keyword     TEXT NOT NULL COLLATE NOCASE,
             PRIMARY KEY (message_id, keyword)
         ) STRICT, WITHOUT ROWID;
         INSERT OR IGNORE INTO message_keyword_new (message_id, keyword)
             SELECT message_id, keyword FROM message_keyword;
         DROP TABLE message_keyword;
         ALTER TABLE message_keyword_new RENAME TO message_keyword;
         CREATE INDEX idx_message_keyword_kw ON message_keyword (keyword, message_id);

         CREATE INDEX IF NOT EXISTS idx_message_from_date
             ON message (from_address_id, date_received) WHERE from_address_id IS NOT NULL;
         CREATE INDEX IF NOT EXISTS idx_message_body_pending
             ON message (account_id, folder_id, date_received) WHERE body_state = 0;
         CREATE INDEX IF NOT EXISTS idx_pending_action_active
             ON pending_action (kind, id) WHERE state IN ('queued','running');
         CREATE INDEX IF NOT EXISTS idx_ai_suggestion_pending
             ON ai_suggestion (thread_id, run_id) WHERE decision IS NULL;",
    )?;
    Ok(())
}

/// Version 24: `draft.id` becomes `AUTOINCREMENT`, so that the id of a
/// draft that left (sent, abandoned, deleted elsewhere) is never given to a
/// new one.
///
/// Without it, SQLite gives a new row the largest id plus one: when the
/// latest draft goes, the next one takes its id. The actions of the spool
/// find their draft by the `draft_id` of their payload (`append_draft`,
/// `send`, `delete`), and the app keeps the id of the draft it shows: an
/// action of the draft that left could then act on the new one, for
/// instance record as copied to the server a revision it never sent.
///
/// SQLite cannot add `AUTOINCREMENT` to a table: it is made again, as in
/// version 5, its attachments kept aside since dropping `draft` deletes
/// them (`ON DELETE CASCADE`). The ids of the rows do not change.
///
/// SQLite keeps the largest id ever given in `sqlite_sequence`. Copying the
/// rows sets it to the largest id there now, but a draft that already left
/// may have had a larger one, still named by an action: the counter starts
/// above every `draft_id` of `pending_action` too.
///
/// Rust note: `conn.execute_batch` runs several statements separated by
/// `;`, without parameters: everything here is fixed SQL.
fn to_24(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE draft_new (
             id                  INTEGER PRIMARY KEY AUTOINCREMENT,
             account_id          INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             from_addr           TEXT NOT NULL,
             from_name           TEXT,
             recipients          TEXT NOT NULL DEFAULT '[]',
             subject             TEXT NOT NULL DEFAULT '',
             body                TEXT NOT NULL DEFAULT '',
             body_format         TEXT NOT NULL DEFAULT 'text' CHECK (body_format IN ('text','html')),
             reply_to_message_id INTEGER REFERENCES message(id) ON DELETE SET NULL,
             after_send          TEXT CHECK (after_send IN ('archive','waiting','todo','stay')),
             message_id_hdr      TEXT NOT NULL,
             message_id          INTEGER REFERENCES message(id) ON DELETE SET NULL,
             revision            INTEGER NOT NULL DEFAULT 1,
             server_revision     INTEGER,
             state               TEXT NOT NULL DEFAULT 'editing' CHECK (state IN ('editing','sending')),
             date_created        INTEGER NOT NULL DEFAULT (unixepoch()),
             date_modified       INTEGER NOT NULL DEFAULT (unixepoch()),
             created_by          TEXT NOT NULL CHECK (created_by  IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             modified_by         TEXT NOT NULL CHECK (modified_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             forward_of_message_id INTEGER REFERENCES message(id) ON DELETE SET NULL,
             send_account_id     INTEGER REFERENCES account(id) ON DELETE SET NULL,
             UNIQUE (message_id_hdr)
         ) STRICT;
         INSERT INTO draft_new (id, account_id, from_addr, from_name, recipients, subject, body, body_format,
                                reply_to_message_id, after_send, message_id_hdr, message_id, revision, server_revision,
                                state, date_created, date_modified, created_by, modified_by, forward_of_message_id,
                                send_account_id)
             SELECT id, account_id, from_addr, from_name, recipients, subject, body, body_format,
                    reply_to_message_id, after_send, message_id_hdr, message_id, revision, server_revision,
                    state, date_created, date_modified, created_by, modified_by, forward_of_message_id,
                    send_account_id
               FROM draft;
         CREATE TEMP TABLE draft_attachment_kept AS SELECT * FROM draft_attachment;
         DROP TABLE draft;
         ALTER TABLE draft_new RENAME TO draft;
         CREATE INDEX idx_draft_message ON draft (message_id) WHERE message_id IS NOT NULL;
         INSERT INTO draft_attachment SELECT * FROM temp.draft_attachment_kept;
         DROP TABLE temp.draft_attachment_kept;
         DELETE FROM sqlite_sequence WHERE name = 'draft';
         INSERT INTO sqlite_sequence (name, seq)
             SELECT 'draft', max(coalesce((SELECT max(id) FROM draft), 0),
                                 coalesce((SELECT max(json_extract(payload, '$.draft_id')) FROM pending_action
                                            WHERE json_valid(payload)), 0));",
    )?;
    Ok(())
}

/// Version 25: what the configuration sync between Macs needs from the
/// local data (`synchronisation-configuration.md`, section 5, and
/// "Titres de conversation"):
///
/// - the private title of a thread gets its key (the Message-ID of its
///   first mail that has one) and its date (that of its last
///   `rename_thread` line, or now);
/// - an automatic decision (a correspondent given `inbox`) is dated 0, so
///   that any decision of the user, here or on another Mac, wins over it;
/// - a role proposed at the discovery of a folder is dated 0 for the same
///   reason.
///
/// Only the rows concerned are read: the titled threads (a few dozen), and
/// the journal lines of addresses and folders, through
/// `idx_audit_log_entity`.
fn to_25(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE thread ADD COLUMN custom_subject_key TEXT;
         ALTER TABLE thread ADD COLUMN date_custom_subject_modified INTEGER;
         UPDATE thread SET
             custom_subject_key = (SELECT m.message_id_hdr FROM message m
                                    WHERE m.thread_id = thread.id AND m.message_id_hdr IS NOT NULL
                                    ORDER BY m.date_received, m.id LIMIT 1),
             date_custom_subject_modified = coalesce(
                 (SELECT max(a.date_created) FROM message m
                    JOIN audit_log a ON a.entity = 'message' AND a.entity_id = m.id AND a.action = 'rename_thread'
                   WHERE m.thread_id = thread.id),
                 unixepoch())
          WHERE custom_subject IS NOT NULL;
         UPDATE address SET date_screening_modified = 0
          WHERE screening_target IS NOT NULL
            AND id IN (SELECT a.entity_id FROM audit_log a
                        WHERE a.entity = 'address' AND a.action = 'screening'
                          AND json_extract(a.detail, '$.reason') IN ('sent_to', 'sent_correspondent')
                          AND a.id = (SELECT max(b.id) FROM audit_log b
                                       WHERE b.entity = 'address' AND b.entity_id = a.entity_id
                                         AND b.action = 'screening'));
         UPDATE folder SET date_role_modified = 0
          WHERE role IS NOT NULL
            AND id IN (SELECT a.entity_id FROM audit_log a
                        WHERE a.entity = 'folder' AND a.action = 'role'
                          AND json_extract(a.detail, '$.reason') = 'proposed'
                          AND a.id = (SELECT max(b.id) FROM audit_log b
                                       WHERE b.entity = 'folder' AND b.entity_id = a.entity_id
                                         AND b.action = 'role'));",
    )?;
    Ok(())
}

/// Version 26: the configuration sync between Macs
/// (`synchronisation-configuration.md`, section 11): the source of a
/// conversation title, the author of a received change in the audit log,
/// and the tables of the sync. No row is written: the sync starts off.
///
/// The triggers that fill the outbox are created by `to_32`, which changed
/// them: their text is that of `schema.sql`, it reads tables this version
/// does not have, and SQLite refuses to rename a table (`to_27`) while a
/// trigger names a missing one.
fn to_26(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE thread ADD COLUMN custom_subject_by TEXT
             CHECK (custom_subject_by IN ('core','app','cli','tui','web','mcp','config_sync','imap'));
         UPDATE thread SET custom_subject_by = 'app'
          WHERE custom_subject_key IS NOT NULL AND custom_subject_by IS NULL;
         ALTER TABLE audit_log ADD COLUMN author TEXT;
         CREATE INDEX idx_thread_custom_subject_key ON thread (account_id, custom_subject_key)
             WHERE custom_subject_key IS NOT NULL;
         CREATE TABLE config_sync_state (
             account_id    INTEGER PRIMARY KEY REFERENCES account(id) ON DELETE CASCADE,
             uidvalidity   INTEGER,
             applied       TEXT NOT NULL DEFAULT '[]',
             status        TEXT,
             problem       TEXT,
             cleared_roles TEXT NOT NULL DEFAULT '{}'
         ) STRICT;
         CREATE TABLE config_sync_outbox (
             account_id    INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             section       TEXT NOT NULL,
             entry_key     TEXT NOT NULL,
             attribute     TEXT NOT NULL,
             date_modified INTEGER NOT NULL,
             modified_by   TEXT NOT NULL,
             PRIMARY KEY (account_id, section, entry_key, attribute)
         ) STRICT, WITHOUT ROWID;
         CREATE TABLE config_sync_pending (
             account_id  INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             section     TEXT NOT NULL,
             entry_key   TEXT NOT NULL,
             entry       TEXT NOT NULL,
             PRIMARY KEY (account_id, section, entry_key)
         ) STRICT, WITHOUT ROWID;
         CREATE TABLE sync_author (
             account_id       INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             name             TEXT NOT NULL,
             date_first_seen  INTEGER NOT NULL,
             date_refused     INTEGER,
             PRIMARY KEY (account_id, name)
         ) STRICT, WITHOUT ROWID;",
    )?;
    Ok(())
}

/// Version 27: `audit_log.entity` accepts `draft`, for the lines of the
/// drafts of an AI agent (`tracabilite.md`, section 5; `mcp.md`, section
/// 12: every change made by the agent is in the history).
///
/// The `CHECK` cannot change in place: the table is made again (see
/// `to_5`), its rows copied with their ids, which the undo tokens name
/// (`screening::undo_token`), and with the `author` column added in version
/// 26 for synced configuration changes. No table points to `audit_log`. The
/// log holds a few MB a year (`tracabilite.md`, "Volume et purge"): a copy
/// of one table, measured in the table of `docs/migrations.md`.
fn to_27(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE audit_log_new (
             id           INTEGER PRIMARY KEY,
             date_created INTEGER NOT NULL DEFAULT (unixepoch()),
             created_by   TEXT NOT NULL CHECK (created_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             entity       TEXT NOT NULL CHECK (entity IN
                          ('account','folder','address','domain','contact_group','tag','message','config','draft')),
             entity_id    INTEGER NOT NULL,
             action       TEXT NOT NULL,
             detail       TEXT,
             author       TEXT
         ) STRICT;
         INSERT INTO audit_log_new (id, date_created, created_by, entity, entity_id, action, detail, author)
             SELECT id, date_created, created_by, entity, entity_id, action, detail, author FROM audit_log;
         DROP TABLE audit_log;
         ALTER TABLE audit_log_new RENAME TO audit_log;
         CREATE INDEX idx_audit_log_entity ON audit_log (entity, entity_id, date_created);
         CREATE INDEX idx_audit_log_date   ON audit_log (date_created);",
    )?;
    Ok(())
}

/// Version 28: the confirmed sending of an AI agent (`mcp.md`, sections 6
/// and 17):
///
/// - `draft.state` accepts `awaiting_confirmation`. The `CHECK` cannot
///   change in place: `draft` is made again as in `to_24`, its attachments
///   kept aside, and its `AUTOINCREMENT` counter kept as it was (it may be
///   above every id left: a draft that left is still named by the spool);
/// - `draft_attachment.origin_path`, the path a file was attached from,
///   shown by the confirmation;
/// - the table `send_request` and its two indexes.
///
/// Written so that it also runs on a database whose tables already have
/// these (the migration tests build an older version from the latest
/// schema): `IF NOT EXISTS`, and the column added only when missing.
///
/// This step was changed after development builds had run it (`action_id`,
/// and the states `delivered` and `cancelled` of `send_request`): a
/// database that went through its first version lacks them, and `to_29`
/// repairs it.
fn to_28(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TEMP TABLE draft_seq_kept AS SELECT seq FROM sqlite_sequence WHERE name = 'draft';
         CREATE TABLE draft_new (
             id                  INTEGER PRIMARY KEY AUTOINCREMENT,
             account_id          INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             from_addr           TEXT NOT NULL,
             from_name           TEXT,
             recipients          TEXT NOT NULL DEFAULT '[]',
             subject             TEXT NOT NULL DEFAULT '',
             body                TEXT NOT NULL DEFAULT '',
             body_format         TEXT NOT NULL DEFAULT 'text' CHECK (body_format IN ('text','html')),
             reply_to_message_id INTEGER REFERENCES message(id) ON DELETE SET NULL,
             after_send          TEXT CHECK (after_send IN ('archive','waiting','todo','stay')),
             message_id_hdr      TEXT NOT NULL,
             message_id          INTEGER REFERENCES message(id) ON DELETE SET NULL,
             revision            INTEGER NOT NULL DEFAULT 1,
             server_revision     INTEGER,
             state               TEXT NOT NULL DEFAULT 'editing' CHECK (state IN ('editing','sending','awaiting_confirmation')),
             date_created        INTEGER NOT NULL DEFAULT (unixepoch()),
             date_modified       INTEGER NOT NULL DEFAULT (unixepoch()),
             created_by          TEXT NOT NULL CHECK (created_by  IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             modified_by         TEXT NOT NULL CHECK (modified_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             forward_of_message_id INTEGER REFERENCES message(id) ON DELETE SET NULL,
             send_account_id     INTEGER REFERENCES account(id) ON DELETE SET NULL,
             UNIQUE (message_id_hdr)
         ) STRICT;
         INSERT INTO draft_new (id, account_id, from_addr, from_name, recipients, subject, body, body_format,
                                reply_to_message_id, after_send, message_id_hdr, message_id, revision, server_revision,
                                state, date_created, date_modified, created_by, modified_by, forward_of_message_id,
                                send_account_id)
             SELECT id, account_id, from_addr, from_name, recipients, subject, body, body_format,
                    reply_to_message_id, after_send, message_id_hdr, message_id, revision, server_revision,
                    state, date_created, date_modified, created_by, modified_by, forward_of_message_id,
                    send_account_id
               FROM draft;
         CREATE TEMP TABLE draft_attachment_kept AS SELECT * FROM draft_attachment;
         DROP TABLE draft;
         ALTER TABLE draft_new RENAME TO draft;
         CREATE INDEX idx_draft_message ON draft (message_id) WHERE message_id IS NOT NULL;
         DELETE FROM sqlite_sequence WHERE name = 'draft';
         INSERT INTO sqlite_sequence (name, seq)
             SELECT 'draft', max(coalesce((SELECT max(id) FROM draft), 0),
                                 coalesce((SELECT max(seq) FROM temp.draft_seq_kept), 0));
         DROP TABLE temp.draft_seq_kept;",
    )?;
    let has_origin: bool =
        conn.query_row("SELECT EXISTS (SELECT 1 FROM pragma_table_info('draft_attachment') WHERE name = 'origin_path')", [], |r| r.get(0))?;
    if !has_origin {
        conn.execute_batch("ALTER TABLE draft_attachment ADD COLUMN origin_path TEXT;")?;
    }
    // The attachments back, by their columns: keep `origin_path` when the
    // table already carried it, otherwise leave it NULL.
    if has_origin {
        conn.execute_batch(
            "INSERT INTO draft_attachment (id, draft_id, hash, filename, mime_type, position, content_id, is_inline, origin_path)
                 SELECT id, draft_id, hash, filename, mime_type, position, content_id, is_inline, origin_path FROM temp.draft_attachment_kept;",
        )?;
    } else {
        conn.execute_batch(
            "INSERT INTO draft_attachment (id, draft_id, hash, filename, mime_type, position, content_id, is_inline)
                 SELECT id, draft_id, hash, filename, mime_type, position, content_id, is_inline FROM temp.draft_attachment_kept;",
        )?;
    }
    conn.execute_batch(
        "DROP TABLE temp.draft_attachment_kept;
         CREATE TABLE IF NOT EXISTS send_request (
             id              INTEGER PRIMARY KEY AUTOINCREMENT,
             draft_id        INTEGER NOT NULL,
             revision        INTEGER NOT NULL,
             after_send      TEXT CHECK (after_send IN ('archive','waiting','todo','stay')),
             state           TEXT NOT NULL DEFAULT 'pending'
                             CHECK (state IN ('pending','accepted','delivered','refused','expired','failed','cancelled')),
             action_id       INTEGER,
             reason          TEXT,
             date_created    INTEGER NOT NULL DEFAULT (unixepoch()),
             date_expires    INTEGER NOT NULL,
             date_decided    INTEGER,
             created_by      TEXT NOT NULL CHECK (created_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             decided_by      TEXT CHECK (decided_by IN ('core','app','cli','tui','web','mcp','config_sync','imap'))
         ) STRICT;
         CREATE INDEX IF NOT EXISTS idx_send_request_pending ON send_request (date_expires) WHERE state = 'pending';
         CREATE INDEX IF NOT EXISTS idx_send_request_draft   ON send_request (draft_id);
         CREATE INDEX IF NOT EXISTS idx_send_request_action  ON send_request (action_id) WHERE action_id IS NOT NULL;",
    )?;
    Ok(())
}

/// Version 29: `send_request` as the code reads it, on every database.
///
/// `to_28` was changed after development builds had run it (commit
/// `54358bb`, never in a tagged release): its first version created
/// `send_request` without `action_id` and without the states `delivered`
/// and `cancelled`. A database migrated by that version stayed at 28 with
/// the old table, and the `CREATE TABLE IF NOT EXISTS` of the new `to_28`
/// never ran on it. Every accepted mail then failed to be recorded
/// (`send_accepted` marks the agent's request `delivered` by its
/// `action_id`): the SMTP server had the mail, the draft stayed `sending`,
/// and the action was tried again.
///
/// The table is made again in its final form, whatever shape it has (the
/// `CHECK` cannot change in place), rows and `AUTOINCREMENT` counter kept,
/// as `to_28` does for `draft`: an agent may still ask about a request by
/// its id, and a new request must never take it. An `accepted` row without
/// `action_id` gets the latest `send` action of its draft (draft ids are
/// never given twice, version 24); one whose action is gone stays NULL,
/// and `send_request_view` then reads the draft's presence.
///
/// Rust note: `query_row(..)?` returns early with the error (`?`) when the
/// query fails; `r.get(0)` reads the first column, typed by the binding.
fn to_29(conn: &Connection) -> Result<()> {
    let has_action: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('send_request') WHERE name = 'action_id')",
        [],
        |r| r.get(0),
    )?;
    // The old table has no `action_id`: the copy writes NULL in its place.
    let action = if has_action { "action_id" } else { "NULL" };
    conn.execute_batch(&format!(
        "CREATE TEMP TABLE send_request_seq_kept AS SELECT seq FROM sqlite_sequence WHERE name = 'send_request';
         CREATE TABLE send_request_new (
             id              INTEGER PRIMARY KEY AUTOINCREMENT,
             draft_id        INTEGER NOT NULL,
             revision        INTEGER NOT NULL,
             after_send      TEXT CHECK (after_send IN ('archive','waiting','todo','stay')),
             state           TEXT NOT NULL DEFAULT 'pending'
                             CHECK (state IN ('pending','accepted','delivered','refused','expired','failed','cancelled')),
             action_id       INTEGER,
             reason          TEXT,
             date_created    INTEGER NOT NULL DEFAULT (unixepoch()),
             date_expires    INTEGER NOT NULL,
             date_decided    INTEGER,
             created_by      TEXT NOT NULL CHECK (created_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
             decided_by      TEXT CHECK (decided_by IN ('core','app','cli','tui','web','mcp','config_sync','imap'))
         ) STRICT;
         INSERT INTO send_request_new (id, draft_id, revision, after_send, state, action_id, reason,
                                       date_created, date_expires, date_decided, created_by, decided_by)
             SELECT id, draft_id, revision, after_send, state, {action}, reason,
                    date_created, date_expires, date_decided, created_by, decided_by
               FROM send_request;
         DROP TABLE send_request;
         ALTER TABLE send_request_new RENAME TO send_request;
         CREATE INDEX idx_send_request_pending ON send_request (date_expires) WHERE state = 'pending';
         CREATE INDEX idx_send_request_draft   ON send_request (draft_id);
         CREATE INDEX idx_send_request_action  ON send_request (action_id) WHERE action_id IS NOT NULL;
         DELETE FROM sqlite_sequence WHERE name = 'send_request';
         INSERT INTO sqlite_sequence (name, seq)
             SELECT 'send_request', max(coalesce((SELECT max(id) FROM send_request), 0),
                                        coalesce((SELECT max(seq) FROM temp.send_request_seq_kept), 0));
         DROP TABLE temp.send_request_seq_kept;
         UPDATE send_request
            SET action_id = (SELECT max(a.id) FROM pending_action a
                              WHERE a.kind = 'send' AND json_extract(a.payload, '$.draft_id') = send_request.draft_id)
          WHERE state = 'accepted' AND action_id IS NULL;"
    ))?;
    Ok(())
}

/// The `CREATE TRIGGER config_sync_…` statements of `schema.sql`, taken
/// from its text rather than copied here: the triggers are long, and two
/// copies would drift apart. A later version that changes them drops them
/// and creates them again from the same text.
///
/// Rust note: the returned slices borrow from `crate::SCHEMA`, a `&'static
/// str` embedded in the binary, so they are `&'static str` too.
pub(crate) fn sync_triggers() -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut rest = crate::SCHEMA;
    // Match only at the start of a line so a SQL comment mentioning
    // `CREATE TRIGGER config_sync_` is never mistaken for a trigger.
    while let Some(pos) = rest.find("\nCREATE TRIGGER config_sync_") {
        let tail = &rest[pos + 1..];
        let Some(end) = tail.find("\nEND;") else { break };
        out.push(&tail[..end + "\nEND;".len()]);
        rest = &tail[end..];
    }
    out
}

/// Decodes the encoded words left in the names and subjects stored before
/// `encoded_words.rs` existed: in `message`, `thread`, `address` and the
/// search index. Only rows containing `=?` are read, a few thousand at most.
fn repair_encoded_words(conn: &Connection) -> Result<()> {
    // Messages: sender name and subject, then their row of the search index,
    // whose `sender` column is "name address" (as written by `import.rs`).
    let rows: Vec<(i64, Option<String>, Option<String>, String)> = conn
        .prepare("SELECT id, from_name, from_addr, subject FROM message WHERE from_name LIKE '%=?%' OR subject LIKE '%=?%'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut update_message = conn.prepare("UPDATE message SET from_name = ?2, subject = ?3 WHERE id = ?1")?;
    let mut update_fts = conn.prepare("UPDATE message_fts SET sender = ?2, subject = ?3 WHERE rowid = ?1")?;
    for (id, name, addr, subject) in rows {
        let name = name.map(|n| decode_leftovers(&n).trim().to_string()).filter(|n| !n.is_empty());
        let subject = decode_leftovers(&subject).into_owned();
        let sender = format!("{} {}", name.as_deref().unwrap_or(""), addr.as_deref().unwrap_or(""));
        update_message.execute(params![id, name, subject])?;
        update_fts.execute(params![id, sender.trim(), subject])?;
    }
    // Recipient names only exist in the search index.
    let rows: Vec<(i64, String)> = conn
        .prepare("SELECT rowid, recipients FROM message_fts WHERE recipients LIKE '%=?%'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut update = conn.prepare("UPDATE message_fts SET recipients = ?2 WHERE rowid = ?1")?;
    for (id, recipients) in rows {
        update.execute(params![id, decode_leftovers(&recipients).as_ref()])?;
    }
    // Threads take the subject of their first message; addresses keep a name.
    for (select, update) in [
        ("SELECT id, subject FROM thread WHERE subject LIKE '%=?%'", "UPDATE thread SET subject = ?2 WHERE id = ?1"),
        ("SELECT id, name FROM address WHERE name LIKE '%=?%'", "UPDATE address SET name = ?2 WHERE id = ?1"),
    ] {
        let rows: Vec<(i64, String)> = conn
            .prepare(select)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut stmt = conn.prepare(update)?;
        for (id, text) in rows {
            stmt.execute(params![id, decode_leftovers(&text).trim()])?;
        }
    }
    Ok(())
}

/// Gives an address without a name the name of the oldest mail it sent
/// that carries one: the rule of the ingestion ("the first encounter that
/// has a name", `schema.sql`, table `address`), applied to the mail already
/// stored. Recipient names are not stored per message, so only senders can
/// be used here; the ingestion fills the others as new mail arrives.
fn fill_empty_address_names(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE address SET
            name = (SELECT m.from_name FROM message m
                     WHERE m.from_address_id = address.id AND m.from_name <> ''
                     ORDER BY m.date_received, m.id LIMIT 1),
            date_modified = unixepoch(), modified_by = 'core'
          WHERE coalesce(name, '') = ''
            AND EXISTS (SELECT 1 FROM message m WHERE m.from_address_id = address.id AND m.from_name <> '')",
        [],
    )?;
    Ok(())
}

/// Version 30: the aliases (`ui.md`, "Alias"; `alias.rs`). The addresses a
/// mail was delivered to (`message.delivered_to`), NULL for the mails
/// stored before, which keep the rule of To and Cc; and which addresses of
/// `own_address` are identities, written by the core at its start
/// (`Store::set_own_addresses`). Two columns added: instant, whatever the
/// size of the mailbox.
fn to_30(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE message ADD COLUMN delivered_to TEXT;
         ALTER TABLE own_address ADD COLUMN is_identity INTEGER NOT NULL DEFAULT 0 CHECK (is_identity IN (0,1));",
    )?;
    Ok(())
}

/// Version 31: the address of the list a mail came through
/// (`message.list_addr`), so that private replies to a list leave its
/// conversation (`list_split.rs`). The list mails already there are read
/// again in the background (`list_split::backfill`), which splits their
/// conversations: reading 10,000 raw files here would hold the start.
///
/// The column is added without checking whether it is already there, as
/// `to_30` does: a database at version 30 that already holds `list_addr`
/// was migrated by a development build of the branch where this was
/// version 30, without the aliases, and `check_schema` refuses it before
/// any migration runs. Skipping the column here would have let it reach 31
/// without `message.delivered_to`. Building the partial index reads every
/// mail once; the whole upgrade from 29 to 31 took 8.2 s on a copy of a
/// real mailbox of 400,000 mails, the backup made before it included.
fn to_31(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE message ADD COLUMN list_addr TEXT;
         CREATE INDEX idx_message_list_pending ON message (id) WHERE list_addr IS NULL AND sender_signals & 256 <> 0;",
    )?;
    Ok(())
}

/// Version 32: the addresses already seen in each synced mailbox
/// (`config_sync_seen`), and the triggers that publish what was decided on
/// an address before its first mail there, and the automatic acceptances
/// (`synchronisation-configuration.md`, sections 5 and 6).
///
/// On a mailbox already synced, what the older versions left out has to
/// leave now: every local choice is queued again, as an activation does.
/// Those the server has are sent a second time, with the same value and
/// date, which changes nothing there (section 5): telling them apart would
/// need the server's folder, and a migration has no network.
fn to_32(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE config_sync_seen (
             account_id    INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             entity        TEXT NOT NULL CHECK (entity IN ('address','domain')),
             entity_id     INTEGER NOT NULL,
             at_activation INTEGER NOT NULL DEFAULT 0 CHECK (at_activation IN (0,1)),
             PRIMARY KEY (account_id, entity, entity_id)
         ) STRICT, WITHOUT ROWID;",
    )?;
    let old: Vec<String> = conn
        .prepare("SELECT name FROM main.sqlite_master WHERE type = 'trigger' AND name LIKE 'config\\_sync\\_%' ESCAPE '\\'")?
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    for name in old {
        conn.execute_batch(&format!("DROP TRIGGER {name};"))?;
    }
    for trigger in sync_triggers() {
        conn.execute_batch(trigger)?;
    }
    let synced: Vec<i64> =
        conn.prepare("SELECT account_id FROM config_sync_state")?.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
    for account in synced {
        crate::config_sync::mark_seen(conn, account)?;
        crate::config_sync::queue_own(conn, account)?;
    }
    Ok(())
}
