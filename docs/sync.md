# Synchronization of the IMAP accounts

The core keeps the database in line with the server of every IMAP account of `accounts.toml`: new mail, flags, deletions, moves made on the phone or the webmail. This is phase 4 of `specifications/plan-imap.md`: **server to database**. The other direction, the moves, flags and tags made in NiceMailer, goes through the spool ([spool.md](spool.md), phase 5).

The code is in `crates/nm-engine/src/sync/` (the connections and the passes) and `crates/nm-store/src/sync.rs` (what is written in the database, testable without a server).

## Read-only towards the server

The synchronization itself cannot change anything on the server, even by mistake: every folder is opened with `EXAMINE` (the read-only `SELECT`), and every fetch is a `PEEK`, which never marks a mail read. Only the spool writes ([spool.md](spool.md)), before each pass on the same connection, and the pass does not undo what waits in it (moves not sent, flags not sent).

(In phase 4 alone, before the spool, the commands that changed mail were refused on these accounts; that refusal is gone.)

## Read-only accounts

`read_only = true` in `[accounts.<key>]` (or `nicemailer account add … --read-only`) is for a mailbox in production that NiceMailer must look at without touching: nothing is ever changed on its server.

- **The session refuses.** Each connection of the account is told to write nothing (`Session::forbid_writes`): `SELECT`, `STORE`, `COPY`, `MOVE`, `EXPUNGE`, `APPEND` and `CREATE` fail before they are sent (`ImapError::ReadOnly`), whatever the rest of NiceMailer asks. Only `EXAMINE` and the `PEEK` fetches go out.
- **No spool.** The account is not among the accounts whose changes go to the spool, and the spool is not even run for it.
- **Commands refused.** Moving a thread, marking it read or flagged, tagging it: error `1010` (`READ_ONLY`), since the next synchronization would undo a local change. A decision on a sender is recorded, but files none of this account's mail.
- **Screening dry.** A new mail of the Inbox is screened as usual, and its `screen` row in `audit_log` says where it would go, with `"dry_run": true`; it stays in the Inbox, unmarked. A mail found in Sent has no effect. `audit_log` thus shows what NiceMailer would have done.
- **Creation.** `add_account` with `read_only` creates no folder (the roles without a folder stay unassigned) and refuses any archiving.
- **Made writable.** `activate_account` (or `nicemailer account activate`) runs the creation's steps then, and removes `read_only` from the file: the worker restarts writable ([accounts.md](accounts.md), "Looking first"). Editing the file by hand instead skips those steps: no folder is created, no old mail archived.

Tested against Dovecot by taking a snapshot of the server (folders, UIDs, flags) before NiceMailer works on the account, and comparing after (`crates/nm-daemon/tests/setup_rpc.rs`, `a_read_only_account_changes_nothing_on_its_server`), and by a scripted server that would fail on any writing command (`crates/nm-proto/tests/imap_script.rs`).

## Connections

Each account has two connections, each on a thread of its own:

| Connection | Job |
| --- | --- |
| Work | The passes over the folders; between two passes, IDLE on the Inbox |
| Bodies | Downloads the bodies, in the background ([ingestion.md](ingestion.md)) |

`sync.max_connections = 1` (in `[sync]`, or `[accounts.<key>.sync]`) puts both jobs on the work connection: bodies are then downloaded 30 s at a time between two passes. Use it for a server that allows few connections per user.

The work connection also takes the bodies over, the same way, whenever the body connection has no session: before its first login, while it waits for the pace of the logins (after a block of the server, from 15 min to 4 h), or after a failure until its next attempt succeeds. As long as the work connection is up, a new mail gets its body within seconds of its headers, and a mail opened gets its body first. The two connections never download at the same time (one holds the turn, and the other reads its queue again after it), so no body is downloaded twice. Until 20 November 2026 the body connection kept the bodies to itself while it waited: new mail came in with its headers alone and showed "(body not downloaded)" for as long as the wait, even when opened.

The plan had a third connection for IDLE alone. The work connection leaves IDLE within milliseconds when it has something to do, so a third one would only use one more of the few connections servers allow (Dovecot: 10 per user and address by default).

## A pass

