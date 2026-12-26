# Compare traffic cutover policies

Suppose a service can pause its writer and freeze its router during a
traffic switch. A request that follows an older cached route can see
mixed epochs if only one of those controls is active. Pausing both
restores consistency in this model.

Run the four switch assignments with and without a stale cache.

```sh
cargo run --locked -p model-workbench --example policy_sweep -- cutover-evidence
```

Use a fresh output directory. The report identifies the environment,
switch order, and verdict for each assignment. It also records the
inclusion boundaries. An assignment includes another when it enables
all the same switches. A minimal hold has no holding strict subset in
the same environment. A maximal violation has no violating strict
superset. An unresolved verdict can leave either boundary uncertain.

With a stale cache, enabling either switch alone violates the invariant.
Enabling both holds. Replay a saved violation against the emitted model.

```sh
model-workbench replay cutover-evidence/cutover.model   cutover-evidence/Cache1Mask1.trace.json
```
