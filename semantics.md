# Draft semantics for the three models

The files ending in `.model` are a shared language sketch. Their executable counterparts are hand translations into Alloy or Quint. This contract gives the sketch a meaning against which to review those translations and later test a Rust implementation.

## Static structure and scope

A `sig` declares a nominal type of atoms. `sig Device` gives values with device identity. `enum Release { V1, V2 }` gives a closed type with two named values. Records group typed fields. A `Set<T>` is unordered, a `TotalMap<K, V>` supplies exactly one value for each key of `K`, and a `Rel<A, B>` is a set of pairs of atoms from `A` and `B`. The same tuple-set interpretation extends to higher-arity relations. `Seq<T, N>` preserves order and multiplicity and has capacity `N`.

A **scope** supplies a finite atom set for each signature. `scope Package = {app, lib1, lib2}` names the atoms. `scope Package = exactly 3` supplies three distinct atoms with fresh identities. Enum domains follow their declarations. Bounds on atom counts and sequence capacities describe the finite model. A separate depth or resource limit describes how much of that model a run explored.

An **instance** consists of the atom domains and an assignment of values to the static `const` declarations. A `scenario` supplies the scopes and can `bind` some or all of those values. An unbound constant ranges over its finite type, constrained by the static `fact` declarations. For example, `requires = {}` binds an empty dependency relation, while omitting that binding lets the analyzer search over relations. Constants stay fixed along a behavior. A mutable relation or set can describe changing membership over a fixed atom domain.

### Scenarios that extend another

`scenario RoutineInspection extends ReadThrough { bind inspectLedger = true }` declares a scenario by its difference from another. The **lineage** of a scenario is the chain of scenarios it extends, ending with itself. The scenario's effective directives are read along the lineage from its outermost ancestor to itself:

- A `bind` replaces any binding of the same constant made by an ancestor. A constant no scenario in the lineage binds stays unbound.
- A `scope` replaces any scope of the same signature made by an ancestor. The atom-count limit applies to the effective scopes, not to replaced ones.
- `assume` clauses accumulate. A scenario cannot withdraw an assumption it inherits.

Within one scenario a constant may be bound, and a signature scoped, at most once, as before. A scenario extends at most one other. Each name after `extends` must be a scenario of the model, and no scenario may appear in its own lineage.

Both are checked for every scenario, whether or not a query names it. An extended scenario means exactly the scenario written out with its effective directives; queries, witnesses and artifacts name the extending scenario and record its effective bindings. A parent needs no queries of its own.

`find instance P in S` searches for a well-typed static assignment satisfying the facts, scenario bindings, and static predicate `P`. It answers a structural question before considering `init` or transitions. The package model asks for a dependency with a competing version and lets the analyzer supply the edges. This corresponds to Alloy's instance finding over a scope. [Alloy language reference](https://alloytools.org/spec.html) · [Practical Alloy on model finding](https://practicalalloy.github.io/chapters/structural-topics/topics/model-finding/index.html)

## Initial states and transitions

