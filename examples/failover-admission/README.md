# Can the standby fleet absorb a zone outage?

A service runs on one eligible worker. Each worker has one slot. A
service can use a worker in its own zone, or a standby worker when the
policy permits it. The deployment controller needs to find a complete
placement before it admits the rollout.

In [the model](failover_admission.model), the east zone loses one
worker just as a spare slot becomes available in the west. There are
still ten healthy local workers for ten services. The east nevertheless
has five services and four slots. An aggregate capacity check would
admit a rollout that a zone-aware placement cannot complete.

| Policy | Complete placements | Does a placement need standby? |
| --- | ---: | --- |
| Normal | 14,400 | No |
| Outage with standby | 6,566,400 | Yes, in every placement |
| Outage with local placement only | 0 | No admissible placement |
| Rezone one east service to the west | 17,280 | No |

The independent slot-mask oracle counts labeled placements. The model
checker separately finds concrete assignments or checks a contradiction.
The local-only policy has inconsistent placement facts. A safety
invariant alone cannot establish that this policy admits a rollout.

From the repository root, check both decisions with the explicit
structural solver.

```sh
model-workbench check examples/failover-admission/failover_admission.model \
  --scenario Outage --property LocalPlan --solver owned --json --work-limit 50000000

model-workbench check examples/failover-admission/failover_admission.model \
  --scenario LocalOnly --property Feasible --solver owned --json --work-limit 50000000
```

The first check has admissible configurations but no local-only
placement. The second exits with status 2 because no configuration
satisfies the facts.
The rezone repair assumes that the service can run in the west. This
model checks placement feasibility and capacity for the declared fleet.
It has no deployment sequence, reassignment cost or recovery-time
guarantee.

Run the bounded oracle and proof checks with
`cargo test --locked -p model-workbench --features owned-structural-solver --test failover_admission`.

## Compare the solvers on identical clauses

On a native runner with the project's pinned build tools, use the
same benchmark task as the Forgejo qualification.

```sh
mise run bench:failover-admission-solvers -- "$(git rev-parse HEAD)" /tmp/failover-solvers
```

The task exports the facts and target separately for each declared
query. The owned backend and CaDiCaL receive the same clause bytes.
The report records elapsed time, CPU time, memory and incomplete
runs. It retains a satisfying assignment from each backend for every
satisfiable formula and checks a CaDiCaL proof for every contradiction.
Use the paired timing samples when comparing the backends. Startup
and DIMACS parsing are part of each fresh-process measurement.
