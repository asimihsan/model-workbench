# How fresh does a forecast reply need to be?

A weather display learns from the publisher that the morning forecast
has committed. It asks a replica that may still have the forecast from
before opening. By the time the replica catches up, the evening
forecast may have committed too. The display needs a copy that covers
its request's known minimum.

## Run the checks

Build the [Workbench CLI](../../README.md#check-it-from-the-terminal)
from the repository root. Run these commands from that root to check
the declared outcomes and replay their witnesses.

```sh
export PATH="$PWD/target/release:$PATH"
cd examples/weather-display
traces=$(mktemp -d)
model-workbench check weather_display.model --all --trace-dir "$traces"
model-workbench replay weather_display.model \
  "$traces/TrustAnyReply-FreshEnough.trace.json"
model-workbench replay weather_display.model \
  "$traces/PollingOnly-RequestCompletes.trace.json" --explain-fairness
model-workbench replay weather_display.model \
  "$traces/ReplicaCatchesUp-RecoveredAtMinimum.trace.json"
```

## Read the witnesses

- **Trust any reply.** The replica replies before it reaches the
  morning forecast. The display marks the request complete anyway.
  Compare `displayed` with the captured `minimum`.
- **Poll fairly.** The display rejects stale replies and keeps waiting.
  The loop alternates `pollMark`, which makes repeated polls visible.
  Replica advance can stay postponed even while polls keep happening.
- **Wait for the captured minimum.** The recovery witness shows a
  stale reply to a morning request, the evening commit, and acceptance
  of the morning forecast. Compare `displayed` with
  `publishedAtAcceptance`. The minimum stayed fixed throughout that
  request.

Weak fairness for polling and replica advance gives eventual
completion once a request starts. It supplies no deadline. The model
covers one request and two forecast updates. It reads the committed
target from the publisher when the request starts and assumes the
replica applies versions in order.

**Try a change.** Remove the replica advance assumption from
`ReplicaCatchesUp`. Predict which of `FreshEnough` and
`RequestCompletes` changes. Update its `expect` clause and rerun.