1. **The folders.** `LIST`, with `LIST-STATUS` when the server has it, else one `STATUS` per folder to synchronize. The `folder` rows follow the server:
   - a new folder gets a row, **without role**: NiceMailer manages only the folders of its workflow (`dossiers.md`);
   - except the first listing of an account, which has no role at all: each folder then gets the role NiceMailer proposes for it (INBOX, the special-use attribute, then the usual names; the rules of `nicemailer imap probe`). This applies to an account declared by hand in `accounts.toml`; an account created by `nicemailer account add` (`add_account`) has its roles confirmed by the user ([accounts.md](accounts.md)). Recorded in `audit_log` (`role`, reason `proposed`);
   - a folder with a role that the server no longer lists, while a new folder has its `UIDVALIDITY`, was renamed on the server: the row follows, with its mail and its role;
   - a folder with a role that is no longer listed, and not renamed, is kept with its mail, and not synchronized (`sync status` says "no longer on the server"). A folder deleted by mistake, or a server that lists badly for a moment, must not delete thousands of mails;
   - a folder without role no longer listed is deleted (it holds no mail).
2. **Which folders changed.** `UIDVALIDITY`, `UIDNEXT`, the message count and `HIGHESTMODSEQ` of `STATUS`, against the database: a quiet folder is not even opened. The folder the session has selected (the Inbox, for IDLE) is always opened: Dovecot answers the `STATUS` of the selected mailbox with what the session already knows, not with its current state (measured: the flags changed by the phone were missed).
3. **Discovery** of each folder that changed, with what the server offers:

   | Server | Expunged mail | Flags changed |
   | --- | --- | --- |
   | QRESYNC | `VANISHED` of `EXAMINE … (QRESYNC (uidvalidity modseq))` | the `FETCH` of the same `EXAMINE` |
   | CONDSTORE | `UID SEARCH ALL` compared with the database | `UID FETCH 1:* (FLAGS) (CHANGEDSINCE m)` |
   | neither | `UID SEARCH ALL` compared with the database | `UID FETCH 1:* (FLAGS)` compared with the database: the Inbox at every pass, the other folders at each `poll_interval_secs` |

   New UIDs: `UID SEARCH UID <uidnext>:*` with QRESYNC; the UIDs of the server not in the database otherwise (which also repairs a gap).
4. **Arrivals.** The headers, flags, date and size of the new UIDs (`BODY.PEEK[HEADER]`), 100 per command and per transaction ([ingestion.md](ingestion.md), first step). `uidnext` advances with each batch. In the same transaction, each new mail gets its authentication verdict and, in the Inbox, is screened ([screening.md](screening.md)); the actions the screening queues are sent right after the pass.
5. **End of each folder.** Flags, deletions and the new `UIDVALIDITY`, `UIDNEXT`, `HIGHESTMODSEQ`, in one transaction.

`UIDVALIDITY` changed: the UIDs of the folder name other messages, so its messages are dropped and the folder is fetched again from the start (`modele de donnees.md`, section 5).

### Crash safety

`uidnext` advances in the transaction of each batch of arrivals: after a crash, the next pass fetches from the first UID not written, never twice (`UNIQUE (folder_id, uid)` refuses a duplicate anyway). `HIGHESTMODSEQ` only advances at the end of the folder, with the flags and deletions: after a crash before it, the server reports the same changes again, and applying them twice changes nothing.

### Moves made elsewhere

A mail moved by the phone from Inbox to Archive vanishes from the Inbox and appears in Archive. Deleted then inserted again, it would lose its id, tags, history and consultation. The pass therefore finds every deletion of every folder (step 3) before writing any arrival (step 4): a new mail is the move of an existing row when

- it has a `Message-ID`, and exactly one row of the account has it, in another folder;
- of the same size (RFC822.SIZE, or the bytes stored once the body came), or, for a row that has its body, with the same Subject and Date: Exchange Online announces a size other than the bytes it sends ("Bodies" below), and every move made on the phone would otherwise lose the tags and the history of the mail and download its body again. The size, or the headers, tell a different mail that has the same Message-ID, such as the copy a mailing list sends back with a footer and a `[list]` prefix;
- whose UID vanished in this pass.

