# Executable reference runs

These historical hand-translation results provide bounded semantic controls. The current Rust checker and browser have their own conformance gates, described in the [contributing guide](../site/docs/contributing.md).

Alloy 6.2.0 used SAT4J and exactly three package atoms. `findShape` used one step. The behavioral commands searched lassos of one through four transitions, including the closing edge. The SAT witnesses were inspected for package identities, dependency edges, and `installed` in each state.

| Alloy command | Observed result |
| --- | --- |
| `findShape` | SAT. A package requires one library version and a second version of that library is available. |
| `fixtureBreaks` | SAT. The supplied graph admits the two-install violation. |
| `inferredBreaks` | SAT. Alloy generated a graph and a two-install violation. One witness installed `Lib@2` with its dependency `App@2`, then installed `App@1` and removed `App@2`. |
| `guardedPreserves` | UNSAT within the stated scope and trace horizon. |
| `guardedCanInstall` | SAT. In a graph with a version clash, the guarded model can install a package with a dependency. |

A separate scratch enumeration ranged over the six possible non-self edges and the 24 injective assignments of name/version pairs to the three named atoms. The facts admitted 144 assignments, 48 with a version clash. Exploring the full reachable graph of each assignment found a legacy violation in exactly those 48. All 48 still admitted an install with dependencies under the guarded policy, and no guarded assignment violated the invariant. This is a second hand translation of the package model.

Quint 0.33.0 compiled the two state-machine references through Apalache 0.62.1 and checked them with TLC. The initial smoke test inherited the machine's execution-statistics setting. The model runs used a temporary JVM profile that reported statistics off. [Apalache statistics](https://apalache-mc.org/docs/apalache/statistics.html)

On 2026-12-08, `mise run check` reproduced every Alloy verdict above and Quint verdict below with Alloy 6.2.0, Quint 0.35.0 and Apalache 0.63.0 on Corretto 25.0.5 (ARM64 macOS).

| Reference check | Observed result |
| --- | --- |
| `stepFifo` with `ConvergedWhenQuiescent` | No violation. TLC exhausted the six-state graph. |
| `stepReorderable` with `ConvergedWhenQuiescent` | Violation. The four named actions above lead to the stale release. |
| Both delivery policies with `NeverQuiescent` | Violation in both. Each returned a positive reachability witness for quiescence. |
| Lock `mutualExclusion` | No violation. TLC exhausted the eight-state graph. |
| Lock `notBothWaiting` | Violation. `request(Alice) → request(Bob)` witnesses both clients waiting. |
| Lock `noStarvationWeak` | Violation. The prefix requests for Bob. The loop requests, acquires, and releases for Alice, returning to Bob waiting and Alice idle. |
| Lock `noStarvationStrong` | No violation in the two-client graph under the strong acquire and weak release assumptions. |
