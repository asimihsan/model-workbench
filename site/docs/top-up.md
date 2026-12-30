# Can one payment buy two fares?

One valid payment buys one fare on a transit card. The kiosk sends the
same paid order to the card service again if the rider taps Retry.
The service adds a fare each time it processes an order. The network
can lose a message in either direction. A timeout ends that attempt.
Assume one rider, no late messages and at most one retry.

Before running the model, write down what the rider can see at a
timeout and what you think the card will contain. Would you ship this
design?

Run OneFare and Paid. Compare the outcomes the starter permits with
the ones in the story. Edit the model to capture any missing outcome.
Keep the original possibilities. Test the safety claim again and
explain the shortest failure you find.

Try a repair. Show that the rider can still get the fare after a retry.
What remains unproved? Keep a stopped search separate from a completed
check. Replay each saved execution against the source that produced it.

## Test your prediction

Enter each name in **Property** and choose **Check**.

- `OneFare` asks whether the card always gets **at most one fare**.
  A result of `holds` rules out a double credit in this model.
  A `violation` shows how to get two.
- `Paid` asks whether the kiosk can confirm a single fare.
  A result of `found` gives one example. It says nothing about other
  attempts. A result of `unreachable` rules out even one such success.

Read the card and the screen after each step of a replay. Edit the
source in the exercise and check your prediction again.

```{raw} html
<section id="fare-lab" aria-label="Investigate a transit card" hidden>
  <label for="fare-source">Model source</label>
  <textarea id="fare-source" rows="18" spellcheck="false" autocomplete="off" autocorrect="off" autocapitalize="off"></textarea>
  <div class="fence-controls">
    <label for="fare-query">Property</label>
    <input id="fare-query" list="fare-choices" value="OneFare" size="14" autocomplete="off">
    <datalist id="fare-choices"><option value="OneFare"></option><option value="Paid"></option></datalist>
    <label><input id="fare-limit" type="checkbox"> Try one work unit</label>
    <button type="button" id="fare-check">Check</button>
    <button type="button" id="fare-stop" hidden>Stop</button>
    <button type="button" id="fare-reset">Restore starter</button>
  </div>
  <p role="status"></p>
  <pre hidden></pre>
</section>
```

For a new reachability question, declare a predicate and add
`find reachable YourPredicate in Kiosk` inside the model. Type the
predicate name in **Property**. Try one work unit and compare the
result with the usual allowance of 5,000,000. Clear the checkbox
before checking your repair. Keep a copy of your edits before you
restore the starter or leave the page.

## Reproduce a finding at the command line

Download {download}`the starter model <_static/top-up.model>`.
Save your changed model as `trial.model`. Use a fresh trace name for
each run.

```sh
model-workbench check top-up.model --all
model-workbench check trial.model --scenario Kiosk --property OneFare --trace trial.json
```

If the check finds a violation, it exits 1. Replay that trace before
changing the model again.

```sh
model-workbench replay trial.model trial.json
```

## Starter source

```{literalinclude} _static/top-up.model
:language: text
:class: fare-starter
```

Return to [the backup investigation](how-to.md#check-an-early-drop-in-the-browser)
to compare how the timing of a failure changes what you can conclude.
