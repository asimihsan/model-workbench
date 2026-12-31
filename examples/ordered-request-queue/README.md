# Can a request be queued twice?

A service accepts requests into a bounded FIFO. Clients can retry a
submission before the service delivers it. The model follows three
request identities and two queue slots.

Run the checks from the repository root.

```sh
model=examples/ordered-request-queue/ordered_request_queue.model
model-workbench check "$model" --scenario Open --property NoDuplicates
model-workbench check "$model" --scenario Deduplicated --property NoDuplicates
```

The open policy admits the same request twice in two submissions.
The deduplicated policy rejects submissions for requests already in
the queue. The intake desk can also pause submissions through a fixed
desk policy map, independently of which request is submitted. Delivery always removes the first request.

## Compare ordinary and symmetric exploration

The experimental Lab command can treat the anonymous request identities
as interchangeable. It checks that renaming preserves the initial
state, action guards and updates, and the selected invariant. A
representative still preserves the order of requests in its queue.

With the system-allocator Lab built with `behavioral-reduction-study`,
run the two modes on the same model and work limit.

```sh
model-workbench-lab projection ordinary "$model" Open WithinCapacity 1000000
model-workbench-lab projection ordered "$model" Open WithinCapacity 1000000 Request
model-workbench-lab projection ordered "$model" Open NoDuplicates 1000000 Request
```

The open capacity check has 13 labeled states and four symmetry
representatives. The open duplicate check still finds the two
submissions with the same request identity. The Lab checks that
concrete execution with the ordinary evaluator before reporting a
violation.

## Follow requests through more than one stage

In [the request lifecycle](request_lifecycle.model), a waiting request
becomes ready by removing its old record and adding the new record to
the tail. This works even when the queue starts full. The transition
guard establishes that the old record is present, and removing it
makes space for the replacement.

```sh
lifecycle=examples/ordered-request-queue/request_lifecycle.model
model-workbench-lab projection ordinary "$lifecycle" Anonymous OneStagePerRequest 1000000
model-workbench-lab projection ordered "$lifecycle" Anonymous OneStagePerRequest 1000000 Request
```

The ordinary check explores 31 states. The symmetry study uses seven
representatives. Changing the removed record to a different stage or
identity can make removal fail, so the certificate checks that the guard
establishes membership for the same record.

## Does the guarantee survive a third slot?

A worker starts the oldest request and leaves it in the queue until
delivery. A timer fires while another request waits. Should the timer
append the oldest request again or retry it in place?

```sh
model=examples/ordered-request-queue/retry_window.model
model-workbench check "$model" --all
```

Read the first two results together. In Requeue, submit A, submit B
and time out A. The queue now contains `[A, B, A]`. The old test
`pending != [r, r]` holds for every request because the queue has
three entries. Delivering A leaves `[B, A]`, so even waiting for the
queue to shrink never exposes an equal pair.

`OnePendingCopy` asks whether removing the first copy leaves another
copy anywhere in the queue. The membership guard matters because
`removeFirst` would fail for an absent request. The counterexample
takes three steps. In KeepPosition, the timer can still fire. The
`retryCurrent` action leaves the existing entry in place and
`OnePendingCopy` holds.

The final two checks show how to guard a read of the front and an
append. The model covers four identities and three slots. It says
nothing about how often a worker applies an effect after delivery.
