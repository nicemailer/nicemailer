# Settings shared between Macs

A mailbox used from several Macs, by one person or by a team, keeps its decisions the same on each of them: what the user decides on one Mac reaches the others through the mailbox itself, without any other service. The rules are in `specifications/synchronisation-configuration.md`; this page says what the core does today.

In short: each Mac writes its changes as small messages in a folder of the mailbox, `nicemailer-sync`, and reads the others'. Every change is dated, and the most recent one wins on every Mac, whatever the order the messages arrive in. Now and then a Mac folds the old messages into one, the **stock**. Nothing leaves the mailbox: whoever can open it can read these settings, which is why the sharing is off until the user turns it on.

## Turning it on

When adding the account (in the app, under "Shared with other Macs"; `nicemailer account add … --share [--author NAME]`, [accounts.md](accounts.md)), on an account that exists (its page in Settings; `nicemailer account set <key> --share [--author NAME]`), or in `accounts.toml`, for the account ([configuration.md](configuration.md)):

```toml
[accounts.work]
email = "contact@company.example"
config_sync = true
config_sync_author = "alice"
```

`config_sync_author` is the name the other Macs see in their history for the changes of this Mac. People who share a mailbox choose their names together; one person with two Macs may give both the same name. The app and the CLI propose the short name of the macOS user (`$USER`); `account set --share` keeps the name already in the file.

At the next start of the account's worker (the file changed restarts it), the core creates the folder `nicemailer-sync` on the server if it does not exist, reads what other Macs wrote there, then writes a **stock** with the user's own past choices.

A `read_only` account never shares its settings: `--share` is refused with `--read-only` (`config_sync_read_only`).

## Adding an account to a shared mailbox

The folder `nicemailer-sync` on the server says that other Macs share the settings of the mailbox already. Then:

- `test_account` reads the folder, writing nothing, and says who shares it (`shared.authors`); the roles the other Macs set come first in the plan of the folders, so that the screen shows their folders;
- `add_account` shares the settings too, whatever it was asked: it needs an author name (`config_sync_author_missing` without one; the CLI gives `$USER`). It reads the folder again and applies its settings **before** the decisions of the correspondents and the first screening: a sender another Mac decided is neither accepted automatically over that decision nor put in the Quarantine, and no workflow folder is created twice;
- a role kept as the screen showed it is the core's choice, dated 0, and never sent; a role the user changed is theirs and goes to the other Macs;
- the read is recorded: the worker does not read the same messages again, and writes no first stock (the mailbox has one). It sends only what the user changes from then on.

## What is shared

| Shared | Scope |
| --- | --- |
| Screening decisions of addresses and domains, the authentication policy, a forced person / robot | All accounts of the Mac. An address is published in a mailbox only if it wrote to it or received mail from it there |
| People accepted automatically, because the user wrote to them | All accounts of the Mac, published like a decision |
| Folder roles | The mailbox |
| Tags (name, color) | The mailbox |
| Contact groups and their members | All accounts. A group is published in a mailbox only if one of its members was seen there |
| Private titles of conversations ([thread-titles.md](thread-titles.md)) | The mailbox: anyone who uses it sees them |

**People accepted automatically.** The core accepts the people the user wrote to (a correspondent at the import, or a mail just sent). The other Macs cannot always do the same: the mail sent may be in an archive imported on one Mac only (`import-mbox`), or in another mailbox. So the acceptance is shared, as a fact (the attribute `correspondent` of the address) and not as a decision: a Mac that receives it accepts an address that has no decision, and changes nothing else. Any decision of a user wins over it, whatever the dates, and so does a decision taken away. Choosing Inbox for such an address makes it the user's own decision, shared as one. An older NiceMailer ignores these entries and keeps them in the stock.

On a mailbox shared with others, this tells them that the user wrote to an address the mailbox knows already, maybe from elsewhere.

A decision received from another Mac files no mail: the Mac that took it already moved the mail on the server, and the synchronization brings those moves.

## The folder `nicemailer-sync`

At the top of the personal namespace of the server (`INBOX.nicemailer-sync` on some servers). It holds two kinds of messages, each with a short text that explains it and a JSON attachment `nicemailer-config.json`:

- **updates**, `<date>_update_<author>`: the changes of one Mac, 100 entries at most;
- **one stock**, `<date>_stock_<author>`: everything before, compacted.

The core hides the folder: it has no conversation, no screening, no search, and it is not in the folder lists of the app. Messages that do not carry the header `X-NiceMailer-Config` (put there by someone else) are left alone.

Each entry carries its date: when two Macs changed the same thing, the most recent change wins, whatever the order in which the messages are read.

## When changes leave and arrive

- A change waits in an outbox, in the database, in the same transaction as the change itself: a crash loses nothing. Changing one thing three times sends it once.
- It leaves **60 s after the last change**, so that a series (cleaning the Quarantine) makes one message, and **at most 300 s after the first**. Quitting the core sends what waits, within 5 s.
- The other Macs read the folder **every 120 s**: one `STATUS` when nothing changed, which costs almost nothing. A decision reaches them in about two minutes.
- `nicemailer sync now` or `nicemailer config-sync push` (`sync_now`) reads the folder and sends the outbox at once, whatever the delays.