The row then moves (`folder_id`, `uid`, flags, `modified_by = 'imap'`) and keeps everything else. Like every change seen on the server, it is not journaled in `audit_log` (`tracabilite.md`, "Ce qui n'est pas journalisé"). Anything else is a new row: a copy (the original stayed), or a move that cannot be told from one.

After IDLE reports a change, the pass waits 1.5 s. A client that moves a mail without `MOVE` copies it, marks it `\Deleted`, then expunges it, in three commands; a pass started at the first would see a new mail and the original still there. The delay also gathers a burst of new mail into one pass.

### New mail

`MessageArrived` (`message_id`, `folder_id`) for each new row, after the folder's `FolderChanged`. Not during the first synchronization of a folder (`folder.date_last_sync` still empty), whose every mail would be "new", even when it was interrupted and resumed.

## Rhythm

After a pass, the work connection waits with IDLE on the Inbox, which ends:

- when the server reports something: a pass (the folders whose counters changed);
- at `sync.poll_interval_secs` (300 s) since the last full pass: a full pass;
- on `nicemailer sync now` (`sync_now`): a full pass;
- when the Mac wakes from sleep: the connection is tested, and kept if it answers ("Sleep of the Mac" below);
- every 25 minutes at most, to renew IDLE (RFC 2177).

A server without IDLE is polled every minute. The first pass of each connection is full.

## Pace of the connections

A server sees every login, and one that sees too many locks the account. Orange did on 8 November 2026: its IMAP server closes a connection left in IDLE after 45 to 60 seconds (RFC 2177 lets a client wait 29 minutes), without a TLS goodbye (`peer closed connection without sending TLS close_notify`). Each cut was followed by a new connection 5 s later, because the pass made on it succeeded and reset the delay: about a login a minute on the work connection, as many on the body connection, for twenty minutes, and the account was locked, webmail and phone included. These rules now make that impossible (`crates/nm-engine/src/sync/pace.rs`):

| Rule                                      | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ----------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A delay a short connection does not reset | After a failure, the delay doubles from 5 s up to 30 min, and goes back to 5 s only after a connection that lived 10 minutes. A pass that succeeds is not enough                                                                                                                                                                                                                                                                                                             |
| IDLE adapted to the server                | A connection cut while in IDLE teaches how long the server keeps one: IDLE is then ended and started again (`DONE`, `IDLE`) at half that time, and the account keeps one connection only (the body connection closes; bodies are fetched on the work connection, 30 s at a time). If the server cuts it even so, or cut within 10 s, the account is **polled**: a connection per pass, at most every 10 minutes (`sync.poll_interval_secs` if longer), closed after its pass |

Such a cut is not an error: the mail goes on arriving, so it is not announced (`AccountError`) and the state is `waiting`, without error, until the next connection. The core logs it: `the server closed the connection after 47 s in IDLE (…); IDLE renewed every 23 s from now on`, or `the account is polled from now on, one connection per 10 min at most`. `nicemailer sync status` shows the mode next to the account (`IDLE renewed every 23 s`, `polled every 10 min`; `hold` in `sync_status`: `renew N`, `poll N`).

What is learnt of IDLE lasts as long as the worker: a restart of the core, or a change of the account in `accounts.toml`, learns it again, at the cost of one or two cuts. Whether Orange counts a renewed IDLE as activity is not known yet: if it does not, the account ends up polled.

### Logins: a pace learnt from the server's blocks

IMAP has no way for a server to say how many logins it accepts, and the servers differ widely: a fixed limit is either too low for a generous server (Gmail) or too high for a strict one (Orange). So there is **no limit until the server shows one**. Until 21 November 2026 it was a fixed budget of 10 logins an hour for every account, which five wakes of the Mac spent ("Sleep of the Mac").

A block is what the server answers to a connection or a login (`pace::classify`):

| Signal | Seen as | Pause |
| --- | --- | --- |
| Said | the login refused with a code of RFC 5530 that says the password is not the reason (`[UNAVAILABLE]`, `[LIMIT]`, `[INUSE]`, `ImapError::Unavailable`), or a refusal or a `BYE` whose words say it ("too many", "maximum number of connections", "exceeded", "try again later", "temporarily"…, Gmail's and Dovecot's among them) | 15 min |
| Locked | the password refused, while it logged in before (`account.login_ok_at`) and no new one was saved since: most likely a lock for too many logins, not a wrong password | 30 min |
| Turned away | a `BYE` or a connection closed or reset before the login, without such words, three times in a row (once or twice may be the network; a login that works starts the count again) | 15 min |

