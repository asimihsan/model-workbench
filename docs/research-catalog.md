# Problems to model next

These candidates come from the converted research library and the inspected Practical Alloy and Quint repositories. The ranking favors small models that expose a concrete design decision and have useful broken controls. Fencing, quorum design, two-phase commit, workshop claims and the durable inbox are implemented. Each example names its scope and assumptions. Independent oracles qualify selected protocol results.

| Priority | Problem | Source and section | Small model and useful question |
| --- | --- | --- | --- |
| Implemented | Lease fencing | *Designing Data-Intensive Applications*, chapter 9, “Distributed Locks and Leases” and “Fencing off zombies and delayed requests” | Two clients and bounded epochs. Can a delayed former leaseholder change storage after the resource acknowledges a newer fence? |
| Implemented | Flexible quorum design | Howard, Malkhi, and Spiegelman, *Flexible Paxos: Quorum intersection revisited*, §§3–5 | Four acceptors and two quorum slots per phase. Which designs intersect across phases and remain available after each single failure? |
| Implemented | Durable inbox and deduplication | DDIA, chapter 8, “Exactly-Once Message Processing Revisited” | Two request IDs, a durable inbox and effects, and crashes around commit/ACK. Do acknowledged requests retain their effect without double application? |
| Implemented | Two-phase commit consistency | Quint/Lamport transaction-commit specification; DDIA, chapter 8, “Two-Phase Commit” | Two participants by default, with an explicit two-to-five-participant acceptance ladder. Can unilateral timeout abort after preparation conflict with commit? |
| Implemented | Workshop claims | Original teaching example | Two claims and two sessions. Can one claim be used twice or after its session? When does an old claim clear? |
| Next | Cache fill racing with replay | Antonopoulos et al., *Socrates: The New SQL Server in the Cloud*, §4.5 | One page, two versions, a pending fill, and one replayed update. Does registering the fill before sending the request prevent installing a stale page? |
| Later | Write skew and conflict validation | DDIA, chapter 8, “Write Skew and Phantoms”; Zhou et al., *FoundationDB*, §2.4.1–2.4.2 | Two records and two transactions. Does read/write conflict validation preserve a shared invariant that snapshot isolation permits both writers to break? |
| Later extension | Two-phase commit recovery | DDIA, chapter 8, “Two-Phase Commit” and “Coordinator failure” | Add durable participant/coordinator logs and explicit crash/restart to the current one-transaction model. Which recovery assumptions are required for progress? |
| Later | Ring leader election | Practical Alloy, “Protocol design” | Three/four nodes, ranked IDs and a fixed ring. Do forwarding rules preserve one highest-ID winner under explicit fair processing? |
| Later | Reliable broadcast | Quint, `ReliableBroadcast/reliablebc.qnt` | Two/three processes with finite sending progress. Must forwarding finish before delivery, and which failure/delivery assumptions establish eventual delivery? |
| Later | Epoch recovery | Zhou et al., *FoundationDB*, §2.4.3–2.4.4 | Three logs, two epochs, and two positions. Does recovery preserve every acknowledged commit while permitting rollback of a speculative tail? |
| Later | Leader recovery | Cao et al., *PolarFS*, §§5.2–5.5 | Three replicas and two log positions. Must a candidate merge missing committed entries before serving? |
| Later | Replica application and reconfiguration | van Renesse and Altinbuken, *Paxos Made Moderately Complex*, §2.1–2.2 | Two slots, two commands, and two configurations with a trusted agreement abstraction. Are decisions applied as one contiguous, configuration-correct prefix? |

## Lease fencing

The [fencing source](../examples/fencing/fencing.model) gives Alice epoch `One` and Bob epoch `Two`; `Zero` represents no resource fence. Alice can pause, resume, and continue believing her old lease is valid. Expiry and a new lease grant are explicit events. Each client has at most one outstanding identified write, so at most two delayed writes are pending. Tokens never wrap and the resource can restart once.

`fence()` represents an atomic resource-side fence write and its acknowledgement. The guarantee begins after that acknowledgement. Merely granting Bob a newer lease does not yet prevent Alice's write. The violation of `GrantBlocksFirstOldWrite` shows Alice’s first write taking effect after the grant. The state reached by `GrantAloneIsNotFence` can also arise if she wrote before the grant.

`Safe` preserves the resource's highest token across restart. `LeaseOnly` accepts every delayed write. `VolatileFence` checks tokens but forgets the resource token during restart. The highest acknowledged fence and the stale-write observer survive restart under every policy; a broken resource cannot erase its obligation by erasing its own fence.

The model does not claim that leases alone establish resource ownership, nor does it assume bounded network delay or an accurate client clock. It abstracts lease expiry as an explicit event and makes no eventual-delivery claim. Storage data effects are represented by the last applied epoch; payload ordering within one epoch is outside this scope.

The independent oracle exhausts its direct resource-state graph and compares state and named-edge counts with the checker. It also validates every edge of the shortest failure witnesses and every replayed endpoint. The safe graph has 128 states and 512 named edges. Lease-only has 176 states and 716 edges, with a shortest five-action failure. Volatile fencing has 200 states and 774 edges, with a shortest six-action failure.

## Flexible Paxos quorum design

The [quorum source](../examples/flexible-paxos/quorums.model) models membership only. The four named acceptors are `A`–`D`; slots `P1a`/`P1b` belong to phase one and `P2a`/`P2b` to phase two. Each slot is nonempty, and the two slots within a phase must differ. The same membership set can appear in different phases.

One 4×4 membership relation has 65,536 raw assignments. There are 44,100 nonempty, within-phase-distinct named designs. Exactly 17,648 satisfy every cross-phase intersection. Of those, 24 retain a surviving quorum in both phases after every single-acceptor failure. The exhaustive release test compares complete generated named sets against an independent bit-mask oracle.

