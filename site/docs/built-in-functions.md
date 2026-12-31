# Built-in types and functions

Use a set to ask which items are present, a sequence to keep their order,
a map to associate a value with each key, and a relation to connect items.
The functions on this page operate on those values. The temporal operators
describe a separate kind of question about what happens over time.

## Types

| Type | Values and use |
| --- | --- |
| `Bool` | `true` or `false`. Use it for a condition or a policy choice. |
| `Nat` | A nonnegative integer. Literals fit in an unsigned 32-bit integer. `Nat` itself has no enumerable domain. For example, `length(queue)` returns a `Nat`. |
| `Set<T>` | Unordered, distinct values of type `T`. Use `{}` for an empty set where the element type is known. |
| `Seq<T, N>` | Up to `N` values of type `T`, in order, with duplicates allowed. `N` is an unsigned 32-bit integer literal. A sequence literal needs an expected type, as in `pending == [First, Second]` when `pending` has type `Seq<Job, 2>`. Write `[]` for an empty sequence. |
| `TotalMap<K, V>` | Exactly one value of type `V` for each key in `K`. Read a value with `m[key]`. |
| `Rel<A, B, ...>` | A set of tuples with two or more columns. For example, `Rel<Package, Package>` represents directed dependency edges. |

## Membership, sets, and maps

| Call | Result |
| --- | --- |
| `contains(collection, item)` | True when the set or sequence contains `item`. Equivalent to `item in collection`. |
| `subset(a, b)` | True when every element of set `a` belongs to set `b`. Equality counts. An empty set is a subset of every set of the same type. |
| `cardinality(s)` | A `Nat` counting the distinct elements of set `s`. Relations count distinct tuples. |
| `exactlyOne(s)` | True when set `s` has one element. |
| `atMostOne(s)` | True when set `s` is empty or has one element. |
| `put(m, key, value)` | A total map with the given value at `key` and the old values at all other keys. Use an assignment such as `status := put(status, job, Done)` to change a state variable. |

Use `any job in Job: status[job] == Failed` to ask whether at
least one job in the finite `Job` scope failed. The quantifier is `any`. An identifier
named `exists` is still valid.


`cardinality` evaluates its argument under the ordinary work and value-size
limits, then reads the set's stored size. The ordinary evaluator charges for
the call and its argument. The existing per-value limit bounds the count
well within the natural numbers available on native and browser builds.
A typed empty set returns zero.
A repeated value contributes once; `length` counts each occurrence in a
sequence. A literal empty set needs an element type from its context.
For example, compare `cardinality(votes)` with a quorum threshold after
declaring `votes: Set<Replica>`.

```text
model QuorumSize {
  enum Replica { A, B, C, D, E, F }
  const votes: Set<Replica>
  predicate Ready = 3 < cardinality(votes)
  scenario Enough { bind votes = {A, B, C, D} }
  scenario Waiting { bind votes = {A, B, C} }
  scenario Empty { bind votes = {} }
  find instance Ready in Enough expect found
  find instance Ready in Waiting expect not_found
  find instance Ready in Empty expect not_found
}
```

`cardinality` is reserved for built-in calls and cannot name an enum
variant. Existing helper functions keep their usual precedence.

## Relations and unique rows

| Call | Result |
| --- | --- |
| `reachable(edges, start)` | The set of vertices reachable from `start` along at least one directed edge. The result includes `start` only if a directed cycle leads back to it. |
| `acyclic(edges)` | True when the directed relation has no cycle. A self-edge counts as a cycle. |
| `allDistinct(m1, ..., mn)` | True when the tuple `(m1[k], ..., mn[k])` is unique for each key `k`. Supply one or more total maps with the same key type. The value types can differ. |

`reachable` and `acyclic` take binary relations whose two columns use
the same atom type. In this package example, two packages can share the
name `Lib` because their versions differ. The application reaches the
runtime through the library. The negative scenarios repeat a name and
version pair or add an edge back to the application.

