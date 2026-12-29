# Lock fairness

```{workbench-examples} fair-lock
```

## Counting acquisitions while a client waits

Once Alice requests the lock, strong fairness guarantees she eventually
acquires it. Bob can still request, acquire and release the lock any
finite number of times first.
One acquisition suffices when Alice acquires immediately after requesting
the lock. There is no finite upper bound on the number of acquisitions
before hers.

The Core Rust API `PinnedResponse::operation_cost` counts selected actions
on finite paths up to the first response. Its Fair Lock regression finds
the same counts under both fairness policies. The temporal check reports
starvation under weak fairness and establishes eventual acquisition under
strong fairness. Operation counts describe modeled actions. Elapsed time
requires separate evidence from an implementation.
