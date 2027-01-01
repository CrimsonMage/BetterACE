# bace-types

Status: implemented.

IDs, numeric property identifiers and shared primitives.

`EntityId` is the 32-bit retail object alias. `ObjectGuid` is the server's
64-bit identity. `ObjectIdentity` holds the exact pair supplied by the owning
registry. Retail codecs use the alias field. Server code validates the pair at
the owner boundary before adopting retained work.

See root ARCHITECTURE.md and AGENTS.md for MUST rules.
