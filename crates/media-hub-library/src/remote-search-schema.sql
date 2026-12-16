-- Keep candidate retrieval independent of the provider and the normal
-- browser search. The title-only index is maintained by catalog writes.
CREATE VIRTUAL TABLE IF NOT EXISTS remote_title_index USING fts5(title, tokenize='trigram');
INSERT OR REPLACE INTO remote_title_index(rowid,title)
    SELECT rowid,title FROM media WHERE kind IN ('movie','series');
CREATE TRIGGER IF NOT EXISTS remote_title_insert AFTER INSERT ON media
    WHEN new.kind IN ('movie','series') BEGIN
    INSERT OR REPLACE INTO remote_title_index(rowid,title) VALUES(new.rowid,new.title);
END;
CREATE TRIGGER IF NOT EXISTS remote_title_delete AFTER DELETE ON media
    WHEN old.kind IN ('movie','series') BEGIN
    DELETE FROM remote_title_index WHERE rowid=old.rowid;
END;
CREATE TRIGGER IF NOT EXISTS remote_title_update AFTER UPDATE OF title,kind ON media
    WHEN old.title IS NOT new.title OR old.kind IS NOT new.kind BEGIN
    DELETE FROM remote_title_index WHERE rowid=old.rowid;
    INSERT INTO remote_title_index(rowid,title) SELECT new.rowid,new.title
        WHERE new.kind IN ('movie','series');
END;
PRAGMA user_version=23;
