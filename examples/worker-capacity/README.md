# Assign every job to one worker

Seven jobs each need one slot. A worker can take at most one job.
The model compares what happens when a pool can borrow a worker,
requires local eligibility, or adds a local slot.

| Scenario | Legal assignments | Entirely local |
| --- | ---: | ---: |
| BorrowAllowed | 40,320 | 0 |
| LocalOnly | 0 | 0 |
| EnoughCapacity | 40,320 | 5,040 |
| AddCapacity | 5,040 | 5,040 |

Adding a slot permits a local plan even when borrowing remains allowed.
Requiring local eligibility after adding the slot makes every legal
plan local. The six-slot policy with borrowing forbidden has no plan.

Run the ordinary check entry point with the owned solver.

```sh
model-workbench check examples/worker-capacity/worker_capacity.model \
  --scenario AddCapacity --property NoBorrowedWorker --solver owned \
  --work-limit 50000000 --proof-out capacity-proof.json --json
```

The target proof rules out a plan that borrows. Workbench also verifies
one legal local plan against the model. The complete model admits
exactly the workers in the declared scope and gives each one slot.
