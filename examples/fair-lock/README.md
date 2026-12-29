# Can one client wait forever for a lock?

Two clients share a lock. A client must acquire it before entering a
critical section, where only one client can run at a time. A waiting client
can acquire the lock when it is free. If the other client keeps winning,
does the waiting client ever get a turn?

In the [model](fair_lock.model), weak fairness requires an action that
stays enabled to eventually run. The waiting client's acquire action is
enabled whenever the lock is free, then disabled when the other client
takes it. Strong fairness also covers an action that keeps becoming
enabled.

## Compare the scheduling assumptions

From the repository root, run the contrast on the bundled model.

```sh
cargo build --release -p model-workbench-cli
target/release/model-workbench contrast examples/fair-lock/fair_lock.model \
  --property NoStarvation --baseline Weak --alternative Strong
```

The report identifies the acquire obligation that rejects the selected
weak-fair loop. It also reports a separate holding check for `Strong`
across eight reachable states. The first result explains what happens to
one execution. The second covers the two-client model under its strong
fairness assumptions.

See the [Fair Lock contrast guide](../../site/docs/how-to.md#explain-what-rules-out-a-counterexample) and
the [worked examples catalog](../catalog.json).

## Check whether the guarantee covers both clients

The [coverage controls](coverage-controls.model) ask three versions of
the starvation question. One covers both clients, one covers only Alice,
and one checks Alice once for each client binding. Under strong fairness,
all three hold. Can coverage tell them apart?

```sh
target/release/model-workbench quality examples/fair-lock/coverage-controls.model \
  examples/fair-lock/coverage-probes.json
```

The command exits with status 1 because `AliceOnly` has only one
pending binding. The full guarantee and `AliceTwice` each have two
pending bindings and six reachable waiting cases, so both pass.

Now disable Bob's acquisition while still letting him request the lock.
Run the named fault and compare which properties detect it.

```sh
evidence=$(mktemp -d)
cargo run --release -p model-workbench --example mutation_matrix -- \
  examples/fair-lock/coverage-controls.model \
  examples/fair-lock/coverage-mutations.json "$evidence/results"
target/release/model-workbench replay "$evidence/results/model.model" \
  "$evidence/results/bob_cannot_acquire/NoStarvation-mutant.json"
```

`NoStarvation` detects the fault. The replay shows Bob waiting in a fair
loop because his acquisition can never become enabled. `AliceTwice`
still holds and passes the pending binding check. Mutual exclusion also
holds. These results apply to the two-client model and its declared
fairness assumptions.

## Require the response for each client

For this direct map lookup, ask Workbench to check which client's phase
appears in the trigger and response.

```sh
target/release/model-workbench quality examples/fair-lock/coverage-controls.model \
  examples/fair-lock/entity-coverage.json
```

`NoStarvation` compares the selected client's phase with `Waiting` and
`Critical`. `AliceTwice` compares Alice's phase both times. The command
exits with status 1 because the duplicate fails the entity expectation,
even though its pending counts still agree. The targeted acquisition
fault above independently demonstrates the missing progress guarantee.

## Count acquisitions before Alice gets the lock

The Rust API can answer a separate question about the completed paths.
How many acquisitions occur between Alice beginning to wait and her
getting the lock? This example counts every acquisition, including
Alice's. The minimum is one. The maximum is unbounded because Bob can
acquire and release the lock an arbitrary finite number of times
before Alice acquires. The result is the same for the weak and strong
fairness scenarios. Strong fairness rules out an infinite wait.

Prepare the source and bind the quantified client to Alice. Pass the
binding and the name of the action to count.

```rust
use model_workbench::{
    Atom, Binding, MaximumResponseCost, ResponseOperationCost,
    ResponseOperationOptions, Value, analyze_response_operations, prepare,
};

let document = prepare(include_str!("fair_lock.model"))?;
let alice = [Binding {
    name: "c".into(),
    value: Value::Atom(Atom {
        sort: "Client".into(),
        name: "alice".into(),
    }),
}];
let report = analyze_response_operations(
    &document,
    "Strong",
    "NoStarvation",
    &ResponseOperationOptions {
        grounding: &alice,
        actions: &["acquire"],
        ..Default::default()
    },
)?;
assert_eq!(
    report.cost,
    ResponseOperationCost::Discharges {
        minimum: 1,
        maximum: MaximumResponseCost::Unbounded,
    }
);
```

The count is for modeled operations. The minimum excludes the edge that
enters the waiting state and includes the edge that discharges the
obligation. Paths that never discharge do not contribute to either
bound. Keep the separate temporal verdict when deciding whether progress
is guaranteed. The API reports an exhausted work allowance as a cutoff
without a bound.

From the repository root, run
`cargo test --locked -p model-workbench --test response_operations`
to execute the Fair Lock comparison and its boundary controls.
