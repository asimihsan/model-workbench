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
