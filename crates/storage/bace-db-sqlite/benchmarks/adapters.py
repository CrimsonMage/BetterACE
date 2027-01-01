"""Disposable DB-API stores for the synthetic owner-save benchmark."""

import os
import sqlite3
import uuid
from contextlib import closing


def connect(engine, directory):
    if engine == "sqlite-dbapi":
        db = sqlite3.connect(directory / "probe.db", isolation_level=None)
        try:
            if db.execute("PRAGMA journal_mode=WAL").fetchone()[0] != "wal":
                raise RuntimeError("SQLite WAL unavailable")
            db.execute("PRAGMA synchronous=FULL")
            return db
        except BaseException:
            db.close()
            raise

    database = os.getenv("BACE_BENCH_DATABASE")
    if not database:
        raise ValueError("Set BACE_BENCH_DATABASE to a disposable database")
    args = {
        "host": os.getenv("BACE_BENCH_HOST", "localhost"),
        "user": os.environ["BACE_BENCH_USER"],
        "password": os.getenv("BACE_BENCH_PASSWORD", ""),
        "connect_timeout": 10,
        "autocommit": True,
    }
    if port := os.getenv("BACE_BENCH_PORT"):
        args["port"] = int(port)
    socket = os.getenv("BACE_BENCH_SOCKET")
    if engine == "postgres":
        import psycopg

        if socket:
            args["host"] = socket
        db = psycopg.connect(dbname=database, **args)
    elif engine in ("mysql", "mariadb"):
        import pymysql

        db = pymysql.connect(database=database, unix_socket=socket, **args)
    else:
        raise ValueError("Unknown engine")
    try:
        with closing(db.cursor()) as cursor:
            if engine == "postgres":
                cursor.execute("SHOW fsync")
                if cursor.fetchone()[0] != "on":
                    raise RuntimeError("PostgreSQL requires fsync=on")
                cursor.execute("SHOW synchronous_commit")
                if cursor.fetchone()[0] == "off":
                    raise RuntimeError("PostgreSQL requires synchronous commit")
            else:
                cursor.execute("SELECT @@innodb_flush_log_at_trx_commit")
                if cursor.fetchone()[0] != 1:
                    raise RuntimeError("Require innodb_flush_log_at_trx_commit=1")
        return db
    except BaseException:
        db.close()
        raise


class Store:
    """One indexed table. Identifiers are generated here, values always bound."""

    def __init__(self, engine, directory):
        self.engine = engine
        self.directory = directory
        self.table = "bace_probe_" + uuid.uuid4().hex
        self.created = False
        self.db = connect(engine, directory)
        self.param = "?" if engine == "sqlite-dbapi" else "%s"
        self.begin = "BEGIN IMMEDIATE" if engine == "sqlite-dbapi" else "BEGIN"

    def seed(self, rows):
        blob = {"postgres": "BYTEA", "sqlite-dbapi": "BLOB"}.get(
            self.engine, "MEDIUMBLOB"
        )
        suffix = " ENGINE=InnoDB" if self.engine in ("mysql", "mariadb") else ""
        with closing(self.db.cursor()) as cursor:
            cursor.execute(
                f"CREATE TABLE {self.table} (owner_id BIGINT NOT NULL, "
                f"object_id BIGINT PRIMARY KEY, revision BIGINT NOT NULL, "
                f"payload {blob} NOT NULL){suffix}"
            )
            self.created = True
            cursor.execute(
                f"CREATE INDEX ix_{self.table} ON {self.table}(owner_id,object_id)"
            )
            cursor.execute(self.begin)
            try:
                slots = ",".join([self.param] * 4)
                cursor.executemany(f"INSERT INTO {self.table} VALUES ({slots})", rows)
                cursor.execute("COMMIT")
            except BaseException:
                cursor.execute("ROLLBACK")
                raise

    def commit(self, group):
        p = self.param
        update = (
            f"UPDATE {self.table} SET payload={p},revision=revision+1 "
            f"WHERE object_id={p} AND revision={p}"
        )
        values = [
            (payload, key, version)
            for batch in group
            for key, version, payload in batch
        ]
        with closing(self.db.cursor()) as cursor:
            cursor.execute(self.begin)
            try:
                cursor.executemany(update, values)
                if cursor.rowcount != len(values):
                    cursor.execute("ROLLBACK")
                    return False
                cursor.execute("COMMIT")
                return True
            except BaseException:
                cursor.execute("ROLLBACK")
                raise

    def read(self, owner):
        with closing(self.db.cursor()) as cursor:
            cursor.execute(
                f"SELECT object_id,revision,payload FROM {self.table} "
                f"WHERE owner_id={self.param} ORDER BY object_id LIMIT 4",
                (owner,),
            )
            return [
                (key, version, bytes(payload))
                for key, version, payload in cursor.fetchall()
            ]

    def reopen(self):
        self.db.close()
        self.db = connect(self.engine, self.directory)

    def close(self):
        try:
            if self.created:
                with closing(self.db.cursor()) as cursor:
                    cursor.execute(f"DROP TABLE {self.table}")
                self.created = False
        finally:
            self.db.close()
