# Generate, save, check, and replay

Suppose an API needs its database to be running before it can serve
requests. The machine boots both services independently. Which one can
start first?

(write-a-startup-rule-in-the-browser)=
## Write a startup rule in the browser

Draw one arrow from Api to Database. It means “needs”. Keep that
requirement fixed while you change how the API starts.

Download {download}`the two-service model <startup-pair.model>`.
In the {workbench}`browser workbench`, choose **Open model** and select
the file. Both services start out stopped. Each action adds a service
to the set called `running`. The condition after `when` is its guard.
The action can run only when its guard is true.

If a configuration from another model is still pinned, scroll to
**Keep a configuration or replay a trace**. Under **Configuration**,
choose **Clear pin** before running the check.

```{literalinclude} startup-pair.model
:language: text
```

1. Choose `Pair` and `Ready`, then **Run check**. Set **State** to `1`.
   Which service is missing? Replay the failure before editing the model.
2. In the editor, change the guard of `startApi()` to require its
   database. Keep the existing condition that prevents a second start.
   Leave `Ready` alone. Run `Ready` again.
3. Select `Serving` and run it. This asks whether the API can start at
   all. Find the first action in the witness. Does finding one startup
   order guarantee that every execution eventually starts the API?

```{raw} html
<details><summary>Check the guard and both results</summary>
<p>Append <code> and Database in running</code> to the line that starts
with <code>action startApi()</code>. The original guard lets the API
start alone. The repair keeps that state out of reach. Ready holds and
Serving has a two-step witness, database first. The model has no
scheduling guarantee. The system could wait forever.</p>
</details>
```

Try appending ` and false` to the original guard instead. Predict both
results before you run them. How would you catch this broken repair
during review?

```{raw} html
<details><summary>Check the disabled guard</summary>
<p>The database can still start, but the API cannot. Ready holds because
the system never has to test the database while the API is running.
Serving is unreachable. Keep that reachability check alongside Ready
to catch a repair that disables the API.</p>
</details>
```

Restore the database guard for the next exercise.

### Write a claim of your own

A teammate reads the dependency arrow backwards. They claim that if
the database is running, the API must already be running too. Write a
second invariant called `Reverse` beside `Ready`. Add `check Reverse in Pair`
before the final brace. Run it and explain which state settles the question.

```{raw} html
<details><summary>Compare your claim with one solution</summary>
<p><code>invariant Reverse = Database in running implies Api in running</code>
fails as soon as the database starts alone. That state is necessary for
the repaired API to start.</p>
</details>
```

If you get stuck, reopen the downloaded file to start over. A cutoff
leaves the selected question open.

### Challenge two successful checks

If you have the [native CLI](getting-started.md), try a code review.
Two patches both pass `Ready`. Which patch actually exercises the
promise? Find two pieces of evidence in each report before reading on.

Run this block in Bash from the checkout root. It makes two temporary
copies of the original lesson model. You can also skip ahead to the
generated graph in the browser.

```bash
(
  set -e
  work=$(mktemp -d)
  original=site/docs/startup-pair.model
  sed 's/when not (Api in running)/& and Database in running/' "$original" > "$work/a.model"
  sed 's/when not (Api in running)/& and false/' "$original" > "$work/b.model"
  for model in "$work/a.model" "$work/b.model"; do
    echo "$model"
    target/release/model-workbench check "$model" --all --quality \
      --scenario Pair --property Ready
  done
)
```

```{raw} html
<details><summary>Review the two patches</summary>
<p>Look for <code>antecedent_true</code>. The antecedent is the part
before <code>implies</code>. In patch A, <code>observed</code> means
the checker reached a state with the API running. The action row also
shows that <code>startApi</code> changed the state.</p>
<p>In patch B, <code>absent</code> means the checker finished without
ever seeing the API running. It reports <code>startApi</code> as
disabled even though the database can start. Both checks exit
successfully. The review explains why the second result gives little
confidence in the service.</p>
</details>
```