```text
model PackageIdentity {
  sig Package
  enum Name { App, Lib }
  enum Version { V1, V2 }

  const name: TotalMap<Package, Name>
  const version: TotalMap<Package, Version>
  const dependsOn: Rel<Package, Package>
  const root: Package
  const runtime: Package

  predicate ValidIdentity =
    allDistinct(name, version)
    and acyclic(dependsOn)
    and contains(reachable(dependsOn, root), runtime)
    and subset(reachable(dependsOn, root), {p in Package | p != root})
    and exactlyOne({p in Package | name[p] == App})
    and atMostOne({p in Package | name[p] == Lib and version[p] == V2})

  fn upgraded(): TotalMap<Package, Version> = put(version, root, V2)
  predicate RootIsReachable = contains(reachable(dependsOn, root), root)
  predicate UpdatePreservesOtherPackages =
    upgraded()[root] == V2
    and (all p in Package: p != root implies upgraded()[p] == version[p])

  scenario Example {
    scope Package = {app, library, engine}
    bind name = {app: App, library: Lib, engine: Lib}
    bind version = {app: V1, library: V1, engine: V2}
    bind dependsOn = {(app, library), (library, engine)}
    bind root = app
    bind runtime = engine
  }

  scenario DuplicateVersion extends Example {
    bind version = {app: V1, library: V1, engine: V1}
  }

  scenario Cycle extends Example {
    bind dependsOn = {(app, library), (library, engine), (engine, app)}
  }

  find instance ValidIdentity in Example expect found
  find instance ValidIdentity in DuplicateVersion expect not_found
  find instance ValidIdentity in Cycle expect not_found
  find instance RootIsReachable in Example expect not_found
  find instance RootIsReachable in Cycle expect found
  find instance UpdatePreservesOtherPackages in Example expect found
}
```

## Sequences and queues

| Call | Result |
| --- | --- |
| `length(s)` | The number of entries in sequence `s`, including duplicates. An empty sequence has length zero. |
| `head(s)` | The first entry in `s`. An empty sequence causes an evaluation error. |
| `queueHasRoom(s)` | True when the length of `s` is below its declared capacity. |
| `append(s, item)` | A sequence with `item` added at the end. A full sequence causes an evaluation error. |
| `queueCanTake(s, item, fifo)` | With `fifo = true`, tests whether `item` is at the front. With `fifo = false`, tests membership anywhere in the sequence. Both tests return false on an empty sequence. |
| `removeFirst(s, item)` | A sequence with the earliest occurrence of `item` removed. Later copies and the order of other entries remain. An absent item causes an evaluation error. |

Use `length(s) != 0 and head(s) == item` when only the front matters.
The Boolean guard skips the call to `head` on an empty sequence. Use
`queueHasRoom` before `append` and `queueCanTake` before `removeFirst`
when an action models delivery from a bounded queue.

(retry-window)=
### Can a retry hide behind another request?

A worker keeps the oldest request in the queue until it finishes.
When a second request waits, a timer can put the oldest one at the back
as well. With two slots, this invariant detects every duplicate.

```text
invariant NoEqualPair =
  all r in Request:
    pending != [r, r]
```

The queue now has three slots. Predict whether the rule will catch a
duplicate. Run the checks here and step through the replay.

```{raw} html
<section id="retry-lab" aria-label="Retry window" hidden>
  <div class="fence-controls">
    <button type="button" id="retry-run">Check both retry policies</button>
    <button type="button" id="retry-stop" hidden>Cancel</button>
  </div>
  <p role="status"></p>
  <div id="retry-result" hidden>
    <p tabindex="-1"></p>
    <div class="fence-controls">
      <button type="button" id="retry-back">Previous step</button>
      <button type="button" id="retry-next">Next step</button>
    </div>
    <div aria-live="polite" aria-atomic="true">
      <p id="retry-step"></p>
      <ol aria-label="Pending requests, front first"></ol>
      <p id="retry-finding"></p>
    </div>
    <p><strong>All five checks</strong></p>
    <ul aria-label="Check results"></ul>
  </div>
</section>
```