The network says nothing of the server: no route, DNS, a time limit, a TLS error are not blocks.

At a block, the account (both connections together) pauses, and from then on logs in **at most half as often as in the last hour**, never less than 3 an hour (a working account needs two per start). A block within that limit halves it again, down to 3. The pause doubles at each block that follows without a connection that lived 10 minutes in between, up to 4 hours. A block seen by both connections at the same moment is counted once.

What is learnt is saved in `account` (`login_limit`, `login_blocked_at`, `login_pause_until`, `login_ok_at`; schema version 16): a restart of the core does not end a pause, and does not learn the limit again at the cost of another block. The limit is learnt only downwards (a block shows that a limit was crossed; nothing shows how much room is left below it), and is forgotten 30 days after the last block.

Saving a new IMAP password (`set_password`) ends the pause, since the old password may have been the reason, and makes a refusal of the new one a wrong password, not a lock, until it has worked once. The limit stays: it is the server's.

The account is not in error during a pause when the other connection works; otherwise its error says why, with the limit and the time of the next attempt: `the server refuses the login for now: [UNAVAILABLE] … (the server limits logins; at most 3 logins an hour from now on, next attempt in 15 min)`. `nicemailer sync status` shows the limit next to the account (`at most 3 logins an hour`; `login_limit` in `sync_status`), and `waiting` with the time of the next attempt during the pause. The pause outlives a restart of the core, but the server's words do not: a worker that starts during a pause, or whose work connection waits for the limit with no error announced, says the account's error as `imap_logins_held_back` (`logins held back after the server refused them: at most 3 an hour, next attempt at 11:42`, the local time of the Mac), in the window's bar and the Preferences, until the account connects or the server answers again.

The limit protects only once the server has spoken. Orange locked the account without a word first: a lock is then seen at the next login (Locked), after the fact. Against such a server, the other rules (the delay that a short connection does not reset, IDLE adapted, the wakes of the Mac) are what keeps the logins few.

## Sleep of the Mac

A Mac left alone sleeps and wakes every few minutes, often for a few seconds only (idle sleep, then a "dark wake" for the network, then sleep again: `pmset -g log`). On 21 November 2026 this left three accounts without connection for over an hour while the phone showed the new mail:

- each wake dropped both connections and opened two new ones: five wakes spent the budget of 10 logins an hour that NiceMailer had then;
- the budget and the waits were counted on the clock of `Instant` and of tokio's timers, which macOS stops during sleep: "an hour" lasted an hour of awake time, several real hours, and the next attempt that `sync status` announced (on the wall clock) passed without any attempt.

Now (`crates/nm-engine/src/sync/clock.rs`, `account.rs`):

| Rule | What it does |
| --- | --- |
| Real time | The pace of the logins, the delays before a new attempt and the time since the last full pass are counted on the *continuous* clock (`CLOCK_MONOTONIC` on macOS), which goes on during sleep and cannot be set. A wait sleeps 15 s at most at a time on tokio's timer, then reads that clock again: it ends at the time announced, or at the wake if that time passed during the sleep |
| Seeing a sleep | Every 15 s, the gap between the continuous clock and the awake clock (`CLOCK_UPTIME_RAW`, which stops during sleep): a gap of more than 5 s is a sleep. Neither clock moves when the wall clock is set or corrected |
| Testing before dropping | At a wake, IDLE is ended (`DONE`) or a `NOOP` sent; a connection that answers within 10 s is kept, and a full pass follows on it, without a login. One that does not is dropped. Neither is announced as an error, nor taken for a server that cuts IDLE ("Pace of the connections") |
| Once awake | No login before the Mac has been awake 15 s (`kern.waketime`), so that a dark wake of a few seconds spends none. Logged as `the Mac has just woken, login in … s`; `sync status` shows `waiting` meanwhile |
| One login, not two | Only the work connection logs in again. A body connection that died with the sleep waits until the work connection leaves bodies after one of its slices of 30 s; until then the work connection fetches them, so a few new mails need no second login |