A cutoff can leave a condition unknown. If your team requires a
condition to occur, [make it a quality expectation](reference.md#branch-coverage-probes)
so a missing observation can fail a build.

## Move from one dependency to a generated graph

Now use **Startup dependencies** in the browser example selector.
This larger example lets you save the graph and compare policies on it.
Read [the foundations](foundations.md) if configuration, state or fairness
are unfamiliar. The terminal walkthrough below needs a checkout,
the [native CLI](getting-started.md) and Fish.

## 1. Decide what the graph means

An edge `(s,d)` means that service `s` depends on service `d`. This direction matters. To start `s`, look at its outgoing dependency edges and require their destinations to be running. The graph remains fixed during an execution.

```{image} _static/startup-dependency.svg
:alt: Illustrative dependency graph separating fixed service requirements from the changing set of started services.
```

This illustration explains the edge convention; it is not the graph selected by every run. The executable example generates acyclic graphs over exactly four services. Acyclicity is a fact restricting admitted configurations. Cyclic graphs are excluded rather than silently solved by the startup rule.

The model uses sets, not a real process table. A service is either recorded as started or absent. There are no partially initialized services, readiness probes, failures or shutdown transitions. Those omissions let us isolate one policy decision: must dependency readiness be checked before a service enters the running set?

## 2. Read the two transition rules

The guarded `start(s)` action requires `s` to be absent from `started` and all direct dependencies to be present. It then adds `s`. Because services never stop, satisfying each direct edge at every startup also preserves the dependency chain behind it.

The broken control `unsafeStart(s)` adds a service without the readiness check. It writes a separate `unsafeStarted` set. This separation is essential: otherwise an unsafe transition could change the guarded policy's state and confuse what the safe rule establishes.

```{image} _static/startup-execution.svg
:alt: Guarded startup runs Database, API, Web, then independent Metrics.
```

The illustration shows a guarded startup that respects the three-service dependency chain. Inspect the witness in your own result to see which graph and transitions the checker selected.

## 3. Run the reproducible walkthrough

The commands below are generated from the executable cases exercised by `mise run site:check`. The first line uses Fish to create a fresh artifact directory. The checker commands themselves are ordinary executable arguments. Keep the generated files: each later pinned command depends on the earlier configuration rather than searching for a different graph.

```{workbench-tutorial} startup
```

Some commands deliberately exit with status **1** because they find a violation or a no-match result. These are expected semantic outcomes in the walkthrough, not an installation failure. The executable documentation gate checks each case's intended outcome and exit status. A shell script using `set -e` would need to handle these expected exits explicitly.

## 4. Generate a configuration before comparing policies

The initial `HasDependency` instance query searches for a nonempty graph. It does not execute startup. The saved artifact contains the complete named constant assignment, resolved scope, source identity and checksum.

Choosing a nonempty graph makes the unsafe comparison meaningful. With no dependency edges, an unguarded start cannot violate the dependency invariant. That would be a valid result for an uninteresting configuration, not evidence that the guard is unnecessary.

Pinning the saved graph makes the later checks comparable. In the browser,
run `HasDependency`, inspect the configuration, then choose **Use configuration**.
The existing result is marked **Earlier inputs**. Choose the next property
and run a new check to get evidence for the pinned graph.

To reuse a file you saved, choose **Open configuration**. The file is
pinned when it loads, and the configuration panel confirms the pin.

Source edits or incompatible fixed bindings require clearing the pin or
reopening a compatible artifact. Check the selected graph before using
the new result.

## 5. Check a safety claim

`RunningDependencies` asks whether every service in the guarded `started` set has its dependencies started. A completed holding result says this invariant survives every reachable state for the admitted scope and selected configuration coverage.

Now select `UnsafeRunningDependencies`. The question has the same shape, but it observes `unsafeStarted`. For a nonempty graph, an unguarded start can choose a service before a dependency. The resulting finite witness is a counterexample: a configuration, an initial state and named actions leading to a bad state.

Read the final changed values alongside the dependency relation. Identify the exact missing dependency. This turns “violation found” into a design explanation: the transition omitted the readiness guard that the invariant needs.

## 6. Separate possible progress from guaranteed progress

`AllStarted` is reachable when there exists a legal completion order. That answers “can the guarded policy finish?” It does not answer “will every admitted scheduler let it finish?”

`EventuallyStarted` asks the latter temporal question. In `Fair`, each guarded start action has weak fairness. Once a service's dependencies are started, its start remains enabled until it runs, because services never stop. Weak fairness rules out postponing that continuously enabled action forever. Combined with the finite acyclic graph, this supports eventual completion in the bounded model.

`Unfair` removes that scheduling assumption. An execution can stutter forever before starting an enabled service. The checker returns a lasso: a finite prefix and a repeatable loop that keeps completion unresolved. This result does not say the guard is unsafe; it says safety alone does not force a scheduler to make progress.

## 7. Replay and retain the evidence

Save the finite unsafe witness and the unfair lasso, then replay them. Replay checks the recorded transitions against the model and validates the recorded witness obligation. It is useful for reproducibility and investigation because it does not have to rediscover a witness.

Replay is not a fresh exhaustive proof. Likewise, a saved configuration is not a running system snapshot: it records constants, while the trace records changing state. Editing source changes its exact identity even if you believe the edit is cosmetic.

## 8. Inspect the commented model

The display below adds teaching comments to the canonical source. These comments are for reading; the downloadable/executable model retains its original bytes.

```{workbench-annotated} startup
```

The independent release oracle checks all **543** four-service DAGs. Guarded safety, reachability and fair completion hold across them; the unsafe policy fails on all **542** nonempty DAGs. This is strong bounded evidence about the intended graph model. It does not verify a production orchestrator with failures, retries or dynamically changing dependencies. A useful next model would add one such behavior and state the new obligation before increasing scope blindly.

The [role enrollment walkthrough](https://github.com/asimihsan/model-workbench/blob/main/examples/role-enrollment/README.md) uses the same distinction between a fixed setting and changing state. It checks that guests stay out of Admin while approved employees can still promote.
