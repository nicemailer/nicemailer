-- The mail received from example.org is authenticated (images-thread.uiscript):
-- an import never is, and the images mode is applied by itself to
-- authenticated mail only. The mbox is imported after this file runs, so a
-- trigger marks each mail as it comes. The user's own mail stays as
-- imported: a sent mail has no authentication result.
CREATE TRIGGER images_thread_authenticated AFTER INSERT ON message WHEN NEW.from_addr LIKE '%@example.org'
BEGIN
    UPDATE message SET auth_result = 'pass' WHERE id = NEW.id;
END;
