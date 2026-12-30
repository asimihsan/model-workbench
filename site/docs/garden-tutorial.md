# Did the fault happen in time to matter?

Imagine a gardener who must water a bed. The shed has tools, but hail
makes watering impossible. A teammate runs a check and tells you that
watering always finishes, even though the model includes hail.

Would you trust that result? Try moving the storm.

## Change when hail can fall

All three checks start with a dry bed and tools in the shed. The
gardener eventually takes each step that stays possible. That scheduling
assumption applies to fetching tools and watering. It never forces hail.

1. With hail disabled, predict whether the bed gets watered.
2. Allow hail at any time. Can a storm prevent watering forever?
3. Require `watered` before hail. Does observing a storm still test
   the risk of leaving a bed dry?

```{raw} html
<section id="garden-lab" aria-label="Watering investigation" hidden>
  <div class="fence-controls">
    <button id="garden-run" type="button">Compare all three storms</button>
    <button id="garden-cutoff" type="button">Try late hail with zero work</button>
    <button id="garden-stop" type="button" hidden>Cancel</button>
  </div>
  <p role="status"></p>
  <div id="garden-detail" tabindex="-1" hidden></div>
</section>
```

## Read the evidence

The rule `always(not watered implies eventually(watered))` asks for
water whenever the bed is dry. A **pending** obligation means the bed
still needs water. We count transitions where hail falls, then ask
which ones start while watering is pending. These counts measure
possibilities in the search. They tell us nothing about the probability
of a storm.

In **Shed**, hail cannot fall. In **HailWithShed**, hail can fall before
the gardener fetches the tools. Once the gardener has them, no action
can change the situation. The loop repeats the dry state forever.
The fairness assumption cannot help because watering is disabled.

The late version changes the guard from `hailPossible and not hailed`
to `watered and hailPossible and not hailed`. It still exercises
`hailFalls`. Every storm now comes after the bed gets water. The
guarantee holds because the model excludes the dangerous timing.

Try **zero work**. The checker never examines the starting state.
Zero observations here leave the question open. Only a complete search
can establish that no storm strikes while the bed is dry.

## Apply it to a service

Suppose a test covers a server restart and an order acknowledgement.
Would a restart after the acknowledgement test whether the server
loses an accepted order before replying? Identify the obligation, then
ask which restarts occurred while the service still owed a reply.

Download the {download}`original model <garden.model>` and the
{download}`late storm model <late-hail.model>` to repeat the
[command-line investigation](how-to.md#compare-passing-scenarios-and-grouped-faults-with-the-cli).
Both versions cover one bed and at most one storm.