Fix an admissible static instance `C`. A **state** `s` assigns a typed value to each `var`. The **initial-state predicate** `init` defines the set `S₀(C)`. The **transition relation** `Next` is the union of the relations described by all named actions at all legal parameter bindings. Its states are vertices and its action occurrences are labeled edges. With the extra stutter edge described below, this is a total transition system. State predicates can label its vertices, giving a Kripke structure. [Model Checking, 2nd ed., §3.1](https://mitpress.mit.edu/9780262038836/model-checking/) · [Lamport on states and steps](https://lamport.azurewebsites.net/tla/tutorial/session6.html)

An update action gives a guard and a set of writes. For a binding \(p\) in source state \(s\), the guard selects whether the action is enabled. Each right-hand side reads the source state and bound parameters. The assignments take effect together and the frame rule carries every other variable forward.

For instance, `deliver(id)` changes `pending` and `running` in one step. `published` and `intent` are supplied by the frame rule. A finite parameter such as `id: MessageId` lets the checker consider each legal binding as a separate choice. The order of definitions has no scheduling significance.

A relational action `action acquire(c: Client) where { ... }` defines a predicate over the source state and a candidate next state. An unprimed variable reads the source and a primed variable reads the candidate. Any typed successor satisfying the predicate is a successor of the action. Constraints on carried fields are explicit in this form. An omitted frame admits any typed value for that field.

The lock model writes a predicate over the entire `phase'` map, so its successor is unique for each enabled binding. An update action is shorthand for a relational action whose predicate includes the guard, update equalities, and frame equalities. [Specifying and Verifying Systems with TLA+](https://lamport.azurewebsites.net/pubs/spec-and-verifying.pdf)

Each state also has a **stutter** step, a self-loop with the same valuation. Time is the sequence of transitions. A **behavior** is an infinite path beginning in \(S_0(C)\). A **finite trace** is a prefix of such a path. Stutter gives terminal states an infinite continuation and allows the scheduler to pause. The set of enabled named actions, computed separately from stutter, remains available for deadlock diagnostics. This is the TLA-style separation of the action relation from allowing stutter. [Specifying Systems](https://lamport.azurewebsites.net/tla/book.html)

## Queries and fairness

| Query | Meaning | Evidence when found |
| --- | --- | --- |
| `find instance P in S` | Some admissible static instance satisfies `P` | Atom domains, constant values, and the satisfying predicate bindings |
| `find reachable P in S` | Some initial state can reach a state satisfying `P` under some admissible instance | Instance and finite action trace |
| `check I in S` for an `invariant` | Every reachable state under every admissible instance satisfies `I` | On violation, a finite trace to the failed predicate |
| `check I in S` for an `action invariant` | Every legal named edge from a reachable state satisfies `I`, including named self-loops | On violation, a finite trace ending with the failed edge |
| `check L in S` for a `temporal` property | Every behavior under every admissible instance that satisfies the scenario's fairness assumptions satisfies `L` | On violation, a prefix and a repeating loop with the relevant fairness conditions |

A query may end with an **expected outcome**, `expect WORD`. It declares which of the query's two verdicts the author expects: `holds` or `violation` for `check`, `found` or `unreachable` for `find reachable`, and `found` or `not_found` for `find instance`. The clause is a claim about the verdict, not part of the question. The search, the evidence and the verdict are the same with or without it.

A runner compares the verdict with the claim: **met** when they agree, **unmet** when the query reached the other verdict, and **unresolved** when the search was cut off. A word that is not one of the query's two is an input error. A query without the clause makes no claim. The claim covers every admissible instance of the scenario, so checking one chosen configuration does not test it.

`always` and `eventually` are linear-time operators interpreted at positions of one behavior. `always(P implies eventually(Q))` means that from every position with `P`, some position at or after it has `Q`. For finite transition systems and the temporal fragment exercised here, a violation has an ultimately periodic witness. The prefix reaches a loop, and the loop repeats forever. [Alloy 6 on temporal operators and lasso witnesses](https://alloytools.org/alloy6.html)

The scenario's `assume` clauses are temporal fairness conditions. The reachability and invariant queries range over the ordinary finite reachability graph. The temporal query ranges over the fair infinite behaviors. An analyzer should distinguish no admissible static instance, no admissible initial state, and no fair behavior when reporting these results.

Fairness is expressed per bound **action relation**. For `acquire(alice)` a step counts if the pair of states satisfies that action and changes the state. The action is enabled if it has a state-changing successor. This is the standard TLA fairness interpretation with the full state as the projection. Weak fairness requires infinitely many occurrences if the action is continuously enabled from some point onward.

Strong fairness requires infinitely many occurrences if it is enabled infinitely often. The witness can still record the chosen edge label for replay. Where two actions allow the same pair of states, occurrence for fairness follows the action predicate. Scheduling fairness on distinguishable events would need an explicit event identity in the model. [Specifying Systems on fairness](https://lamport.azurewebsites.net/tla/book.html) · [Quint built-ins](https://quint.sh/docs/builtin)

For the two-client lock, Alice can remain `Waiting` while Bob repeatedly requests, acquires, and releases. Alice is enabled whenever Bob is out of the critical section, and disabled while he holds it. The loop satisfies weak fairness and violates strong fairness of `acquire(alice)`. Fairness on the disjunction “some client acquires” would admit this execution under either condition.

## Expression conventions used by the sketches

- `fn` defines a value expression and `predicate` names a Boolean expression. Type checking determines which expressions can read state, refer to a next state, or describe a behavior. `fact` and the predicate in `find instance` are static. A `where` action is a step predicate and an `invariant` is a state predicate. An `action invariant` reads the source state and its primed destination. Its domain is the named action relation. The implicit stutter belongs to the behavior relation. These categories follow Quint's separation of effects and make phase errors diagnosable before search. [Quint language manual](https://quint.sh/docs/lang)
- `all x in S: P` and `any x in S: P` quantify over `S`. Their bodies extend to the enclosing expression boundary. Empty domains make `all` true and `any` false. `{ x in S | P }` filters a set. `map x in K: E` constructs a total map over `K`. `m[k]` reads a key, and `put(m, k, v)` returns the map with one updated binding.
- `reachable(r, x)` returns the atoms reached from `x` by one or more edges of a homogeneous binary relation. `union` and `subset` operate on sets. The package model adds `{p}` explicitly for the reflexive dependency closure and uses positive-length reachability to detect cycles.
- `head`, `contains`, `length`, `append`, and `removeFirst` are sequence operations. `removeFirst(q, id)` deletes the first matching element and preserves the order of the others. In the rollback model, one publication per ID ensures at most one match. `if` evaluates the selected branch. A false guard skips the writes. An evaluated invalid operation such as `head([])` or appending past capacity is an evaluation error and gets a diagnostic.
- `queueHasRoom(q)` tests whether a bounded sequence is below its declared capacity. `queueCanTake(q, id, fifo)` tests whether the head matches in FIFO mode and whether any element matches in reorderable mode. An empty queue returns false. The two guards leave the queue unchanged. Use `append` to enqueue and `removeFirst` to consume one copy in a guarded action.
- Literals such as `{}`, `[]`, map entries, tuple fields, and scenario atom names take their types from the declaration or expression context. A model checker must preserve sequence order and element multiplicity in state equality. Distinct maps or sets with the same entries compare equal regardless of their display order.

## Enums with payloads

`enum Cursor { NoCursor, At(Pos) }` declares a closed type whose values are `NoCursor` and `At(p)` for each value `p` of `Pos`. A variant has no payload or a list of payload fields: `Both(Pos, Bool)`. Each field is `Bool` or an enum, and no enum may contain itself through its fields, directly or through another enum. Signatures are excluded, so an enum's domain follows its declaration alone and does not vary by scenario.

The domain is the disjoint union of the variants, in declaration order, and within a variant the payloads in order of their fields with the last field varying fastest; `Bool` orders `false` before `true`. That order serves enumeration and display only: `<` remains defined on `Nat` alone. The domain is finite, and its size, the sum over variants of the product of their field sizes, may not exceed 4,096 values; a larger enum is rejected as unsupported, naming it.

`At(e)` constructs a value; with literal arguments it is itself a literal, usable in `bind`. `c is At` tests the variant. `match c { NoCursor => e1, At(p) => e2 }` names every variant exactly once, binds the arm's names to the payload's fields, and has the type of its arms. A missing or repeated variant is an input error that names it. A payload is read only through `match`, so no expression can read the payload of a variant that does not carry it.

An arm's names shadow outer names, and a quantifier inside the arm shadows them in turn. Equality compares variant and payload. A variant's name may not also name a constant, variable, function, property or built-in function. An arm's names may not reuse a constant or state variable, whose primed form they could not hide. A constructor declared in two enums needs a type context, as an atom label shared by two enums does. `match` and `is` are reserved words.

A value prints as `NoCursor`, `At(P1)` or `Both(P1, true)`: the variant, then the fields as values print elsewhere, separated by `", "`. That spelling is the value's atom name, so reports, traces, configurations and diagram styles use it verbatim, and configurations and traces must match it exactly. In source, the same text is a constructor call, so spacing there is free.

## What to test when we implement the core

A checker must keep the configured model, the analyzed horizon, and the search outcome separate. Exhausted finite graph, bounded trace search, inconsistent input, evaluation failure, and budget cutoff each carry different evidence. A counterexample should record the scenario bindings, the initial state, the action and parameter values at each step, state deltas, and the failed property.

Replay should re-evaluate every step and report any disagreement. For liveness it must also validate the loop closure and fairness. The first implementation should establish those contracts on all three examples before claiming support for the draft language.