`SamePhaseDisjoint` demonstrates that safe cross-phase intersection need not imply same-phase intersection. `BadCrossPhase` finds an inadmissible design under `Permissive`. Saving a design pins its entire membership relation. A pin from `Permissive` cannot be reused unchanged under `Safe`: the artifact validator rejects the incompatible fixed policy binding. Generate a design under `Safe` to check its other declared properties with that same saved configuration.

The default five-million-work budget finds a safe same-phase-disjoint design. Finding `SingleFailureAvailable` needs an explicit larger budget; the measured generic search finds its first witness at 12,979,241 work units. A default-budget cutoff is incomplete exploration, not a proof that no robust design exists.

This is not a Paxos execution model or a proof of consensus agreement. The paper supplies the protocol rationale for cross-phase intersection. A future protocol model should pin these designs and independently check bounded proposers, ballots, persistence, and agreement before making an execution-level claim.

## Source fidelity and reuse

### Canonical executable models

The [two-phase commit model](../examples/two-phase-commit/two_phase_commit.model) adapts Quint commit `07d7a1a69c2093b5bc656caf3b5dfefa0d766cd0`, `examples/classic/distributed/TwoPhaseCommit/two_phase_commit.qnt`. Its upstream source cites Lamport's transaction-commit specification. Splitting persistent messages into prepared-report sets and commit/abort booleans preserves the one-transaction rules.

Safe consistency holds at the checked scopes, and an unsafe unilateral timeout produces a shortest seven-action two-participant failure. Complete two-participant graphs contain 56 states / 141 named edges under Safe and 81 / 268 under Broken. The five-participant release acceptance raises the work budget and compares 8,832 / 51,665 safe and 15,795 / 119,588 broken graphs with an independent direct-state oracle. No crashes, logs or termination guarantee are included.

The [workshop claims model](../examples/workshop-claims/workshop_claims.model) distinguishes one-time, session-scoped admission from eventual clearance. The two broken admission rules each produce a shortest three-action counterexample. With safe guards and no clearance fairness, a stale claim can remain in the queue indefinitely.

The [durable-inbox model](../examples/durable-inbox/durable_inbox.model) extends the existing retry example into two request identities with one crash. Effects and inbox markers commit atomically under Safe. Separate ACK and crash actions expose the lost-ack window. Split effect/marker writes and volatile deduplication both admit shortest five-action repeated-effect failures; losing an acknowledged effect admits a four-action durability failure. Persistent application and acknowledgement observers prevent a broken restart from erasing its own obligation. Independent graphs are Safe 60 / 176, Split 154 / 442, Forgotten 144 / 440 and LostEffect 100 / 320. No fairness or eventual-completion claim is made.

The two-phase commit and durable inbox integrations compare complete tiny-scope graph counts against independently represented transition functions. Returned witnesses are checked action by action, including arguments and destinations, against those functions before same-engine replay. This is stronger than aggregate count agreement, but still finite-model evidence rather than a production protocol proof.

Quint's `TwoLayeredCache` is not the proposed Socrates cache-fill/replay race: it updates both layers atomically on write. The explicit begin-fill/replay-update/complete-fill model remains a separate research candidate. Full Paxos/Raft executions should also remain separate from structural quorum-design evidence.

The corpus routes used during analysis were `books/designing-data-intensive-applications-for-9781449373320/chapters/`, `papers/distributed_systems/categories/consensus/`, and `papers/distributed_systems/categories/disaggregated_storage/`. These are research provenance labels; book and paper files are not copied into this site's build.

The Flexible Paxos main text was converted from its exact-version LaTeX source. Its embedded TLA+ appendix and several figures require the source-page gallery. FoundationDB's converted Algorithm 1 has damaged variables/set notation. *Paxos Made Moderately Complex* has damaged or missing invariant/algorithm figures. Verify source-page images before transcribing those algorithms; readable prose alone does not establish a faithful transcription. A later EPaxos candidate has a lost negation and ballot conditions and is deferred for the same reason.

Primary references:

- Martin Kleppmann et al., [*Designing Data-Intensive Applications*](https://dataintensive.net/), the locally inspected chapter titles above.
- [Practical Alloy, “Behavioral modeling”](https://practicalalloy.github.io/chapters/behavioral-modeling/index.html), bounded behavior and temporal properties.
- [Practical Alloy, “Protocol design”](https://practicalalloy.github.io/chapters/protocol-design/index.html), Chang–Roberts ring election.
- [Quint two-phase commit source](https://github.com/quint-co/quint/blob/07d7a1a69c2093b5bc656caf3b5dfefa0d766cd0/examples/classic/distributed/TwoPhaseCommit/two_phase_commit.qnt), inspected exact revision.
- Heidi Howard, Dahlia Malkhi, and Alexander Spiegelman, [*Flexible Paxos: Quorum intersection revisited*](https://arxiv.org/abs/1608.06696), 2016.
- Panagiotis Antonopoulos et al., *Socrates: The New SQL Server in the Cloud*, SIGMOD 2019, §4.5.
- Jingyu Zhou et al., [*FoundationDB: A Distributed Unbundled Transactional Key Value Store*](https://doi.org/10.1145/3448016.3457559), SIGMOD 2021.
- Wei Cao et al., [*PolarFS: An Ultra-low Latency and Failure Resilient Distributed File System for Shared Storage Cloud Database*](https://doi.org/10.14778/3229863.3229872), PVLDB 2018.
- Robbert van Renesse and Deniz Altinbuken, *Paxos Made Moderately Complex*, ACM Computing Surveys 2015.
