"""Makes the cookie databases the tests read. Every site and value in them is made up.

    python crates/lists/tests/data/make.py
"""

import pathlib
import shutil
import sqlite3

HERE = pathlib.Path(__file__).parent


def made(name, *pragmas):
    path = HERE / name
    for end in ("", "-wal", "-shm", "-journal"):
        path.with_name(name + end).unlink(missing_ok=True)
    db = sqlite3.connect(path, isolation_level=None)
    for pragma in pragmas:
        db.execute("PRAGMA " + pragma)
    return path, db


# As Chromium's: small pages, so that the table has pages below pages and rows that go on elsewhere.
path, db = made("chromium.sqlite", "page_size=512")
db.execute("CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR)")
db.execute(
    "CREATE TABLE cookies(creation_utc INTEGER NOT NULL,host_key TEXT NOT NULL,"
    "top_frame_site_key TEXT NOT NULL,name TEXT NOT NULL,value TEXT NOT NULL,"
    "encrypted_value BLOB NOT NULL,path TEXT NOT NULL,expires_utc INTEGER NOT NULL)"
)
db.execute("CREATE UNIQUE INDEX one ON cookies(host_key, name, path)")
db.execute("BEGIN")
for n in range(120):
    db.execute(
        "INSERT INTO cookies VALUES (?,?,'','id','',?,'/',?)",
        (13_300_000_000_000_000 + n, f"site{n:03}.example", b"v" * (n * 13 % 900), n),
    )
db.execute("DELETE FROM cookies WHERE host_key = 'site007.example'")
db.execute("COMMIT")
db.close()

# As Firefox's, while it runs: the newest changes wait in the log.
path, db = made("firefox.sqlite", "journal_mode=wal", "wal_autocheckpoint=0")
db.execute(
    "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '',"
    " name TEXT, value TEXT, host TEXT, path TEXT, CONSTRAINT moz_uniqueid UNIQUE (name, host))"
)
add = "INSERT INTO moz_cookies (name, value, host, path) VALUES ('id', 'v', ?, '/')"
db.execute(add, (".old.example",))
db.execute(add, ("gone.example",))
db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
db.execute("DELETE FROM moz_cookies WHERE host = 'gone.example'")
db.execute(add, ("new.example",))
for end in ("", "-wal"):
    shutil.copy(str(path) + end, HERE / ("copy" + end))
db.close()
for end in ("", "-wal"):
    (HERE / ("copy" + end)).replace(str(path) + end)
path.with_name(path.name + "-shm").unlink(missing_ok=True)

# Text in two bytes for each letter.
path, db = made("wide.sqlite", "encoding='UTF-16le'")
db.execute("CREATE TABLE cookies([creation_utc] INTEGER, \"host_key\" TEXT)")
db.execute("INSERT INTO cookies VALUES (1, 'bücher.example')")
db.close()