The core logs each wake: `the Mac slept, the connection is still alive`, or `… did not survive: new connection` (and `(bodies) … the work connection fetches the bodies`). A wake therefore costs no login when the connections survive it, one otherwise, and none during a dark wake.

## Bodies

On the body connection (or the work connection, "Connections" above): first the bodies the user is waiting for (a thread opened by `get_thread` whose mails have no body yet), then the Inbox, the most recent first, then the other folders. Each body is streamed into the raw store and completed in the database in batches ([ingestion.md](ingestion.md)).

A body whose size differs from the `RFC822.SIZE` the server announced is stored all the same (`stockage-brut.md`, section 5, step 2). Exchange Online (Outlook.com, Microsoft 365) announces a size other than the bytes it sends for almost every mail: on 25 November 2026, 13,156 bytes came for 46,376 announced, and refusing the body, as the core did before, left every real mail of an Outlook account "(body not downloaded)". The check protected from nothing the protocol does not already catch: a body fetched whole is an IMAP literal that states its own length, so a connection cut inside it is an error, never a short body (`ingest_imap.rs`, "a cut in the middle of a body stores nothing"); a body fetched in pieces ends at the first short piece. The core logs each difference (`sync: body of message 401589: 13156 bytes received, 46376 announced (stored all the same)`), and `sync status` counts them since the core started (`bodies_size_differs`): a count, not an error. Dovecot, Gmail and Infomaniak announce the exact size.

## Failures

| Failure | What happens |
| --- | --- |
| Connection lost, server unreachable, time limit | New attempt after 5 s, doubled at each failure up to 30 min, with a little randomness; back to 5 s only after a connection that lived 10 minutes, and never sooner than the pace learnt from the server's blocks allows ("Pace of the connections"). The body connection waits while the work connection does |
| Connection cut by the server while in IDLE | Not an error: learnt, IDLE renewed sooner or the account polled ("Pace of the connections") |
| Login refused | A password that never worked: `AccountError`, state `auth_failed`, and no new attempt until the password is saved again (`nicemailer account password`) or the file changes: a client that keeps sending a wrong password may get the account locked by the server. A password that worked, or a refusal "for now": a block, the account pauses ("Logins: a pace learnt from the server's blocks") |
| No password, or one saved for another server | State `stopped`; the error is the account's (`list_accounts`), and the worker starts once the password is saved |
| A folder cannot be opened | The pass goes on with the others; the problem is printed on the core's standard error |
| Cut in the middle of a body | Nothing is stored for it ([ingestion.md](ingestion.md)); the next connection reads the queue again from the database and downloads it |

