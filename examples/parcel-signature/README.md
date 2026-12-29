# Which signatures lose a parcel?

Two parcels are due. Signing for one closes both. The old clerk refuses
to sign when a wet parcel is present. The new clerk skips this guard.
Both policies can lose a torn parcel.

From the repository root, run the ordinary comparison.

```sh
model-workbench contrast examples/parcel-signature/two_reasons.model \
  --baseline New --alternative Old --mode behavior --property NothingLost
```

The first failing execution starts with a tear and survives the old rule.
That comparison answers a question about one execution. It leaves open
whether the guard prevents a different loss.

## A one-way distinguishing schedule

Start both policies in the same unique state. Follow the same action
names and typed arguments. Stop when the baseline first violates its
state invariant. A schedule distinguishes the policies if the alternative
remains safe through that point or blocks a call while still safe.
Continue the baseline after a block. An earlier alternative violation
disqualifies the schedule even if the alternative later recovers.

This question assumes compatible layouts, fixed configurations and
deterministic guarded actions. An initial violation, mismatched start,
ambiguous outcome, evaluation error or exhausted budget requires a
separate result. Finding a distinction says nothing about whether the
alternative holds on all its other paths.

## Count the histories by hand

Each parcel can leave Coming only once. Only one signature is allowed.
Three calls therefore cover every possible execution.

For the new policy to fail while the old one blocks, take one parcel
and soak the other, in either order, then sign for the taken parcel.
Two choices of parcel times two orders give four histories. All four
block at the third call. No shorter execution can take a parcel, damage
another and sign.

Eight first failures are shared. Six involve a tear. For each choice
of taken parcel, the tear can occur before taking, between taking and
signing, or after signing. Two more involve soaking **after** signing.
The old guard cannot prevent that later damage. Reversing the comparison
yields no distinguishing first failure.

The Rust regression enumerates histories without merging equal states.
It checks the enabled calls and invariant at every legal prefix against
the executable model. It also checks that ordinary contrast retains
the shared failure.

```sh
cargo test --locked -p model-workbench --features model-session-study \
  --test model_sessions parcel_signatures
```

## Compare investigation costs

The native qualification test compares this model with a lease cancellation
control. Both models have a first failure shared by both policies. The paired
search finds a different failure, and a manually split invariant isolates the
same history. The untimed test strictly replays the paired and split traces and
checks that their concrete histories agree.

```sh
cargo test --locked -p model-workbench-cli --test schedule_cost
```

Run the Linux release experiment to collect 30 interleaved samples for
each method on each model.

```sh
cargo test --release --locked -p model-workbench-cli --test schedule_cost \
  -- --include-ignored --nocapture
```

The measurement covers fresh CLI startup, search, verification and JSON
output. Ordinary contrast completes with a shared failure, so its time is
the cost of that investigation. The split uses a narrower model guarantee
and assumes the investigator already knows which subcase to isolate.
Linux process peak RSS can include memory inherited from the supervisor.
The sampled child RSS is also reported when available.
