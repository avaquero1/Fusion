# Engineering history

`REVIEW.md` and `ARCHITECTURE.md` describe the original single-crate
prototype of Fusion: a full code review with a parity checklist and an IPC
inventory, and a walkthrough of how that prototype was put together.
`NEW-ARCHITECTURE.md` is the design the current five-crate workspace was built
against — crate boundaries, the `Repo` / `Provider` / `EventSink` seams, the
migration plan and the test strategy.

All three predate version 1.1.0 and are kept as engineering history rather
than as current documentation. Where they disagree with the code, the code and
[`SPEC.md`](../SPEC.md) (which carries a deviations log) are authoritative; the
per-release changes are in [`CHANGELOG.md`](../CHANGELOG.md) and the release
notes next to this file.
