-- Two mails screened together into Paperwork on arrival (history.uiscript),
-- as reception writes them (`reception.rs`, `screen`): for each mail, the
-- decision (`screen`) then the move it makes (`move`, reason `screen`). The
-- History screen shows one row for both mails, "Sorted into Paperwork",
-- and never the moves (`tracabilite.md`, section 6, "Tri à la réception").
-- A minute before the scenario starts, so below what it does itself.
INSERT INTO audit_log (date_created, created_by, entity, entity_id, action, detail) VALUES
    (unixepoch() - 60, 'core', 'message', 1, 'screen',
     '{"folder":"paperwork","rule":"address","verdict":"pass","suspect":false,"folder_missing":false,"dry_run":false}'),
    (unixepoch() - 60, 'core', 'message', 1, 'move',
     '{"before":{"folder_id":1},"after":{"folder_id":2},"reason":"screen"}'),
    (unixepoch() - 60, 'core', 'message', 2, 'screen',
     '{"folder":"paperwork","rule":"address","verdict":"pass","suspect":false,"folder_missing":false,"dry_run":false}'),
    (unixepoch() - 60, 'core', 'message', 2, 'move',
     '{"before":{"folder_id":1},"after":{"folder_id":2},"reason":"screen"}');
