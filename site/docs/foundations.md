# What a model can tell you

A model is a deliberately selective description of a system. It makes a design question precise enough to explore mechanically. The useful starting point is not “can we describe every implementation detail?” but “which choices and failures could invalidate the guarantee we care about?” Leaving out a network packet format may be harmless. Leaving out the resource restart that erases a fencing token can remove the very bug we want to find.

Model Workbench explores finite configurations and executions described in its DSL. A result therefore has three parts: a question, a bounded world in which that question was asked, and evidence about that world. Read all three before transferring an insight to an implementation.

## A configuration fixes the world

A **configuration** assigns values to constants. In the startup example, the services and their dependency graph are fixed for one execution. The checker can generate many such graphs, but a graph does not change halfway through a startup trace. In the fencing example, the policy is fixed: persistent fencing, lease-only acceptance, or a volatile resource fence.

A scenario selects scope, fixed bindings and assumptions. Facts restrict which generated assignments are admitted. Startup excludes cyclic dependency graphs with `acyclic(depends)`. This is a modeling decision: it makes the example about scheduling a valid dependency graph, rather than diagnosing an impossible dependency cycle.

Saving a configuration records these fixed choices. Pinning it lets you ask several questions about the same assignment. Without a pin, two successful searches may return different graphs; comparing their traces as though they came from one graph would be misleading.

## A state is what can change

A **state** is one valuation of the model's variables. For startup, `started` records which services the guarded policy has started. The separate `unsafeStarted` set records the broken policy's history. Neither set changes the dependency graph.

For fencing, a state includes the lease stage, pending writes, resource fence and observer history. A pending old write and an already applied old write are different states because they have different consequences. This distinction allows a delayed message to outlive the lease under which it was sent.

The `init` declaration restricts possible initial states. It is part of the argument: checking a resource that starts with a correct persistent fence says little about an initialization path that accidentally resets it.

## Actions describe atomic transitions

An **action** connects a current state to an allowed next state. Its guard says when the transition is permitted. Its update says what changes. Startup's guarded `start(s)` permits a service to start only when every dependency is already running.

One action is atomic in the model. No other action interleaves inside it. That does not claim the implementation executes one machine instruction. It says that this abstraction treats the operation as indivisible. If a real check and update can race, a more detailed model may need two actions and an intermediate state.

The fencing action `fence()` combines resource-side storage of Bob's token with its acknowledgement. That choice places the safety boundary at a clearly identified event. It does not describe a complete acknowledgement protocol.

## Four different questions

An **instance query** asks for a configuration satisfying a predicate. Startup's `HasDependency` asks for a nonempty acyclic graph. Flexible quorum design asks for a membership relation. These are static design questions; finding an instance does not establish behavior over time.

A **reachability query** asks whether some finite execution reaches a desired state. Startup's `AllStarted` demonstrates a possible complete startup order. Existence is weaker than inevitability: another admitted scheduler may refuse to take that order.

An **invariant** must hold in every reachable state. `RunningDependencies` says that every guarded running service has its dependencies running. One finite trace ending in a bad state refutes this statement within the model. Invariants are a common way to express safety: something bad never happens.

A **temporal response property** asks about execution over time. “Whenever a request is pending, it eventually completes” cannot be settled just by checking whether a completed state exists. It concerns every admitted execution, including infinite postponement. Startup's eventual-start property and the lock's no-starvation property make this difference concrete.

## Stuttering and fairness

Stuttering means time can pass without a modeled variable changing. It prevents the checker from silently assuming that an enabled useful action must run next. In startup, an unfair execution can remain forever with an enabled service that never starts.

**Weak fairness** excludes indefinitely ignoring an action that remains continuously enabled. **Strong fairness** also excludes indefinitely ignoring an action that becomes enabled infinitely often. These assumptions differ when opportunities appear and disappear, as they do when two clients compete for a lock.

Fairness is a condition on admitted schedules. Adding strong fairness does not implement a fair scheduler. An implementation argument must explain why the chosen assumption is reasonable for its environment. The retry example makes this especially visible: a network that loses every recurring delivery opportunity cannot be rescued by deduplication alone.

## Why a finite lasso can explain an infinite failure

A temporal counterexample can be represented by a **lasso**: a finite prefix followed by a loop that returns to an earlier state. Repeating that loop yields an infinite execution. The response trigger identifies where an obligation began; the loop explains how it remains unresolved.

Inspect both the action sequence and the fairness assumptions. A loop that forever ignores a continuously enabled fair action would not be an admitted counterexample under that fairness rule. A displayed lasso is evidence about the model's schedules, not a timing trace captured from a deployed system.

(completion-cutoff-and-replay)=
## Completion, cutoff and replay

Completed exploration can establish a property for the admitted finite scope. Increasing the number of services, changing a queue bound or adding a restart creates a different question. A small bound is useful when it exposes a bug or supports an independent oracle; it is not automatically a theorem about arbitrary system sizes.

A **cutoff** means exploration stopped before settling the question. The work budget measures checker work, not milliseconds. A cutoff neither establishes correctness nor proves that a requested witness is impossible. Narrow the scope, choose a different question or raise the explicit budget.

**Replay** validates saved evidence against the supplied model and its artifact identity contract. It checks that the recorded configuration and execution are admissible, including the recorded witness obligation. Replay does not exhaust all other executions. Keeping these operations separate makes a failure easy to inspect without claiming more than the evidence supports.

## When a guarantee has no opportunity to fail

An implication holds whenever its condition is false. Suppose a
deployment must converge once all commands arrive. If a model never
delivers a command, a completed safety check can still report that the
implication holds throughout the reachable state space.

A branch probe asks whether the condition ever evaluated to true in that
same scope. A visit establishes that the checker reached a state where
the guarantee applies. If exploration stops early, an unvisited branch
can still be reachable. The
[Rollback walkthrough](models/rollback.md#block-delivery-and-check-again)
shows how blocking delivery changes the coverage result.

## Background reading

Leslie Lamport's [*Specifying Systems*](https://lamport.azurewebsites.net/tla/book.html) develops state machines, invariants and temporal reasoning. [*Designing Data-Intensive Applications*](https://dataintensive.net/) discusses “System Model and Reality,” “Distinguishing between safety and liveness,” and “Model checking and specification languages.” These readings motivate the questions here; the workbench's finite DSL and implementation have their own explicit contracts.