`AccountError {account_id, error, why}` is emitted once per error (not at every attempt), `AccountChanged` when it goes away; `why` is the reason (`imap_auth_refused`, `imap_failed` with the server's words, or a refusal of the password, `docs/contract.md`, "Errors"). `list_accounts` gives the same error (`error`, `why`) for as long as it lasts, whatever the worker reports: a refused login, a server out of reach, a pause for too many logins. A client that reads the accounts (the Preferences, an app started after the event) sees what one that heard the event saw. An error that waits for a person (a refused password or refresh token, IMAP disabled for the mailbox) is dropped when a new password or sign-in is saved, and said again (`AccountError`) if the new one is refused too, even with the same words; the others stay until the account connects again. An account made inactive has none.

## `nicemailer sync`

```sh
nicemailer sync status [<key>] [--json]     # connection, last pass, folders, bodies left
nicemailer sync now [<key>]                 # a full pass now
nicemailer sync verify <key> [--skip-hash] [--json]
```

`sync verify` is the criterion of "perfect retrieval" (`plan-imap.md`, section 4): on a connection of its own, read-only, it compares each folder of the server with the database: same UIDs, same flags and keywords, and for each complete message a raw file whose hash is checked again (`--skip-hash`: only that the file exists). It exits with status 1 on any difference. Run while the synchronization works, it may see a mail the server has and the database not yet. It logs in as the synchronization does: with the password, or for an OAuth2 account (Outlook.com, Microsoft 365) with an access token, renewed if needed and once more if the server refuses it.

```
INBOX                      3 on the server,       3 here,       3 raw files checked,      0 bodies to come: ok
Archive                    1 on the server,       1 here,       1 raw files checked,      0 bodies to come: ok
Same on both sides (0.1 s)
```

`sync_status` gives, per account: `state` (`connecting`, `syncing`, `idle`, `waiting`, `auth_failed`, `stopped`), `error`, `mode` (`qresync`, `condstore`, `none`), `last_pass`, `passes` (count since the core started), `next_retry`, `bodies_missing`, `bodies_size_differs`, `disk_bytes` (compressed disk space used by the account's downloaded raw messages, deduplicated across folders), and per folder its counters, compressed disk space (`disk_bytes`), its last synchronization and whether the server still lists it.

### Progress

`SyncProgress` (`account_id`, `folder_id`, `stage` `headers`, `bodies` or `archiving`, `done`, `total`) is a **transient** event: it has no `seq`, takes no place in the sequence and is never replayed (`evenements.md`); a client must not take it for a gap in the sequence (`AppModel.order`). At most four a second:

- **Headers**, per folder: said at `done` 0 as soon as the folder's new mails are counted, before the first batch of 100 (a slow server may take seconds over it), then every 250 ms at most, and at `done` = `total` when the folder is done.
- **Archiving**, per account (`folder_id` null): the old mail of the Inbox moved to Archive on the server at the initial import ([accounts.md](accounts.md), "The archiving on the server"), said at `done` 0 once the search has found it, then after each batch of `import.batch_size` (1,000). Nothing is said when there is nothing to move. The Inbox is not synchronized until it ends, so this is what an empty Inbox waits for.
- **Bodies**, per account (`folder_id` null): every 500 ms at most while bodies come in, and once more with `done` = `total` when none is left. `total` is `done` plus the bodies still queued, and `done` starts again from 0 each time the queue is read again: what is left (`total − done`) is the number that means something.

The app shows it at the right of its status bar, so that the first synchronization of a large account (tens of thousands of mails, minutes) does not look like a frozen app: "Importing Inbox: 12,300 of 44,829", then "Downloading mails: 41,429 left", the account first when there are several ("perso · …"). The headers come first, as a mail is listed only once its headers are in. "Moving old mail to Archive on the server: 3,000 of 18,000" comes after the headers and before the bodies. A stage ends with its last event, or after 30 s without one (a pass cut by the network sends no end); 120 s for the archiving, whose batch of 1,000 moves a slow server may take a minute over.

The empty list of a folder still to be filled says the same rather than "No mail", with a spinner (`AppModel.emptyListText`): the headers of that folder being imported; for an Inbox, the archiving of its account, and that the Inbox is imported right after; else, for a folder `list_folders` gives as `first_sync_pending` (a role folder of an IMAP account whose `date_last_sync` is empty: an account just added, or a folder fetched again after its `UIDVALIDITY` changed), "Waiting for the first synchronization…", before the core has said anything. A folder synchronized, or of an archive account, says "No mail". Whenever an action feedback message (a move, a send, an undo, an error…) is shown, it temporarily takes the place of the synchronization progress for readability; the progress line returns as soon as the message clears (`AppModel+Sync.swift`, `StatusBarView`).

## Tests

| Test | What it checks |
| --- | --- |
| `crates/nm-store/tests/sync.rs` | folder listing (roles of the first listing only, a rename found by `UIDVALIDITY`, a role folder gone kept), flags and keywords, a move made elsewhere kept, on Exchange too once the body is stored (another size, the same Subject and Date), a copy or an uncertain move inserted (another size, and another Subject or Date once the body is stored), flags and deletions in one transaction applied twice harmlessly, `uidnext` per batch, a UID already known not inserted twice, purge, nothing of it journaled (`tracabilite.md`), the order of bodies |
| `crates/nm-daemon/tests/sync_rpc.rs` (`make imap-test`) | the real core against Dovecot, a second connection playing the phone. On both servers: first synchronization, new mail seen by IDLE and announced, flags, a move (with `MOVE`, and copy-delete-expunge on the minimal server) keeping the message's id, a deletion, changes made in NiceMailer reaching the server ([spool.md](spool.md)); `sync_verify` clean after each step. Also: one connection doing everything; a folder replaced (new `UIDVALIDITY`); a refused login waiting for a new password, given by `list_accounts` until the right one connects; the same wrong password saved twice, refused and said twice; network cuts at several moments (login, listing, bodies) without loss, duplicate or partial file; a body of another size than announced (as Exchange sends) stored, logged and counted |
| `crates/nm-engine/src/sync/pace.rs` (unit tests) | the pace of the logins (no limit without a block; a block pauses then halves the pace; blocks that follow double the pause and halve the limit down to 3; a lock pauses longer; turned away counts from the third time; the signals of Gmail, Dovecot and the network told apart; kept across a restart and forgotten after 30 days; an hour asleep counts); no login within 15 s of a wake; what a cut in IDLE teaches (renewal at half, then polling; polling at once for a cut within 10 s) |
| `crates/nm-engine/src/sync/clock.rs` (unit tests) | the continuous clock never behind the awake clock; a gap of a few seconds is a sleep, a drift is not; a wait lasts its time on the continuous clock |
| `crates/nm-proto/tests/imap_script.rs` | a login refused with `[UNAVAILABLE]`, `[LIMIT]` or `[INUSE]` told apart from a wrong password; a response code named as the server wrote it |
| `crates/nm-store/tests/sync.rs` | the pace learnt kept, a new password ending the pause, forgotten |
| `crates/nm-daemon/tests/pace_rpc.rs` (`make imap-test`) | the real core against Dovecot through a proxy that cuts connections as Orange did, without a TLS goodbye, counting them: cut after 12 s of silence, IDLE renewed every 6 s, no new connection for 30 s, a new mail still seen by IDLE and its body fetched on the same connection, no error shown; cut after 20 s whatever happens, polling chosen after the second cut, no connection before the next poll; every connection after the first cut at once (the body connection never gets a session), the bodies still fetched, a new mail's within seconds. And the sleeps of the Mac, simulated (`NICEMAILER_TEST_SLEEP_FILE`, `clock.rs`): connections that survive a sleep kept, without a login, IDLE working on them; connections frozen by the proxy during the sleep replaced by a single login, made only once the Mac has been awake 15 s, without error, the new mail and its body through the work connection. And the blocks, through a proxy that speaks TLS to Dovecot and answers the login itself: a `[UNAVAILABLE]` refusal of the body connection pauses the account 15 min with a limit of 3 an hour, no error while the work connection works, the pause and the limit kept across a restart of the core, the pause ended by a new password; a password refused after it worked taken for a lock (30 min), not `auth_failed`; a password wrong from the start still `auth_failed`, tried once, nothing learnt |
| `apps/NiceMailer/Tests/NiceMailerTests/EventOrderTests.swift` | a transient event neither reloads the app nor moves its position in the sequence |

## Volume

`make volume-test` (after `make imap-up`; `crates/nm-daemon/tests/volume_rpc.rs`): a mailbox of `NM_VOLUME` generated mails (100,000 by default: 60 % Inbox, 30 % Archive, 10 % Sent, bodies of 1 to 6 kB, one mail in three a reply) on the complete test Dovecot, synchronized from nothing by the real core, in release mode. Filling the mailbox takes the test Dovecot about 20 minutes; `NM_VOLUME_USER=<user>` synchronizes again a mailbox filled by an earlier run (its name is printed).

Measured on 2026-11-06 (MacBook, Dovecot in Docker on the same machine):

| Measure | 100,000 mails |
| --- | --- |
| Headers of every mail (the lists are complete) | 20 s |
| Everything, bodies included | 728 s (about 140 bodies a second) |
| Core memory (RSS), at most | 289 MB |
| List of the Inbox (60 threads) during the sync | 2 ms average, 4 ms p99, 5 ms at worst (2,430 samples) |
| Database (with the WAL) / raw store | 807 MB / 390 MB |
| `sync verify --skip-hash` | 0.7 s |

The lists stay instant while the core writes, thanks to the read pool on WAL. The bodies are the long part; on a real server, latency rather than the core sets their pace. The database is twice the raw store: it holds the full-text index and the extracted text of each body, on top of the headers.
