# Canceling a request for a shared lease

Several workers share a resource that can serve one worker at a time.
A worker requests a lease, claims it when the resource is free, and
releases it after use. A waiting worker can also withdraw its request.

The faulty policy marks the resource available when any waiting worker
cancels. That can admit a second owner while the first is still using
the resource. Compare the verdicts, then inspect the shortest failing
order for the faulty policy.

```sh
model-workbench check examples/lease-cancellation/lease_cancellation.model --all
model-workbench check examples/lease-cancellation/lease_cancellation.model \
  --scenario Broken --property Exclusive
```

## Check the symmetry study

In the anonymous scope, renaming the workers everywhere preserves the
rules and the exclusivity invariant. The study compares a labeled
search with one that explores a representative of each group of
equivalent states. Cancellation history belongs to the worker, so a
rename must move each worker's phase and history together.

The bounded test compares every group of equivalent states from a
direct-state oracle, including its outgoing actions and successor
groups. It also verifies that a counterexample from the reduced search
strictly replays in the labeled engine. The named case singles out the
lead worker, so the anonymous reduction refuses it.

```sh
mise exec -- cargo test --locked -p model-workbench \
  --features safety-orbit-study --test lease_cancellation
```
