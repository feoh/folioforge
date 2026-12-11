# Empty-heading link oracle (Pandoc 3.14)

Pinned executable SHA-256: `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899` (archive SHA-256: `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`).

Probe input: an empty level-1 heading with identifier `empty`, followed by a link labeled `target` whose URL is `#empty`. Pandoc 3.14 standalone ICML emits no `HyperlinkTextDestination` for that empty heading; the link has a `HyperlinkTextSource` and hyperlink targeting `HyperlinkTextDestination/#empty`, but no matching destination object. This observed unresolved reference is intentionally documented as oracle behavior only and must not weaken the structural ICML validator.
