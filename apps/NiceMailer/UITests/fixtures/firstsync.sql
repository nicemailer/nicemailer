-- An IMAP account just added, whose folders were never synchronized
-- (`folder.date_last_sync` empty): its Inbox waits for the archiving of
-- its old mail, then for its headers (firstsync.uiscript). Fixed ids, so
-- that the scenario's events name them. Not in accounts.toml: no worker
-- ever connects it, the scenario plays the core's events itself.
INSERT INTO account (id, config_key, kind, created_by, modified_by, position)
VALUES (50, 'office', 'imap', 'core', 'core', 9);
INSERT INTO folder (id, account_id, path, role, created_by, modified_by) VALUES
    (5001, 50, 'INBOX', 'inbox', 'core', 'core'),
    (5002, 50, 'Archive', 'archive', 'core', 'core'),
    (5003, 50, 'Sent', 'sent', 'core', 'core');