These delays are the `[config_sync]` settings of `config.toml` ([configuration.md](configuration.md)).

The configuration sync runs on the work connection of the account, between two passes of the mail ([sync.md](sync.md)): waking up for it runs no pass.

## Compaction

When the folder holds more than 200 updates, or an update older than 14 days, the Mac that notices it waits a random time (up to a minute, so that two Macs rarely do it together), reads every stock and update again, merges them, writes a new stock, then deletes **only the messages it read**. An update written meanwhile stays. If two Macs compact at once, two stocks remain for a while; the next read merges them and the next compaction leaves one.

On Gmail, where deleting from a folder only removes a label, the old messages go to the trash instead.

## State

`nicemailer config-sync status [key]` (`config_sync_status`) shows, for each account that shares its settings: the author name of this Mac, the folder, whether it was read, its problem, the changes waiting to leave or for their conversation, folder or group, and the other authors seen.

The core announces a change of this state with the event `ConfigSyncChanged`, and a name never seen before on the account with `ConfigSyncNewAuthor`, for the app to alert the user ([contract.md](contract.md)).

## Authors

Each change received keeps the name of the Mac that wrote it: the history shows it (`list_history` and `list_history_groups` take `authors`, and give each received line its `author`).

- `nicemailer config-sync refuse <key> <author>` (`set_sync_author_refused`): this Mac ignores the author's changes from the next read. What they changed stays.
- `nicemailer config-sync revert <key> <author>` (`revert_sync_author`): puts back, entry by entry, the value their last change replaced, unless someone changed it since. The values put back are this Mac's changes, sent to the others like any. Mails already filed stay where they are.
- `nicemailer config-sync accept <key> <author>`: their changes apply again; the folder is read again whole at once, so what they changed meanwhile applies.

These three are reserved to people (the app, the CLI): an AI agent gets none of these methods. The name is declared by each Mac, not proven: refusing an author guards against a colleague's mistakes, not against someone who can write in the mailbox.

## Checking

`nicemailer config-sync verify <key> [--json]` (`config_sync_verify`) reads the whole folder on a connection of its own, read-only, checks and merges it as a reception does, and compares it with the database both ways. Each difference has a reason:

| Reason | Meaning |
| --- | --- |
| `outbox` | This Mac's change is newer and waits to leave. |
| `refused` | The server's value is of a refused author. |
| `pending` | The server's value waits for its conversation, folder or group. |
| `not_sent` | This Mac's change is newer, and nothing will send it. |
| `not_applied` | The server's value is newer, and was not applied here. |

The first three are explained; the command exits with status 1 on the last two. Run while another Mac writes, it may see an update not read yet: run `config-sync push` first.

## In the app

- **Adding an account** (Settings > Accounts, `+`): under "On the server", the block **Shared with other Macs**: a switch, off by default, and the name the other Macs will see. A mailbox shared already turns the switch on and locks it, says who shares it, and the folders they chose come first in the plan. Only looking (`read_only`) never shares.
- **The page of an account**: the same switch and name (`update_account`), where the sharing stands (a problem first, else the changes waiting to leave, else up to date), and each other Mac with **Refuse** or **Accept** and **Undo its changes…**, which asks first, since the changes are undone on every Mac.
- **A Mac never seen before** (`ConfigSyncNewAuthor`): said in the status bar ("carla now shares the settings of …"); a click opens the page of its account, which ends the alert.
- **History** (`;h`): a change received shows the name of its Mac in the column "who"; `f` then `o` keeps the changes of all other Macs, or `f` then a digit (up to 9 authors) keeps those of one of them.
- **`ctrl-r`**: on an account that other Macs share, the panel says the private title is seen by them too.

## Problems

The state of each account is in `config_sync_state.problem`, shown by `config-sync status`:

| Problem | What happens | What to do |
| --- | --- | --- |
| `folder_gone` | The folder was deleted on the server (from a webmail, for example). The Mac stops sharing for this account and does not create the folder again. | Deleting the folder is the way to stop sharing on every Mac. To start again, turn `config_sync` off then on. |
| `clock_ahead` | This Mac's clock is more than 5 minutes ahead of the server's: the other Macs would refuse its messages. Each one is deleted at once; its changes stay in the outbox and leave once the clock is right. | Set the Mac's clock. |
| `format_newer` | A message was written by a newer NiceMailer. This Mac applies what it understands and keeps sending its changes, but no longer compacts, which would lose what it cannot read. | Update NiceMailer. |
| `stock_too_big` | The stock would pass 8 MB. No compaction. | Report it: it should not happen. |

The page of the account in the app says them, with what to do; `config-sync status` and the core's log (`config sync <account>: …`) too.

## Stopping

- `config_sync = false` (`nicemailer account set <key> --no-share`): this Mac stops reading and writing. Its outbox is emptied; what it received stays, and so does `config_sync_author`, for a later start. The folder stays on the server for the others. Adding the account again later on this Mac turns the sharing on again, since the folder is there.
- Deleting the folder on the server: every Mac stops (`folder_gone`).

