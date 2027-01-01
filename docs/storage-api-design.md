# Optional read-only storage API

**Disabled by default.** The game child opens no query socket, reader or worker
when disabled. Live worlds keep the configured player store open.
Player summaries use the committed GUID index in CP05 or a separate read-only
connection in SQLite mode. Content queries pin one accepted immutable pack
generation. The standalone CP04 worker also has a summary provider. No provider
accepts arbitrary SQL or file paths.

## Configuration

The implementation binds only to loopback. These are the defaults in
`server.toml`. To opt in, enable the service and at least one resource.
The port must be nonzero.

```toml
[storage_api]
enabled = false
bind_address = "127.0.0.1:8082"
content = false
player_summaries = false
credentials_file = "state/storage-api/clients.toml"
```

Each client needs its own 32 random bytes encoded as 64 lowercase hexadecimal
characters. Provision the file outside the game database in a private directory.
Use mode 0700 for the directory and 0600 for the file on Unix. The placeholder
below is deliberately invalid. Restart the game child after changing grants.
Native Windows ACL checks are unsupported and enabled startup fails there.

```toml
version = 1
[[clients]]
token = "<replace with a private random token>"
content = true
players = [4294967297]
```

The file supports 1–32 clients and up to 256 durable player GUIDs per client.
Omitting a resource denies it. Host cookies, game accounts and chat tokens
grant no access. Send the token only in the `Authorization: Bearer <token>`
header. Do not expose plaintext HTTP to a network. An encrypted proxy or
private tunnel for remote hosts remains a deployment design, untested here.

## Version 1

Only GET requests without a body are accepted. Responses are JSON with
`Cache-Control: no-store`. GUIDs, committed versions and revisions are decimal
strings. Never use the 32-bit game alias as a durable player GUID.

| Path | Grant | Returned fields |
| --- | --- | --- |
| `/v1/content/head` | content | revision, manifest_hash |
| `/v1/content/weenies/{wcid}` | content | revision, wcid, class_name, weenie_type |
| `/v1/content/weenies?limit=32` | content | revision, manifest_hash, items, after_wcid |
| `/v1/players/{guid}/summary` | explicit GUID | guid, name, version |

Only committed summaries are visible. Pending deletions and retired characters
are excluded. Dirty in-memory changes may still be waiting to save. There is
no player enumeration, inventory access, account disclosure or write route.

For the next page send both `manifest_hash` and `after_wcid` from the last
response. Stop when the cursor is null. Tombstones may produce an empty page
with a continuing cursor. A manifest change returns 409, so restart the scan.
Each physical segment and the merged page have a 2 MiB input budget and
a limit of 1–64 keys. Oversized records or responses return 413.

The listener admits eight connections, 8 KiB HTTP buffers, up to 32 headers,
and a two-second connection deadline. Each token has five requests per second
and burst ten. One worker handles an eight-entry queue with a 250 ms response
deadline. Queries are shed under save pressure. A timed-out blocking read
keeps its worker until completion. Invalid input returns 400, missing or bad
credentials 401, insufficient scope 403, unavailable or ungranted IDs 404,
unsupported methods 405, rate limiting 429 and overload or failure 503.

Implementation lives in [routing](../crates/application/bace-admin/src/storage.rs)
and [runtime providers](../crates/application/bace-runtime/src/storage_api.rs).
Load testing with real clients and validation of remote transport are outstanding.