```{raw} html
<details id="retry-explanation"><summary>Explain the failure and the repair</summary>
```

After submitting A and B, a timeout can leave `[A, B, A]`. The
two-entry pattern misses both copies of A. To test any queue length,
remove the first copy in the expression and look for another.

```text
invariant OnePendingCopy =
  all r in Request:
    contains(pending, r) implies
      not contains(
        removeFirst(pending, r), r)
```

The guard protects the call when `r` is absent. Evaluating the expression
leaves the actual queue unchanged. Retrying in place preserves the
guarantee in this model. It does not establish that a worker eventually
finishes or that an external effect happens only once.

```{raw} html
</details>
```

For offline use, {download}`download the Retry Window model <retry_window.model>`
and run `model-workbench check retry_window.model --all`.

### Find an out-of-order delivery

The first job is waiting when the second arrives. A set of pending
jobs could tell you that both jobs were admitted. This model can also
ask whether the second job can overtake the first. Compare first-in, first-out
(FIFO) delivery with a policy that can take any pending job.

```text
model JobQueue {
  enum Job { First, Second }
  const fifo: Bool
  var pending: Seq<Job, 2>
  var finished: Set<Job>

  init { pending == [First] and finished == {} }

  action submitSecond() when queueHasRoom(pending)
    and not contains(pending, Second) and not contains(finished, Second) {
    pending := append(pending, Second)
  }

  action take(job: Job) when queueCanTake(pending, job, fifo) {
    pending := removeFirst(pending, job)
    finished := finished union {job}
  }

  predicate FirstIsAtFront = length(pending) != 0 and head(pending) == First
  invariant InOrder = contains(finished, Second) implies contains(finished, First)
  temporal EventuallyServed =
    all job in Job: always(contains(pending, job) implies eventually(contains(finished, job)))

  scenario Reorderable { bind fifo = false }
  scenario FIFO { bind fifo = true }
  scenario Scheduled extends FIFO {
    assume all job in Job: weak_fair(take(job))
  }
  scenario StronglyScheduled extends FIFO {
    assume all job in Job: strong_fair(take(job))
  }

  find reachable FirstIsAtFront in FIFO expect found
  check InOrder in Reorderable expect violation
  check InOrder in FIFO expect holds
  check EventuallyServed in FIFO expect violation
  check EventuallyServed in Scheduled expect holds
  check EventuallyServed in StronglyScheduled expect holds
}
```

Save the example as `queue.model` and run the declared checks.

For the commands below, [use the CLI from your checkout](getting-started.md#session-cli).

```sh
model-workbench check queue.model --all
```

In `Reorderable`, the failing order is `submitSecond()` followed by
`take(Second)`. In `FIFO`, the second call is disabled while the first
job is waiting. FIFO preserves delivery order. The progress check
requires the scheduling assumption too.

## Temporal operators and fairness

| Form | Meaning |
| --- | --- |
| `always(P implies eventually(Q))` | Workbench checks this response form in a `temporal` declaration. At every position where `P` holds, `Q` must hold at that position or a later one. An outer `all` checks the response for each bound value of a declared signature or enum. |
| `eventually(Q)` | A response obligation within the form above. The current position can satisfy it. |
| `assume weak_fair(action(args))` | Requires infinitely many occurrences if the action stays enabled from some point onward. Use it when a waiting job stays eligible for service. |
| `assume strong_fair(action(args))` | Requires infinitely many occurrences if the action is enabled infinitely often. Use it when an action gets recurring opportunities that can close before it runs. |

An action is enabled for fairness when it has a state-changing successor.
A state-changing step counts as an occurrence when its source and
destination satisfy the named action with the supplied arguments, even
if the witness records a different label for that step. The arguments
can use constants and outer bindings. In the queue example,
`all job in Job` gives each job its own fairness requirement.
The [Fair Lock model](models/fair-lock.md) shows why repeatedly
enabled actions can require strong fairness.
