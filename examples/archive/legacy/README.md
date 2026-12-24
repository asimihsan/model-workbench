# Legacy source compatibility controls

These package and rack examples preserve the exact source bytes from before their models adopted the `allDistinct` and `acyclic` primitives. The package v1 trace uses the original inferred source and first deterministic invariant failure. It replays at **1,398 semantic work units**, cuts off at **1,397**, and is rejected against the migrated source because its source digest differs.

`archived_sources` compares original and migrated verdicts, states, named edges and admitted instance counts. Rollback/retry sources retain their existing regression and archived v1 replay checks.