## Gmail

Gmail works with an app password ([accounts.md](accounts.md)), like any IMAP server, with two differences:

- **Deleting.** On Gmail, deleting a message from a folder only takes its label away: the message stays in All Mail. The messages a compaction or a refused clock deletes go to the Trash folder of the account instead (the folder with the role "deleted"; the server says it is Gmail by the capability `X-GM-EXT-1`), which Gmail empties after 30 days. An account whose Trash has no role keeps the plain deletion, and the old messages stay in All Mail: a few kilobytes each, a few dozen a month.
- **The folder** appears as a label `nicemailer-sync` in the webmail. Its messages are short mails from `NiceMailer <sync@nicemailer.invalid>` (with no `To` header), which a search of the webmail can find; NiceMailer never shows them.

Not tried yet on a real Gmail account: the test servers are Dovecot ones (see "Tests").

## Limits

- **Only the mailboxes this Mac has.** A decision taken on a mailbox reaches the Macs that have that mailbox and share its settings. A Mac that has only another mailbox of the same person does not get it: a decision received is not passed on to the other mailboxes of the Mac.
- **An address is published only where it was seen.** A decision on an address goes to a mailbox only if the address wrote to it or received mail from it there, so that colleagues sharing the work mailbox do not learn the private correspondents of each other. What was decided before (a decision, an acceptance, the rule of its domain, its groups) leaves with the first mail of the address in the mailbox (`config_sync_seen` remembers which were seen). That first mail may reach another Mac before the decision does, and go to its Quarantine; the next ones are sorted right.
- **Nothing is filed by a decision received.** The Mac that took the decision moved the mail; the other Macs see the moves through the mail sync. A mail that arrived in the Quarantine of a Mac before the decision reached it stays there.
- **Names are declared, not proven.** Anyone who can write in the mailbox can sign with any name (see "Authors").
- **The clocks.** A Mac whose clock is ahead by more than 5 minutes sends nothing until it is set (`clock_ahead`); one that is behind dates its changes too early: a change another Mac made a little before, and that this one had not received yet, may win over it. Each Mac still dates a change after everything it has seen, so it never loses against what it showed the user.
- **Turning it on again** sends the user's past choices in a first stock, with the automatic acceptances, checking each address attribute's last origin in `audit_log` (and falling back to the address row's `modified_by` only if the audit log was purged past `audit.retention_days`).
- **Undoing an author** gives back the values their changes replaced on this Mac, which may differ from what they replaced on their own.

## Diagnosing

1. `nicemailer config-sync status` (or the page of the account in the app): is the folder read, is there a problem, how many changes wait to leave, how many wait for their conversation, folder or group.
2. `nicemailer config-sync push` sends what waits and reads the folder at once, without waiting for the delays.
3. `nicemailer config-sync verify <key>` compares the server and this Mac; a `not_sent` or `not_applied` difference is a bug, worth reporting with the output of `--json`.
4. The core's log, `core.log` of the mailbox ([app-bundle.md](app-bundle.md)), has a line for each event of the sharing, starting with `config sync <account>:`: the folder created or gone, a message unreadable and why, a new author, the entries that were waiting and are now applied, the send at stop.

Every received change is in the History with its author (`f` then `o`).

## Tests

- `crates/nm-sync`: the format, the merge (property tests: any order, any repetition, the same result) and the checks.
- `crates/nm-store/tests/config_sync.rs`: the outbox filled by the triggers, the privacy filter, the first mail of an address, the automatic acceptances, the application of received entries, the entries waiting for their conversation, folder or group, the authors, the comparison with the server and the history of one author.
- `apps/NiceMailer/Tests/NiceMailerTests/ConfigSyncTests.swift`: the words, the page of an account, the choice when adding one, the alert and the History by author; `apps/NiceMailer/UITests/config-sync.uiscript` plays them with real clicks.
- `crates/nm-daemon/tests/config_sync_rpc.rs`, against the test Dovecot (`make imap-up`, `make imap-test`): two or three real cores on one mailbox. A new Mac added to a shared mailbox gets its roles and decisions before its correspondents and its first screening, needs an author, and sends nothing of its own; sharing turned on from the account settings writes a stock first, and turned off sends nothing more. An author is announced, refused, reverted and accepted again, and `verify` explains each difference; the methods refuse an account that does not share. Someone accepted because of an archive only one Mac has, and a decision taken before the first mail of its address, reach the other Mac. A decision, a title and a tombstone travel both ways; updates are compacted and a Mac that arrives later finds everything; the outbox leaves when the core stops; a clock ahead keeps its changes; a folder deleted elsewhere stops the sync for good; foreign, unreadable and newer messages are kept; two stocks are read together then replaced by one; a new UIDVALIDITY reads the folder again.

Not covered by the test servers: a server without UIDPLUS (both test servers have it; the core then finds its message by its subject and expunges the whole folder, where only NiceMailer deletes) and Gmail's trash.
